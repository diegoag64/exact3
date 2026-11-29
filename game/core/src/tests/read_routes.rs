//! Every recorded kind is checked by the proof through the same read route.
use crate::*;
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Watch {
    target: Entity,
    kind: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Value(u32);
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Filter;
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Amount(u32);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen(u64);
components! { saved: [Watch, Value, Filter], resources: [Amount], looks: [Seen], }
struct Routes;
fn value(w: &Read, e: Entity, v: &Watch) -> u64 {
    let t = v.target;
    match v.kind {
        0 => w.require::<Value>(e).0 as u64,
        1 => w.get::<Value>(t).map_or(0, |v| v.0 as u64),
        2 => w
            .query::<&Value>()
            .with::<Filter>()
            .iter()
            .map(|(_, v)| v.0 as u64)
            .sum(),
        3 => w.resource::<Amount>().0 as u64,
        4 => u64::from(w.alive(t)),
        5 => w.tick().0,
        6 => w.revision().0,
        7 => w.pose_epoch(t) as u64,
        8 => w.len() as u64,
        9 => u64::from(w.parent(t).is_some()),
        10 => w.children(t).count() as u64,
        11 => w.descendants(t).count() as u64,
        12 => w.marked::<Value>(Revision(0)).count() as u64,
        13 => w.changed::<Value>(Revision(0)).count() as u64,
        14 => w
            .changed_pages::<Value>(Revision(0))
            .map(|(_, range)| (range.start + range.end) as u64)
            .sum(),
        15 => {
            let pages = w.pages::<Value>();
            (0..pages.len())
                .filter_map(|i| pages.page(i))
                .map(|p| (0..pages.rows()).filter(|i| p.get(*i).is_some()).count() as u64)
                .sum()
        }
        16 => u64::from(w.has::<Filter>(t)),
        17 => w.changed_subtrees(Revision(0)).len() as u64,
        18 => u64::from(w.is_empty()),
        19 => u64::from(w.epochs_start_over(Revision(0))),
        22 => w
            .query::<&Value>()
            .without::<Filter>()
            .iter()
            .map(|(_, v)| v.0 as u64)
            .sum(),
        23 => w
            .query::<(&Filter, Option<&Value>)>()
            .iter()
            .map(|(_, (_, v))| v.map_or(0, |v| v.0 as u64))
            .sum(),
        24 => w
            .query::<&Value>()
            .max_by_key(|v| v.0)
            .map_or(0, |(_, v)| v.0 as u64),
        25 => w.pose_epoch(t) as u64,
        _ => w.hz() as u64 + w.dt().to_bits() as u64,
    }
}
impl Game for Routes {
    type Args = u8;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, kind: &u8) {
        w.insert_resource(Amount(0));
        let target = w.spawn(());
        if matches!(*kind, 2 | 22) {
            w.insert(target, Value(3));
        }
        if *kind == 23 {
            w.insert(target, Filter);
        }
        w.spawn((
            Watch {
                target,
                kind: *kind,
            },
            Value(0),
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &u8) {}
    fn present(w: &Read, p: &mut Present, settings: &Settings) {
        p.each::<Watch>(w, |e, v, out| {
            out.look(Seen(
                value(w, e, v) + u64::from(v.kind == 21 && settings.dark),
            ));
        });
    }
}
fn run(kind: u8, fault: Option<PresentFault>) -> Result<(), PresentMismatch> {
    let mut sim = Sim::new::<Routes>(kind, 1, Identity::default()).unwrap();
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|f| sim.inject_present(f));
    let _ = fault;
    sim.present(&Settings::default());
    let (owner, target) = sim
        .world()
        .query::<&Watch>()
        .iter()
        .map(|(e, w)| (e, w.target))
        .next()
        .unwrap();
    sim.edit(|w| match kind {
        0 => w.require_mut::<Value>(owner).0 += 1,
        1 | 12..=15 | 23 | 24 => w.insert(target, Value(3)),
        2 | 22 => w.insert(target, Filter),
        3 => w.resource_mut::<Amount>().0 += 1,
        4 | 8 | 25 => {
            w.despawn(target);
        }
        7 => w.teleport(target),
        9 => {
            w.set_parent(target, Some(owner)).unwrap();
        }
        10 | 11 => {
            w.set_parent(owner, Some(target)).unwrap();
        }
        16 => w.insert(target, Filter),
        17 => w.insert(target, Transform(math::Pose::IDENTITY)),
        _ => {}
    });
    sim.step(1);
    if kind == 6 {
        sim.edit(|w| w.resource_mut::<Amount>().0 += 1);
    }
    let result = sim.present_all(&Settings {
        dark: kind == 21,
        ..Settings::default()
    });
    if let Err(ref mismatch) = result {
        assert_eq!(mismatch.owner, Owner::Entity(owner));
        assert_eq!(mismatch.look, "Seen");
    }
    result.map(|_| ())
}
#[test]
fn every_read_route_agrees_with_full_presentation() {
    for kind in 0..=25 {
        run(kind, None).unwrap();
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_missed_read_kinds_name_the_owner_and_look() {
    for (kind, fault) in [
        (0, PresentFault::MissRow),
        (1, PresentFault::MissRow),
        (2, PresentFault::MissColumn),
        (3, PresentFault::MissResource),
        (4, PresentFault::MissLife),
        (5, PresentFault::MissTick),
        (6, PresentFault::MissRevision),
        (7, PresentFault::MissEpoch),
        (21, PresentFault::MissSettings),
        (22, PresentFault::MissColumn),
        (23, PresentFault::MissColumn),
        (24, PresentFault::MissColumn),
        (25, PresentFault::MissLife),
        (8, PresentFault::MissLife),
        (9, PresentFault::MissRow),
        (10, PresentFault::MissColumn),
        (11, PresentFault::MissColumn),
        (12, PresentFault::MissColumn),
        (13, PresentFault::MissColumn),
        (14, PresentFault::MissColumn),
        (15, PresentFault::MissColumn),
        (16, PresentFault::MissRow),
        (17, PresentFault::MissColumn),
    ] {
        let refusal = run(kind, Some(fault)).unwrap_err();
        println!("kind={kind}: {refusal}");
    }
}

struct Empty;
impl Game for Empty {
    type Args = ();
    fn registration() -> Registration {
        Routes::registration()
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(());
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            out.instance("empty").look(Seen(u64::from(w.is_empty())));
        });
    }
}
#[test]
fn a_global_reads_empty_world_membership() {
    let mut sim = Sim::new::<Empty>((), 1, Identity::default()).unwrap();
    let settings = Settings::default();
    sim.present(&settings);
    sim.edit(|w| {
        w.despawn(Entity {
            index: 0,
            generation: 0,
        });
    });
    assert_eq!(sim.present_all(&settings).unwrap().scopes_rerun, 1);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_empty_world_read_names_its_global_and_look() {
    let mut sim = Sim::new::<Empty>((), 1, Identity::default()).unwrap();
    sim.inject_present(PresentFault::MissLife);
    let settings = Settings::default();
    sim.present(&settings);
    sim.edit(|w| {
        w.despawn(Entity {
            index: 0,
            generation: 0,
        });
    });
    let refusal = sim.present_all(&settings).unwrap_err();
    assert!(matches!(refusal.owner, Owner::Instance { .. }));
    assert_eq!(refusal.look, "Seen");
    println!("{refusal}");
}

struct UnregisteredResource;
impl Game for UnregisteredResource {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|_| {
            let _ = w.resource::<Amount>();
        });
    }
}
#[test]
fn an_unregistered_resource_read_keeps_the_registration_fix() {
    let mut sim = Sim::new::<UnregisteredResource>((), 1, Identity::default()).unwrap();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sim.present(&Settings::default())
    }))
    .unwrap_err();
    let message = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap();
    assert!(message.contains("registration"), "{message}");
}

