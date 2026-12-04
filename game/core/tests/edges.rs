//! Edges of the slice beside its fourteen checks: the cached hash against the
//! uncached one (LLP 1183.003 T2), input within one tick, and what a load and a
//! registration refuse.

use exact_game_core::math::Vec2;
use exact_game_core::*;
use exact_game_drift::{start, Args, Body, Drift, Drifter, Glow, Tint, Wind, CROSSED};
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};

use crate::games::{self, bell, Double};

fn bodies(sim: &Sim) -> Vec<(Entity, Body)> {
    sim.world()
        .query::<&Body>()
        .iter()
        .map(|(e, body)| (e, *body))
        .collect()
}

#[test]
fn a_press_and_its_release_between_two_ticks_read_in_one_tick() {
    let mut sim = bell(&[]).unwrap();
    let event = |at, kind| InputEvent {
        at: Tick(at),
        player: Player(0),
        kind,
    };
    sim.input(event(4, InputKind::Pressed("tap".into())))
        .unwrap();
    sim.input(event(4, InputKind::Released("tap".into())))
        .unwrap();
    sim.input(event(6, InputKind::Pressed("hold".into())))
        .unwrap();
    sim.input(event(9, InputKind::Released("hold".into())))
        .unwrap();
    sim.step(12);
    let out = sim
        .deliver(&mut Delivery::new(sim.lifetime()), Policy::Live)
        .unwrap();
    let taps: Vec<u64> = out
        .iter()
        .filter_map(|o| match o {
            Outbound::Message(m) if m.topic == "tapped" => Some(m.tick.0),
            _ => None,
        })
        .collect();
    assert_eq!(
        taps,
        [4],
        "a tap within one tick reads as pressed and released, not held"
    );
    assert_eq!(
        sim.world().resource::<Wind>().gusts,
        2,
        "held on ticks 7 and 8"
    );
    let late = sim.input(event(3, InputKind::Pressed("tap".into())));
    assert_eq!(
        late,
        Err(Refused::InputBeforeNow {
            at: Tick(3),
            now: Tick(12)
        })
    );
}

#[test]
fn a_save_under_another_chance_mix_or_storage_form_is_refused_by_id() {
    let sim = start(Args::default());
    let bytes = sim.save();
    // The header: magic, version, identity, tick rate, then the mix's id.
    let mut other = bytes.clone();
    other[32] ^= 1;
    let saved = CHANCE_ID ^ 1;
    assert_eq!(
        Sim::load::<Drift>(&other).err(),
        Some(LoadError::Chance {
            saved,
            current: CHANCE_ID
        })
    );
    // One byte after each column's id names how it is stored.
    let id = Body::ID.to_le_bytes();
    let at = bytes.windows(8).position(|w| w == id).unwrap() + 8;
    let mut other = bytes.clone();
    other[at] = 9;
    let refused = Sim::load::<Drift>(&other).err();
    assert_eq!(
        refused,
        Some(LoadError::UnknownStorage {
            id: Body::ID,
            storage: 9
        })
    );
    assert_eq!(
        Sim::load::<Drift>(&bytes[..bytes.len() - 1])
            .err()
            .map(|e| matches!(e, LoadError::Decode(_))),
        Some(true)
    );
    assert_eq!(
        Sim::load::<Drift>(b"not a save").err(),
        Some(LoadError::NotASave)
    );
}

/// Where each length-prefixed section of a save begins and ends, read as the
/// format lays them out after the header: the arguments, the allocator, each
/// column, each resource, the input, the messages and the cues.
fn sections(bytes: &[u8]) -> Vec<std::ops::Range<usize>> {
    use data::{Reader, Shape};
    let r = &mut Reader::new(bytes);
    // Magic and version, identity, tick rate, chance mix, the arguments' shape.
    r.take(12).unwrap();
    Identity::decode(r).unwrap();
    r.take(12).unwrap();
    Shape::decode(r).unwrap();
    let mut entries = 0;
    for _ in 0..2 {
        let listed = r.count().unwrap();
        for _ in 0..listed {
            r.take(9).unwrap();
            Shape::decode(r).unwrap();
        }
        entries += listed;
    }
    // The tick and the seed.
    r.take(16).unwrap();
    let mut section = || {
        let start = r.position();
        r.bytes().unwrap();
        start..r.position()
    };
    (0..entries + 5).map(|_| section()).collect()
}

