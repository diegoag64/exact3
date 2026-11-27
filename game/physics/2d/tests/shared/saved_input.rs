//! What a load reads that the boundary hook depends on is input: a world with
//! any of the tier's resources unset, which a game that initialises the tier
//! late produces, and every value the owed record's fields can hold. Each
//! makes, saves and loads without a panic; its step completes or refuses alike
//! live and loaded, and a refusal leaves the save as it was.
use super::fixture::without_owed;
use super::{common::*, edit_tier::*};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// The tier's resources, as `initialize` sets them, in a fixed order.
const RESOURCES: usize = 11;

/// Sets every one of the tier's resources but the `skip`th.
fn all_but(w: &mut World, skip: usize) {
    let mut at = 0;
    let mut set = |w: &mut World, insert: &dyn Fn(&mut World)| {
        if at != skip {
            insert(w);
        }
        at += 1;
    };
    set(w, &|w| w.insert_resource(limits()));
    set(w, &|w| w.insert_resource(PhysicsConfig::default()));
    set(w, &|w| w.insert_resource(GravityOf::default()));
    set(w, &|w| w.insert_resource(Metas::default()));
    set(w, &|w| w.insert_resource(Impulses::default()));
    set(w, &|w| w.insert_resource(TouchingSet::default()));
    set(w, &|w| w.insert_resource(BaselineTouchingSet::default()));
    set(w, &|w| w.insert_resource(PublishedContacts::default()));
    set(w, &|w| w.insert_resource(Impacts::default()));
    set(w, &|w| w.insert_resource(SolverDiagnostics::default()));
    set(w, &|w| w.insert_resource(RebuildState::default()));
    assert_eq!(at, RESOURCES);
}