#[cfg(debug_assertions)]
fn mask_contracts(slot: usize, retain: bool) -> bool {
    use super::*;
    let sim = Sim::new::<Routes>(0, 1, Identity::default()).unwrap();
    let e = Entity {
        index: 0,
        generation: 0,
    };
    let recorder = Recorder {
        wake: Default::default(),
        world: &sim.world,
        active: true.into(),
        owner: Some(e).into(),
        reads: Default::default(),
        outside: Default::default(),
        aborted: false.into(),
        faults: 0,
    };
    recorder.row(slot, e);
    let mut old = recorder.reads.take();
    old.clear();
    recorder.reads.replace(old);
    recorder.row(0, e);
    let mut reads = recorder.reads.take();
    if !retain {
        reads.contract(reads.own.len(), reads.other.len());
    }
    println!(
        "read mask slot={slot} words={} capacity={} bound=4 retain={retain}",
        reads.own.len(),
        reads.own.capacity()
    );
    reads.has(0) && !reads.has(slot) && reads.own.capacity() <= 4
}
#[cfg(debug_assertions)]
#[test]
fn trailing_mask_words_follow_current_reads() {
    const PENDING: bool = false;
    for slot in [511, 4095] {
        assert_eq!(mask_contracts(slot, false), !PENDING);
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_uncontracted_read_mask_is_refused() {
    for slot in [511, 4095] {
        assert!(!mask_contracts(slot, true));
    }
}