#[test]
fn a_save_cut_at_a_section_boundary_or_holding_a_malformed_section_is_refused() {
    let mut sim = start(Args::default());
    sim.step(40);
    let bytes = sim.save();
    let sections = sections(&bytes);
    let decode = |bytes: &[u8]| match Sim::load::<Drift>(bytes) {
        Err(LoadError::Decode(error)) => error,
        Err(other) => panic!("refused, but not as bytes that do not decode: {other}"),
        Ok(_) => panic!("a malformed save loaded"),
    };
    // Cut where a section begins, after its length and where it ends.
    for section in &sections {
        for cut in [section.start, section.start + 4, section.end] {
            decode(&bytes[..cut.min(bytes.len() - 1)]);
        }
    }
    // A section cut anywhere inside, and so at the end of each of its parts, with
    // its length made to agree: the allocator, then the first column.
    let splice = |section: &std::ops::Range<usize>, body: &[u8]| {
        let mut save = bytes[..section.start].to_vec();
        save.extend((body.len() as u32).to_le_bytes());
        save.extend(body);
        save.extend(&bytes[section.end..]);
        save
    };
    for section in &sections[1..3] {
        let body = &bytes[section.start + 4..section.end];
        for cut in 0..body.len() {
            decode(&splice(section, &body[..cut]));
        }
    }
    // Two indexes were given out; only index 1 has a generation, and it is alive.
    let mut allocator = data::Writer::new();
    for word in [2, 1, 1, 1, 7, 1, 1, 1] {
        allocator.u32(word);
    }
    let refused = decode(&splice(&sections[1], allocator.as_bytes()));
    let what = "a generation for every entity ever made";
    assert!(
        matches!(refused, data::DecodeError::Invalid { what: found, .. } if found == what),
        "{refused}"
    );
    // An allocator claiming u32::MAX entities in 20 bytes is refused before slot allocation.
    let mut huge = data::Writer::new();
    for word in [u32::MAX, 1, u32::MAX - 1, 1, 0] {
        huge.u32(word);
    }
    let refused = decode(&splice(&sections[1], huge.as_bytes()));
    assert!(
        matches!(refused, data::DecodeError::Invalid { what: found, .. } if found == what),
        "{refused}"
    );
    // The save those were made from loads, and is the simulation it was taken of.
    assert_eq!(Sim::load::<Drift>(&bytes).unwrap().hash(), sim.hash());
}

#[test]
fn first_difference_bounds_zero_width_sequences_and_runs() {
    let empty_record = data::Shape::Record(data::Record {
        id: 1,
        name: "",
        fields: vec![],
        retired: data::Retired::default(),
    });
    let seq_empty = data::Shape::Seq(Box::new(empty_record.clone()), data::Cap::NONE);
    let sample = start(Args::default()).save();
    let header_prefix = &sample[..8 + 4 + 16 + 4 + 8];
    let make_save = |args_shape: &data::Shape, args: &[u8], alive: &[(u32, u32)]| {
        let mut w = data::Writer::new();
        w.raw(header_prefix);
        args_shape.encode(&mut w);
        w.len(0); // columns
        w.len(0); // resources
        w.u64(0); // tick
        w.u64(0); // seed
        w.section(|w| w.raw(args));
        w.section(|w| {
            w.u32(0); // allocator len
            w.len(0); // generations runs
            w.len(alive.len());
            for &(start, len) in alive {
                w.u32(start);
                w.u32(len);
            }
        });
        w.section(|_| {}); // input
        w.section(|w| w.len(0)); // messages
        w.section(|w| w.len(0)); // cues
        w.u64(0); // emitted digest
        w.len(0); // capabilities
        w.into_bytes()
    };
    let a = make_save(&seq_empty, &[0xFF, 0xFF, 0xFF, 0xFF, 0], &[]);
    let b = make_save(&seq_empty, &[0xFF, 0xFF, 0xFF, 0xFF, 1], &[]);
    assert!(first_difference(&a, &b).is_err());

    let arr_empty = data::Shape::Array(Box::new(empty_record), u32::MAX);
    let a = make_save(&arr_empty, &[0], &[]);
    let b = make_save(&arr_empty, &[1], &[]);
    assert!(first_difference(&a, &b).is_err());

    let a = make_save(&<()>::shape(), &[], &[(0, u32::MAX)]);
    let b = make_save(&<()>::shape(), &[], &[(0, u32::MAX - 1)]);
    let diff = first_difference(&a, &b).unwrap().unwrap();
    assert_eq!(diff.section, Section::Allocator);
    assert_eq!(
        diff.entity,
        Some(Entity {
            index: u32::MAX - 1,
            generation: 0
        })
    );
}