/// A game that sets every resource of the tier but the `SKIP`th in setup, or
/// none at all past the last; `SEEDED` adds a hook that reads the solver's
/// diagnostics without asking whether they are set.
struct Partial<const SKIP: usize, const SEEDED: bool = false>;
impl<const SKIP: usize, const SEEDED: bool> Game for Partial<SKIP, SEEDED> {
    type Args = ();
    fn registration() -> Registration {
        let registration = register(Registration::new());
        match SEEDED {
            true => registration.capability_with_boundary(None, |_| Box::new(Reads), Reads::hook),
            false => registration,
        }
    }
    fn setup(w: &mut World, _: &()) {
        if SKIP <= RESOURCES {
            all_but(w, SKIP);
        }
        body(w, 0., 0., MotionKind::DYNAMIC, circle(0.5));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// Seed: a capability whose hook reads a resource unasked.
struct Reads;
impl Reads {
    fn hook(_: &mut dyn exact_game_core::Capability, w: &World) {
        std::hint::black_box(w.resource::<SolverDiagnostics>().accepted_settings);
    }
}
impl exact_game_core::Capability for Reads {
    fn name(&self) -> &'static str {
        "seeded-reads"
    }
    fn checkpoint(&self) -> Box<dyn std::any::Any> {
        Box::new(())
    }
    fn checkpoint_cost(&self) -> exact_game_core::Cost {
        exact_game_core::Cost::Bytes(0)
    }
    fn restore(&mut self, _: &dyn std::any::Any) {}
    fn save(&self, _: &mut exact_game_core::data::Writer) {}
    fn load(
        &mut self,
        _: &mut exact_game_core::data::Reader,
    ) -> Result<(), exact_game_core::data::DecodeError> {
        Ok(())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// Makes, saves, loads and steps a world with the `SKIP`th resource unset.
fn unset<const SKIP: usize, const SEEDED: bool>() -> Result<(), String> {
    let run = || {
        let mut live = Sim::new::<Partial<SKIP, SEEDED>>((), 0, Identity::default())
            .map_err(|e| format!("{e:?}"))?;
        live.step(1);
        let save = live.save();
        let mut loaded = Sim::load::<Partial<SKIP, SEEDED>>(&save).map_err(|e| format!("{e:?}"))?;
        if loaded.save() != save {
            return Err("a load and a save change the bytes".into());
        }
        let mut results = Vec::new();
        for sim in [&mut live, &mut loaded] {
            let before = sim.save();
            let result = sim.edit(|w| step(w).map(drop));
            if result.is_err() && sim.save() != before {
                return Err(format!("refusal {result:?} changed the save"));
            }
            // Setting every resource, as a late `initialize` does, admits a step.
            sim.edit(|w| all_but(w, usize::MAX));
            let late = sim.edit(|w| step(w).map(drop));
            results.push((result, late, sim.hash()));
        }
        let complete = SKIP == RESOURCES;
        let expected = match complete {
            true => Ok(()),
            false => Err(StepError::Invalid("physics resources not set")),
        };
        if results[0].0 != expected || results[0].1 != Ok(()) {
            return Err(format!("live steps {:?}", results[0]));
        }
        if results[0] != results[1] {
            return Err(format!("live {:?}, loaded {:?}", results[0], results[1]));
        }
        Ok(())
    };
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| Err("panicked".into()))
}

#[test]
fn a_world_with_an_unset_resource_makes_saves_and_loads() {
    let results = [
        unset::<0, false>(),
        unset::<1, false>(),
        unset::<2, false>(),
        unset::<3, false>(),
        unset::<4, false>(),
        unset::<5, false>(),
        unset::<6, false>(),
        unset::<7, false>(),
        unset::<8, false>(),
        unset::<9, false>(),
        unset::<10, false>(),
        unset::<11, false>(),
        unset::<99, false>(),
    ];
    let failures: Vec<_> = results
        .iter()
        .enumerate()
        .filter_map(|(at, r)| r.as_ref().err().map(|e| format!("{at}: {e}")))
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn seeded_hook_reading_an_unset_resource_is_reported() {
    assert_eq!(unset::<9, true>(), Err("panicked".into()));
    assert_eq!(unset::<99, true>(), Err("panicked".into()));
    assert_eq!(unset::<11, true>(), Ok(()));
}

/// A sleeper on a support, two steps settled, its save owing nothing.
fn settled() -> (Sim, Entity) {
    let mut sim = scene();
    let passenger = sim.edit(|w| {
        no_gravity(w);
        w.resource_mut::<PhysicsConfig>().quiet_ticks = 2;
        body(w, 0., -0.5, MotionKind::STATIC, block(2., 0.5));
        body(w, 0., 0.5, MotionKind::DYNAMIC, circle(0.5))
    });
    sim.step(4);
    (sim, passenger)
}

/// The save of `sim`, which owes nothing, carrying `record` instead.
fn carrying(sim: &mut Sim, record: &Owed) -> Vec<u8> {
    assert_eq!(owed(sim), Owed::default());
    let mut none = exact_game_core::data::Writer::new();
    none.len(0);
    let none = none.into_bytes();
    let save = sim.save();
    assert!(save.ends_with(&none));
    let mut with = exact_game_core::data::Writer::new();
    with.len(1);
    with.str(CAPABILITY);
    with.bytes(&exact_game_core::data::encode(record));
    let carried = [&save[..save.len() - none.len()], &with.into_bytes()[..]].concat();
    assert_eq!(without_owed(&carried, record), save);
    carried
}

type Stepper = fn(&mut World) -> Result<(), StepError>;

/// Every value each field of the owed record can hold: indices of a body, of
/// no entity, past every slot and past the limit, repeated, unsorted, in both
/// lists, and a fresh rebuild with lists. Each loads, and its step completes
/// or refuses with the save unchanged, twice. Returns the failures.
fn owed_values(stepper: Stepper) -> Vec<String> {
    let Owed {
        fresh: _,
        edited: _,
        targeted: _,
    } = Owed::default();
    let (mut sim, passenger) = settled();
    let body = passenger.index;
    let lists: [Vec<u32>; 6] = [
        vec![body],
        vec![999],
        vec![u32::MAX],
        vec![(1 << 20) + 1],
        vec![body, body],
        vec![body + 1, 0, body],
    ];
    let mut failures = Vec::new();
    let mut cases = 0;
    for fresh in [false, true] {
        for edited in &lists {
            for targeted in [vec![], edited.clone(), vec![body, u32::MAX]] {
                cases += 1;
                let record = Owed {
                    fresh,
                    edited: edited.clone(),
                    targeted,
                };
                let save = carrying(&mut sim, &record);
                let outcome = catch_unwind(AssertUnwindSafe(|| {
                    let mut loaded = Sim::load::<Scene>(&save).map_err(|e| format!("{e:?}"))?;
                    for _ in 0..2 {
                        let before = loaded.save();
                        let result = loaded.edit(stepper);
                        if result.is_err() && loaded.save() != before {
                            return Err(format!("refusal {result:?} changed the save"));
                        }
                    }
                    Ok(())
                }));
                match outcome {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => failures.push(format!("{record:?}: {e}")),
                    Err(_) => failures.push(format!("{record:?}: panicked")),
                }
            }
        }
    }
    assert_eq!(cases, 36);
    failures
}

#[test]
fn every_saved_owed_value_loads_and_steps() {
    let failures = owed_values(|w| step(w).map(drop));
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Seed: a step that indexes a slot table by each owed index unchecked.
fn unchecked_index(w: &mut World) -> Result<(), StepError> {
    let slots = [0u8; 64];
    for &id in &owed_of(w).edited {
        std::hint::black_box(slots[id as usize]);
    }
    step(w).map(drop)
}

#[test]
fn seeded_unchecked_owed_index_is_reported() {
    let failures = owed_values(unchecked_index);
    // Past every slot: 999, the limit and `u32::MAX`, in the non-fresh records
    // whose index survives the boundary.
    assert!(failures.len() >= 3, "{failures:#?}");
    assert!(
        failures.iter().all(|f| f.ends_with("panicked")),
        "{failures:#?}"
    );
}

/// Every value of a saved joint's endpoints the hook and the step read,
/// written between steps so the save owes the joint: an endpoint of no
/// entity, past every slot, past the slot limit, of a stale generation, and
/// both ends alike. Each saves and loads without a panic, and the step
/// completes or refuses alike live and loaded, a refusal leaving the save as it
/// was.
#[test]
fn every_saved_joint_endpoint_loads_and_steps() {
    let mut failures = Vec::new();
    for at in 0..5 {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let (mut live, passenger) = settled();
            let own = EntityKey::from_entity(passenger);
            let other = [
                EntityKey {
                    index: 999,
                    generation: 0,
                },
                EntityKey {
                    index: u32::MAX,
                    generation: 0,
                },
                EntityKey {
                    index: (1 << 20) + 1,
                    generation: 0,
                },
                EntityKey {
                    generation: own.generation + 1,
                    ..own
                },
                own,
            ][at];
            live.edit(|w| {
                let joint = w.spawn(());
                set(
                    w,
                    joint,
                    Joint {
                        endpoints: [own, other],
                        rest_length: 1.,
                        hertz: 1.,
                        ..Default::default()
                    },
                );
            });
            let save = live.save();
            let mut loaded = Sim::load::<Scene>(&save).map_err(|e| format!("{e:?}"))?;
            if loaded.save() != save {
                return Err("a load and a save change the bytes".to_string());
            }
            let mut results = Vec::new();
            for sim in [&mut live, &mut loaded] {
                let before = sim.save();
                let result = sim.edit(|w| step(w).map(drop));
                if result.is_err() && sim.save() != before {
                    return Err(format!("refusal {result:?} changed the save"));
                }
                results.push((result, sim.hash()));
            }
            match results[0] == results[1] {
                true => Ok(()),
                false => Err(format!("live {:?}, loaded {:?}", results[0], results[1])),
            }
        }));
        match outcome {
            Ok(Ok(())) => {}
            Ok(Err(e)) => failures.push(format!("{at}: {e}")),
            Err(_) => failures.push(format!("{at}: panicked")),
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// A restore to a world that had not initialised the tier, after the tier was
/// initialised and a step accepted, followed in one edit by a late
/// initialisation and a step, continues as a load of that world does: the
/// restored world keeps no index of the later one.
#[test]
fn a_restore_before_initialisation_steps_as_a_load_does() {
    let mut live = Sim::new::<Partial<10>>((), 0, Identity::default()).unwrap();
    live.hold_confirmation();
    let e = live.edit(|w| {
        let mut found = None;
        w.query::<&Rigid>().for_each_entity(|e, _| found = Some(e));
        let e = found.unwrap();
        set(
            w,
            e,
            Velocity {
                flags: FLAG_ASLEEP,
                quiet_ticks: 30,
                ..Default::default()
            },
        );
        e
    });
    live.step(1);
    let checkpoint = live.checkpoint();
    let save = live.save();
    let late = |sim: &mut Sim| {
        sim.edit(|w| {
            all_but(w, usize::MAX);
            no_gravity(w);
            step(w).map(drop)
        })
    };
    late(&mut live).unwrap();
    live.edit(|w| {
        let mut pose = w.require::<Transform>(e).0;
        pose.translation.x += 1.;
        w.insert(e, Transform(pose));
        step(w).map(drop)
    })
    .unwrap();
    live.restore(&checkpoint).unwrap();
    let mut loaded = Sim::load::<Partial<10>>(&save).unwrap();
    let mut seen = Vec::new();
    for sim in [&mut live, &mut loaded] {
        let result = late(sim);
        let flags = sim.edit(|w| w.require::<Velocity>(e).flags);
        seen.push((result, flags, sim.hash()));
    }
    assert_eq!(seen[0], seen[1], "the restored world steps unlike a load");
}