#[test]
fn the_cached_hash_is_the_uncached_one_through_despawns_restores_and_reuse() {
    let mut sim = start(Args {
        bodies: 1_500,
        movers: 3,
        ..Args::default()
    });
    sim.hold_confirmation();
    let agree = |sim: &Sim, when: &str| assert_eq!(sim.hash(), sim.hash_uncached(), "{when}");
    agree(&sim, "at the start");
    sim.step(10);
    agree(&sim, "after ticks");
    let checkpoint = sim.checkpoint();
    let gone: Vec<Entity> = bodies(&sim).iter().step_by(7).map(|(e, _)| *e).collect();
    sim.edit(|w| gone.iter().all(|e| w.despawn(*e)));
    agree(&sim, "after despawns");
    let emptied = sim.hash();
    sim.edit(|w| {
        for _ in 0..40 {
            w.spawn(Body {
                position: Vec2::ONE,
                velocity: Vec2::X,
            });
        }
    });
    agree(&sim, "after reuse of indexes");
    assert_ne!(sim.hash(), emptied);
    sim.step(5);
    agree(&sim, "after ticks on reused indexes");
    sim.restore(&checkpoint).unwrap();
    agree(&sim, "after a restore");
    let mut plain = start(Args {
        bodies: 1_500,
        movers: 3,
        ..Args::default()
    });
    plain.step(10);
    assert_eq!(
        sim.hash(),
        plain.hash(),
        "a restored world hashes as the run it went back to"
    );
    // A page emptied of rows hashes as a page never made.
    let mut empty = Sim::new::<Drift>(
        Args {
            bodies: 0,
            ..Args::default()
        },
        1,
        Identity::default(),
    )
    .unwrap();
    let nothing = empty.hash();
    let entity = empty.edit(|w| {
        w.spawn(Body {
            position: Vec2::ONE,
            velocity: Vec2::X,
        })
    });
    empty.edit(|w| w.remove::<Body>(entity));
    let mut bare = Sim::new::<Drift>(
        Args {
            bodies: 0,
            ..Args::default()
        },
        1,
        Identity::default(),
    )
    .unwrap();
    bare.edit(|w| w.spawn(()));
    assert_eq!(empty.hash(), bare.hash());
    assert_ne!(empty.hash(), nothing);
}

#[test]
fn a_registration_that_cannot_hold_is_refused() {
    struct Slow;
    impl Game for Slow {
        type Args = ();
        fn registration() -> Registration {
            Drift::registration().hz(0)
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    assert!(matches!(
        Sim::new::<Slow>((), 0, Identity::default()),
        Err(SimError::Shape { .. })
    ));
    struct Twice;
    impl Game for Twice {
        type Args = ();
        fn registration() -> Registration {
            Drift::registration().list(exact_game_drift::list())
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    let refused = Sim::new::<Twice>((), 0, Identity::default()).err();
    assert!(
        matches!(refused, Some(SimError::DuplicateList { .. })),
        "{refused:?}"
    );
    // A save finds a capability's state by its name, so two of one name are
    // refused when the simulation is made, and when one is loaded.
    struct Twins;
    impl Game for Twins {
        type Args = Args;
        fn registration() -> Registration {
            let double = |_| Box::new(Double::default()) as Box<dyn Capability>;
            Drift::registration()
                .capability(None, double)
                .capability(None, double)
        }
        fn setup(_: &mut World, _: &Args) {}
        fn tick(_: &mut World, _: &Input, _: &Args) {}
    }
    let named = |why: String| why.contains("capabilities 0 and 1") && why.contains("`double`");
    let made = Sim::new::<Twins>(Args::default(), 0, Identity::default());
    let refused = made.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(named(refused.clone()), "{refused}");
    let loaded = Sim::load::<Twins>(&start(Args::default()).save());
    let refused = loaded.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(named(refused.clone()), "{refused}");
}

/// The fixture, presented by scopes that run every time.
struct Eager;

impl Game for Eager {
    type Args = Args;
    fn registration() -> Registration {
        Drift::registration()
    }
    fn setup(w: &mut World, args: &Args) {
        Drift::setup(w, args);
    }
    fn tick(w: &mut World, input: &Input, args: &Args) {
        Drift::tick(w, input, args);
        if w.tick() == Tick(2) {
            let first = w.query::<&Drifter>().iter().next().map(|(e, _)| e);
            w.teleport(first.expect("the fixture has a drifter"));
        }
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each_always::<Drifter>(w, |_, drifter, out| {
            out.look(Glow(Track::constant(drifter.phase)));
        });
    }
}

#[test]
fn a_scope_that_asks_runs_at_every_present_and_goes_with_its_entity() {
    let mut sim = Sim::new::<Eager>(Args::default(), 5, Identity::default()).unwrap();
    let drifters: Vec<Entity> = sim
        .world()
        .query::<&Drifter>()
        .iter()
        .map(|(e, _)| e)
        .collect();
    let settings = Settings::default();
    for _ in 0..2 {
        let report = sim.present(&settings);
        assert_eq!(
            (report.scopes_always, report.scopes_rerun),
            (drifters.len() as u64, 0)
        );
    }
    assert_eq!(sim.looks().len(), drifters.len());
    sim.edit(|w| w.remove::<Drifter>(drifters[0]));
    let report = sim.present(&settings);
    assert_eq!(
        (report.scopes_always, report.removed),
        (drifters.len() as u64 - 1, 1)
    );
    assert!(sim.looks().get::<Glow>(drifters[0]).is_none());
}

#[test]
fn a_spawn_and_a_teleport_are_breaks_at_the_next_present() {
    let mut sim = Sim::new::<Eager>(
        Args {
            bodies: 8,
            ..Args::default()
        },
        5,
        Identity::default(),
    )
    .unwrap();
    let settings = Settings::default();
    sim.present(&settings);
    assert_eq!(
        sim.looks().breaks().len(),
        8,
        "every spawned entity is a break"
    );
    sim.advance(1, &settings);
    assert!(sim.looks().breaks().is_empty());
    sim.advance(2, &settings);
    let drifter = sim.world().query::<&Drifter>().iter().next().unwrap().0;
    assert_eq!(sim.looks().breaks(), [drifter]);
    let saved = sim.save();
    sim.advance(1, &settings);
    assert!(sim.looks().breaks().is_empty());
    assert_eq!(
        Sim::load::<Eager>(&saved).unwrap().looks().breaks().len(),
        0,
        "a break is not saved"
    );
}

#[test]
fn a_track_is_evaluated_and_not_rewritten() {
    let track = Track {
        value: 2.0f32,
        target: 6.0,
        start: Tick(10),
        phase: Default::default(),
        ticks: 4,
        curve: Curve::Linear,
    };
    assert_eq!(track.at(Tick(9), 0.5), 2.0);
    assert_eq!(track.at(Tick(10), 0.0), 2.0);
    assert_eq!(track.at(Tick(11), 0.5), 3.5);
    assert_eq!(track.at(Tick(14), 0.0), 6.0);
    assert_eq!(track.at(Tick(400), 0.9), 6.0);
    let stepped = Track {
        curve: Curve::Step,
        ..track
    };
    assert_eq!(
        (stepped.at(Tick(13), 0.9), stepped.at(Tick(14), 0.0)),
        (2.0, 6.0)
    );
    let eased = Track {
        curve: Curve::EaseOut,
        ..track
    };
    assert!(eased.at(Tick(12), 0.0) > track.at(Tick(12), 0.0));
    assert_eq!(Track::constant(Vec2::ONE).at(Tick(3), 0.3), Vec2::ONE);
}

#[test]
fn arguments_change_as_an_input_at_the_next_tick() {
    let mut sim = start(Args {
        bodies: 4,
        movers: 0,
        ..Args::default()
    });
    let mut other = start(Args {
        bodies: 4,
        movers: 0,
        ..Args::default()
    });
    sim.step(2);
    other.step(2);
    sim.set_args(Args {
        bodies: 4,
        movers: 0,
        extra_roll: 3,
        ..Args::default()
    });
    assert_eq!(sim.hash(), {
        other.set_args(Args {
            bodies: 4,
            movers: 0,
            extra_roll: 3,
            ..Args::default()
        });
        other.hash()
    });
    let waiting = sim.save();
    sim.step(1);
    assert_ne!(sim.save(), waiting);
    let mut loaded = Sim::load::<Drift>(&waiting).unwrap();
    loaded.step(1);
    assert_eq!(
        loaded.save(),
        sim.save(),
        "a queued change of arguments is in the save"
    );
    let found = first_difference(&waiting, &sim.save()).unwrap().unwrap();
    assert_eq!(found.section, Section::Clock);
    other.step(1);
    other.set_args(Args {
        bodies: 4,
        movers: 0,
        extra_roll: 2,
        ..Args::default()
    });
    other.step(1);
    sim.step(1);
    let found = first_difference(&sim.save(), &other.save())
        .unwrap()
        .unwrap();
    assert_eq!(
        (&found.section, found.field.as_slice()),
        (&Section::Arguments, &[4][..])
    );
    assert_eq!(
        found.describe(&Drift::registration()),
        "Arguments, field `4`: 3 against 2"
    );
}

#[test]
fn what_cannot_be_done_is_refused_with_its_fix() {
    let mut sim = start(Args::default());
    sim.step(4);
    assert_eq!(
        sim.confirm(Tick(4)),
        Err(Refused::ConfirmAhead {
            through: Tick(4),
            now: Tick(4)
        })
    );
    let checkpoint = sim.checkpoint();
    sim.step(1);
    let late = sim.restore(&checkpoint).unwrap_err();
    assert!(
        late.to_string()
            .contains("open the checkpoint as a new history"),
        "{late}"
    );
    let other = start(Args::default()).restore(&checkpoint);
    assert_eq!(other, Err(Refused::RestoreOtherHistory));
    let unlisted = CueKind::named("edges.unlisted");
    // The refusal is caught inside the edit: one that unwound out of it would
    // poison the simulation.
    let cue = sim.edit(|w| catch_unwind(AssertUnwindSafe(|| w.cue(unlisted, None, ()))));
    let said = cue
        .unwrap_err()
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default();
    assert!(said.contains("`edges.unlisted` is in no registered list") && said.contains("cues:"));
    assert_eq!(sim.edit(|w| w.cue(CROSSED, None, ())).n, 0);
    assert_eq!(
        sim.edit(|w| w.cue(CROSSED, None, ())).n,
        1,
        "a source's cues of a kind are counted"
    );
    assert!(sim.looks().get::<Tint>(Entity::default()).is_none());
}

mod unread {
    use exact_game_core::*;

    #[derive(Clone, Copy)]
    pub struct Cache;

    impl Rebuild for Cache {
        const READS: &'static [u64] = &[];
        fn rebuild(_: &mut World, _: Cleared<'_>) {}
    }

    components! { derived: [Cache] }

    pub struct Blind;

    impl Game for Blind {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}

#[test]
fn a_derived_component_that_names_nothing_it_reads_is_refused() {
    let refused = Sim::new::<unread::Blind>((), 0, Identity::default()).err();
    assert_eq!(
        refused,
        Some(SimError::DerivedReadsNothing { name: "Cache" })
    );
    assert!(refused.unwrap().to_string().contains("Rebuild::READS"));
}

#[test]
fn one_drive_at_two_view_sizes_saves_alike_and_shows_differently() {
    let (mut phone, mut desk) = (start(Args::default()), start(Args::default()));
    let mut small = View::new(
        ViewId(0),
        Size {
            width: 390.0,
            height: 844.0,
        },
        3.0,
    );
    let mut wide = View::new(
        ViewId(1),
        Size {
            width: 1440.0,
            height: 900.0,
        },
        2.0,
    )
    .with_anchor(
        "wallet",
        Rect {
            x: 1300.0,
            y: 20.0,
            width: 40.0,
            height: 40.0,
        },
    );
    let settings = Settings::default();
    for _ in 0..30 {
        phone.advance(1, &settings);
        phone.view(&mut small, &Settings::default());
        desk.advance(1, &settings);
        desk.view(&mut wide, &Settings::default());
    }
    assert_eq!(phone.save(), desk.save());
    assert_eq!(
        small.looks().len(),
        1,
        "with no anchor the overlay is the frame alone"
    );
    assert!(wide.looks().len() > 1);
    let frame = |view: &View| {
        view.looks()
            .instances::<Tint>()
            .next()
            .map(|(_, tint)| tint.clone())
    };
    assert_eq!(frame(&small), Some(Tint([390.0, 844.0, 3.0])));
    assert_ne!(frame(&small), frame(&wide));
}

/// A fork stepped until it emits, then asked to deliver, holds what it held.
fn a_forks_delivery_takes_nothing(fault: Option<Fault>) -> Result<(), String> {
    let mut parent = start(Args {
        movers: 1,
        ..Args::default()
    });
    parent.step(50);
    let budget = ForkBudget {
        ticks: 300,
        bytes: 0,
    };
    let mut fork = parent.fork(budget).map_err(|e| e.to_string())?;
    #[cfg(debug_assertions)]
    if let Some(fault) = fault {
        fork.inject(fault);
    }
    let _ = fault;
    let digest = fork.emitted_digest();
    fork.step(300);
    if fork.emitted_digest() == digest {
        return Err("the fork emitted nothing, so the check shows nothing".into());
    }
    let held = fork.save();
    let mut delivery = Delivery::new(fork.lifetime());
    if fork.deliver(&mut delivery, Policy::Live) != Ok(vec![]) {
        return Err("a fork delivered".into());
    }
    if fork.save() != held {
        return Err("a fork's delivery took what it did not return".into());
    }
    Ok(())
}

#[test]
fn a_forks_delivery_leaves_its_outbox_as_it_was() {
    a_forks_delivery_takes_nothing(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_forks_delivery_that_takes_what_it_does_not_return_is_refused() {
    let refused = a_forks_delivery_takes_nothing(Some(Fault::ForkTakes)).unwrap_err();
    assert!(refused.contains("took what it did not return"), "{refused}");
}

/// A save whose arguments lack a defaulted field is loaded, saved again and loaded
/// again; a change of arguments queued in the first save is admitted in the second.
fn evolved_arguments_are_saved_as_they_are_read(seeded: bool) -> Result<(), String> {
    use games::{fast, slow};
    let text = |e: LoadError| e.to_string();
    let mut old = Sim::new::<slow::Tuned>(slow::Tuning { speed: 3 }, 1, Identity::default())
        .map_err(|e| e.to_string())?;
    old.step(2);
    old.set_args(slow::Tuning { speed: 5 });
    let load = |bytes: &[u8]| match seeded {
        #[cfg(debug_assertions)]
        true => Sim::load_seeded::<fast::Tuned>(bytes, Fault::KeepQueuedArguments),
        _ => Sim::load::<fast::Tuned>(bytes),
    };
    let once = load(&old.save()).map_err(text)?;
    let again = once.save();
    let mut twice = Sim::load::<fast::Tuned>(&again)
        .map_err(|e| format!("a save of evolved arguments does not load: {e}"))?;
    if twice.save() != again {
        return Err("a save of evolved arguments loads to other bytes".into());
    }
    twice.step(1);
    let out = twice
        .deliver(&mut Delivery::new(twice.lifetime()), Policy::Live)
        .map_err(|e| e.to_string())?;
    let speeds: Vec<u32> = out
        .iter()
        .filter_map(|o| match o {
            Outbound::Message(m) => m.value().ok(),
            _ => None,
        })
        .collect();
    match speeds == [3, 3, 5] {
        true => Ok(()),
        false => Err(format!("the ticks read speeds {speeds:?}")),
    }
}

#[test]
fn a_save_of_evolved_arguments_loads_and_admits_its_queued_change() {
    evolved_arguments_are_saved_as_they_are_read(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_queued_change_of_arguments_kept_as_it_was_saved_is_refused() {
    let refused = evolved_arguments_are_saved_as_they_are_read(true).unwrap_err();
    assert!(refused.contains("does not load"), "{refused}");
}

/// An event of arguments whose bytes are not the game's arguments is refused when
/// it is queued, and queues nothing; one whose bytes are is admitted as
/// `set_args` admits it.
fn arguments_are_decoded_when_queued(fault: Option<Fault>) -> Result<(), String> {
    let (mut sim, mut twin) = (start(Args::default()), start(Args::default()));
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|fault| sim.inject(fault));
    let _ = fault;
    let event = |bytes: Vec<u8>| InputEvent {
        at: Tick(0),
        player: Player(0),
        kind: InputKind::Arguments(bytes),
    };
    let held = sim.save();
    let refused = sim.input(event(vec![7]));
    let why = match refused {
        Ok(()) => return Err("an event of arguments that does not decode was taken".into()),
        Err(refused) => refused.to_string(),
    };
    if !why.contains("does not decode as the game's `Args`") {
        return Err(format!("refused, but not as arguments: {why}"));
    }
    if sim.save() != held {
        return Err("a refused event of arguments was queued".into());
    }
    let args = Args {
        extra_roll: 3,
        ..Args::default()
    };
    sim.input(event(data::encode(&args)))
        .map_err(|e| e.to_string())?;
    twin.set_args(args);
    sim.step(2);
    twin.step(2);
    match sim.save() == twin.save() {
        true => Ok(()),
        false => Err("an event of arguments was not admitted as `set_args` admits one".into()),
    }
}

#[test]
fn an_event_of_arguments_is_decoded_when_it_is_queued() {
    arguments_are_decoded_when_queued(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_event_of_arguments_that_is_taken_undecoded_is_refused() {
    let refused = arguments_are_decoded_when_queued(Some(Fault::AcceptAnyArguments)).unwrap_err();
    assert!(
        refused.contains("that does not decode was taken"),
        "{refused}"
    );
}

mod signed {
    use exact_game_core::*;

    /// A game whose arguments are one float, and whose tick says its sign.
    pub struct Signed;

    impl Game for Signed {
        type Args = f32;
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &f32) {}
        fn tick(w: &mut World, _: &Input, args: &f32) {
            w.emit("negative", args.is_sign_negative());
        }
    }

    /// Arguments whose `decode` refuses what its `encode` writes.
    #[derive(Clone, Default)]
    pub struct Lopsided(pub bool);

    impl Data for Lopsided {
        fn encode(&self, w: &mut data::Writer) {
            w.u8(if self.0 { 2 } else { 0 });
        }
        fn decode(r: &mut data::Reader) -> Result<Self, data::DecodeError> {
            r.bool().map(Lopsided)
        }
        fn shape() -> data::Shape {
            data::Shape::Bool
        }
    }

    pub struct Uneven;

    impl Game for Uneven {
        type Args = Lopsided;
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &Lopsided) {}
        fn tick(_: &mut World, _: &Input, _: &Lopsided) {}
    }
}

/// The arguments are set to a NaN with its sign set, which a save writes as the
/// one NaN it has. A twin loaded from a save taken before the next tick then
/// reads what the run that saved reads.
fn arguments_that_are_set_are_the_ones_a_save_holds(fault: Option<Fault>) -> Result<(), String> {
    use signed::Signed;
    let mut sim = Sim::new::<Signed>(1.0, 1, Identity::default()).map_err(|e| e.to_string())?;
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|fault| sim.inject(fault));
    let _ = fault;
    sim.set_args(f32::from_bits(0xffc0_0000));
    let mut twin = Sim::load::<Signed>(&sim.save()).map_err(|e| e.to_string())?;
    let mut signs = Vec::new();
    for sim in [&mut sim, &mut twin] {
        sim.step(1);
        let out = sim
            .deliver(&mut Delivery::new(sim.lifetime()), Policy::Live)
            .map_err(|e| e.to_string())?;
        let sign = out.iter().find_map(|o| match o {
            Outbound::Message(m) => m.value::<bool>().ok(),
            _ => None,
        });
        signs.push(sign.ok_or("the tick emitted nothing")?);
    }
    match signs[0] == signs[1] {
        true => Ok(()),
        false => Err(format!(
            "the run that saved read a sign of {}, and its loaded twin one of {}",
            signs[0], signs[1]
        )),
    }
}

#[test]
fn arguments_set_to_a_value_a_save_folds_are_read_alike_by_a_loaded_twin() {
    arguments_that_are_set_are_the_ones_a_save_holds(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_arguments_that_are_kept_as_they_were_given_are_refused() {
    let seeded = arguments_that_are_set_are_the_ones_a_save_holds(Some(Fault::KeepGivenArguments));
    let refused = seeded.unwrap_err();
    assert!(
        refused.contains("a sign of true, and its loaded twin one of false"),
        "{refused}"
    );
}

#[test]
fn arguments_that_do_not_decode_from_their_own_bytes_are_refused_when_they_are_set() {
    use signed::{Lopsided, Uneven};
    let mut sim = Sim::new::<Uneven>(Lopsided(false), 1, Identity::default()).unwrap();
    let held = sim.save();
    let refused = catch_unwind(AssertUnwindSafe(|| sim.set_args(Lopsided(true))));
    let said = refused.unwrap_err().downcast_ref::<String>().cloned();
    let said = said.unwrap_or_default();
    assert!(said.contains("`Args::decode` refuses (") && said.contains("a bool"));
    assert!(sim.save() == held, "refused arguments were queued");
}

thread_local! {
    /// The next drop of a `Ledger` panics.
    static PANIC_ON_DROP: Cell<bool> = const { Cell::new(false) };
}

mod kept {
    use super::*;

    /// A resource that owns an allocation, and whose drop panics when told to.
    #[derive(Clone, Data)]
    pub struct Ledger {
        #[data(owned)]
        pub entries: Vec<u32>,
    }

    impl Drop for Ledger {
        fn drop(&mut self) {
            assert!(!PANIC_ON_DROP.replace(false), "a drop panics");
        }
    }

    components! { resources: [Ledger] }

    pub struct Keeper;

    impl Game for Keeper {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(w: &mut World, _: &()) {
            w.insert_resource(Ledger { entries: vec![1] });
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}

/// A resource is replaced, and the drop of the value it had panics. The panic is
/// caught where it is made, so it unwinds out of nothing of the simulation's: the
/// hash that follows is of the value that is there.
fn a_replaced_resource_is_marked_before_it_is_dropped(fault: Option<Fault>) -> Result<(), String> {
    use kept::{Keeper, Ledger};
    let mut sim = Sim::new::<Keeper>((), 1, Identity::default()).map_err(|e| e.to_string())?;
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|fault| sim.inject(fault));
    let _ = fault;
    let before = sim.hash();
    let panicked = sim.edit(|w| {
        PANIC_ON_DROP.set(true);
        let ledger = Ledger {
            entries: vec![1, 2],
        };
        catch_unwind(AssertUnwindSafe(|| w.insert_resource(ledger))).is_err()
    });
    if !panicked || sim.world().resource::<Ledger>().entries != [1, 2] {
        return Err("the drop did not panic, or the resource was not replaced".into());
    }
    match sim.hash() == sim.hash_uncached() && sim.hash() != before {
        true => Ok(()),
        false => Err("the hash is of the resource that was replaced".into()),
    }
}

#[test]
fn a_resource_that_is_replaced_is_marked_before_its_old_value_is_dropped() {
    a_replaced_resource_is_marked_before_it_is_dropped(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_resource_dropped_before_it_is_marked_is_refused() {
    let seeded = a_replaced_resource_is_marked_before_it_is_dropped(Some(Fault::DropResourceFirst));
    let refused = seeded.unwrap_err();
    assert!(
        refused.contains("of the resource that was replaced"),
        "{refused}"
    );
}
