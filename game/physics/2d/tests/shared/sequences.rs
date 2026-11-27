//! Sequences of two operations, each an edit of the table, a removal, a
//! re-addition or an edit the step refuses, followed by a step, the repair of
//! every refusal and 120 more steps. A save, a fork and a checkpoint are taken
//! at every position of the sequence; from each, the loaded, forked and restored
//! worlds run what remains beside the world that kept running and are compared
//! after every operation: digest, wake set, owed record, and whether each step
//! was accepted and with what refusal. At the capture, a load followed by a save
//! reproduces the saved bytes, and so do the fork's and the restored world's.
//! Two restores are taken in this store: over an edit and eight steps
//! ("restored") and over eight steps alone ("rewound"). The first accepted step of every path
//! reports how it obtained its indices, and that is asserted: a load and a fork
//! rebuild; a same-store restore repairs from the marks unless the captured
//! world holds an edit the step refuses, when the repair is refused and the
//! index is rebuilt. After that each path reports what the live world reports,
//! and for its first steps its index equals one rebuilt from the rows.
use super::fixture::{
    distance, edits, motion_edits, wake_set, without_owed, Edit, Fixture, WakeSet, TICKS,
};
use super::{common::*, edit_tier::*};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// The edits the step refuses, each undone by [`repair`].
fn refusals() -> Vec<Edit> {
    vec![
        ("invalid_setting", |w, _| {
            w.resource_mut::<PhysicsConfig>().slop = -1.
        }),
        ("invalid_dt", |w, _| {
            w.resource_mut::<PhysicsConfig>().dt = 0.
        }),
        ("invalid_joint", |w, f| {
            let refused = w.spawn(());
            set(w, refused, distance(f.bob, f.bob));
        }),
        ("invalid_body", |w, f| {
            let mut mass = *w.require::<Mass>(f.passenger);
            mass.inv_mass = -1.;
            set(w, f.passenger, mass);
        }),
        ("reparent", |w, f| {
            w.set_parent(f.passenger, Some(f.anchor)).unwrap();
        }),
        ("invalid_child", |w, f| {
            let at = Pose {
                translation: Vec3::new(-1., 0., 0.),
                scale: Vec3::splat(2.),
                ..Pose::IDENTITY
            };
            let child = w.spawn((Transform(at), Collider::new(block(0.25, 0.25))));
            w.set_parent(child, Some(f.passenger)).unwrap();
        }),
    ]
}

/// Undoes every refused edit of [`refusals`], writing nothing where none is
/// present.
fn repair(w: &mut World, f: &Fixture) {
    let config = *w.resource::<PhysicsConfig>();
    let default = PhysicsConfig::default();
    if config.slop < 0. {
        w.resource_mut::<PhysicsConfig>().slop = default.slop;
    }
    if config.dt <= 0. {
        w.resource_mut::<PhysicsConfig>().dt = default.dt;
    }
    let mut refused = Vec::new();
    w.query::<&Joint>().for_each_entity(|e, j| {
        if j.endpoints[0] == j.endpoints[1] {
            refused.push(e);
        }
    });
    for e in refused {
        w.despawn(e);
    }
    let mut mass = *w.require::<Mass>(f.passenger);
    if mass.inv_mass < 0. {
        mass.inv_mass = 1.;
        set(w, f.passenger, mass);
    }
    if w.parent(f.passenger).is_some() {
        w.set_parent(f.passenger, None).unwrap();
    }
    let children: Vec<Entity> = w.children(f.passenger).collect();
    for child in children {
        let pose = w.require::<Transform>(child).0;
        if pose.scale == Vec3::ONE {
            continue;
        }
        if CHILDREN {
            w.insert(
                child,
                Transform(Pose {
                    scale: Vec3::ONE,
                    ..pose
                }),
            );
        } else {
            w.despawn(child);
        }
    }
}

/// The removals and additions the table does not make: a joint between two
/// sleepers joined to nothing else, the removal of every joint and body the
/// operations added, and, where the tier composes children, a child's material.
fn additions() -> Vec<Edit> {
    let mut all: Vec<Edit> = vec![
        ("add_free_joint", |w, f| {
            let joint = w.spawn(());
            set(
                w,
                joint,
                Joint {
                    rest_length: 2.5,
                    ..distance(f.drifter, f.passenger)
                },
            );
        }),
        ("remove_added", |w, _| {
            let mut added = Vec::new();
            w.query::<&Joint>().for_each_entity(|e, j| {
                if j.rest_length == 1.5 || j.rest_length == 2.5 {
                    added.push(e);
                }
            });
            w.query::<&Collider>().for_each_entity(|e, c| {
                if c.shape == circle(0.75) {
                    added.push(e);
                }
            });
            for e in added {
                w.despawn(e);
            }
        }),
    ];
    if CHILDREN {
        all.push(("child_material", |w, f| {
            let children: Vec<Entity> = w.children(f.support).collect();
            for child in children {
                w.insert(
                    child,
                    Material {
                        friction: 0.25,
                        restitution: 0.,
                    },
                );
            }
        }));
    }
    all
}

/// Every operation a sequence draws from: the table's edits, the matrix's
/// motion edits, the removals and additions, and the refused edits.
pub(super) fn operations() -> Vec<Edit> {
    let mut all = edits();
    all.extend(motion_edits());
    all.extend(additions());
    all.extend(refusals());
    all
}

#[derive(Clone, Copy)]
enum Act {
    Edit(Edit),
    Repair,
    Step,
}

/// What a path shows after each operation.
type Seen = (u64, WakeSet, Owed);

fn seen(sim: &mut Sim, f: &Fixture) -> Seen {
    (sim.hash(), wake_set(sim, f), owed(sim))
}

/// What differs between two paths' observations, if anything.
fn differs(seen: &Seen, live: &Seen) -> Option<String> {
    if seen.0 != live.0 {
        Some("digest".into())
    } else if seen.1 != live.1 {
        Some("wake set".into())
    } else if seen.2 != live.2 {
        Some(format!("owed {:?}, live {:?}", seen.2, live.2))
    } else {
        None
    }
}

/// Does `act`; a step returns whether it was accepted, and with what refusal.
fn act(sim: &mut Sim, f: &Fixture, act: Act) -> Option<Result<(), StepError>> {
    match act {
        Act::Edit((_, edit)) => sim.edit(|w| edit(w, f)),
        Act::Repair => sim.edit(|w| repair(w, f)),
        Act::Step => return Some(sim.edit(|w| step(w).map(|_| ()))),
    }
    None
}

/// Where a case's paths first differ from the world that kept running.
#[derive(Clone, Debug)]
pub(super) struct Differ {
    pub sequence: String,
    pub capture: usize,
    pub path: &'static str,
    pub at: usize,
    pub what: String,
}

/// How a sequence's captures are mutated, to show the comparison refuses it.
#[derive(Clone, Copy)]
pub(super) enum Seed {
    None,
    /// The loaded world reads a save with the owed record left out.
    DropOwed,
    /// The forked world is not repaired.
    SkipRepair,
    /// Armed on each same-store restore before it is taken: the tier's next
    /// mark repair drops one marked row (the library's unit tests arm it).
    #[allow(dead_code)]
    Arm(fn(&mut World)),
}

fn guarded<T>(run: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(run)).map_err(|panic| {
        let text = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()));
        format!("panics: {}", text.unwrap_or_default())
    })
}

/// The loaded, forked and restored worlds at a capture, or why one could not
/// be made; with `loaded_only`, the loaded world alone. Each one's save is the
/// live save.
fn capture(
    live: &mut Sim,
    f: &Fixture,
    seed: Seed,
    loaded_only: bool,
) -> Vec<(&'static str, Result<Sim, String>)> {
    let save = live.save();
    let record = owed(live);
    let budget = exact_game_core::ForkBudget {
        ticks: TICKS + 8,
        bytes: 1 << 16,
    };
    let loaded = guarded(|| {
        let bytes = match seed {
            Seed::DropOwed if record != Owed::default() => without_owed(&save, &record),
            _ => save.clone(),
        };
        let loaded = Sim::load::<Scene>(&bytes).map_err(|e| format!("load refused: {e:?}"))?;
        match matches!(seed, Seed::None) && loaded.save() != save {
            true => Err("a load and a save change the bytes".to_string()),
            false => Ok(loaded),
        }
    })
    .and_then(|r| r);
    if loaded_only {
        return vec![("loaded", loaded)];
    }
    let forked = guarded(|| {
        let fork = live
            .fork(budget)
            .map_err(|e| format!("fork refused: {e:?}"))?;
        match fork.save() != save {
            true => Err("the fork's save differs".to_string()),
            false => Ok(fork),
        }
    })
    .and_then(|r| r);
    let mut restore = |changed: bool| {
        guarded(|| {
            let mut sim = live
                .fork(budget)
                .map_err(|e| format!("fork refused: {e:?}"))?;
            let checkpoint = sim.checkpoint();
            if changed {
                let ends = edits().into_iter().find(|e| e.0 == "joint_endpoints");
                sim.edit(|w| {
                    velocity(w, f.passenger, 1., 1.);
                    (ends.expect("the table moves a joint's endpoint").1)(w, f);
                });
            } else {
                sim.edit(|w| repair(w, f));
            }
            // Over eight steps the touching set and the manifold rows change.
            for _ in 0..8 {
                let _ = sim.edit(|w| step(w).map(|_| ()));
            }
            if let Seed::Arm(arm) = seed {
                sim.edit(arm);
            }
            sim.restore(&checkpoint)
                .map_err(|e| format!("restore refused: {e:?}"))?;
            match sim.save() != save {
                true => Err("the restored save differs".to_string()),
                false => Ok(sim),
            }
        })
        .and_then(|r| r)
    };
    vec![
        ("loaded", loaded),
        ("forked", forked),
        ("restored", restore(true)),
        ("rewound", restore(false)),
    ]
}

/// Runs one sequence and returns where its paths differ.
pub(super) fn sequence(
    first: Edit,
    second: Edit,
    asleep: bool,
    seed: Seed,
    ticks: u64,
    loaded_only: bool,
) -> Vec<Differ> {
    let state = if asleep { "asleep" } else { "awake" };
    let id = format!("{TIER}_{}_{}_{state}", first.0, second.0);
    let differ = |capture, path, at, what: String| Differ {
        sequence: id.clone(),
        capture,
        path,
        at,
        what,
    };
    let mut live = scene();
    let targeted = [first.0, second.0].iter().any(|n| n.ends_with("_target"));
    let fixture = live.edit(|w| {
        w.resource_mut::<PhysicsConfig>().quiet_ticks = if asleep { 2 } else { u16::MAX.into() };
        Fixture::new(w, targeted)
    });
    live.step(4);
    let mut acts = vec![Act::Edit(first), Act::Edit(second), Act::Step, Act::Repair];
    acts.extend((0..ticks).map(|_| Act::Step));
    // Whether the captured world holds an edit the step refuses: a restore to
    // it refuses the repair and rebuilds. A throwaway fork's step shows it.
    let pending = |live: &mut Sim| {
        let budget = exact_game_core::ForkBudget {
            ticks: 2,
            bytes: 1 << 16,
        };
        let mut probe = live.fork(budget).expect("a probe fork");
        probe.edit(|w| step(w).is_err())
    };
    // Each path, with the indices its first accepted step must report, until
    // that step, and how many steps more its index is compared with a rebuild.
    let mut paths: Vec<(usize, &'static str, Sim, Option<Indices>, u32)> = Vec::new();
    let mut found = Vec::new();
    for (at, &next) in acts.iter().enumerate() {
        if at <= 4 {
            let pending = pending(&mut live);
            let live_seen = seen(&mut live, &fixture);
            for (path, sim) in capture(&mut live, &fixture, seed, loaded_only) {
                match sim.and_then(
                    |mut sim| match differs(&seen(&mut sim, &fixture), &live_seen) {
                        // A world holding a refused edit has no index to compare.
                        None if !pending && !sim.edit(|w| rebuilt_equals(w)) => {
                            Err("index differs from a rebuild at the capture".into())
                        }
                        None => Ok(sim),
                        Some(what) => Err(format!("{what} at the capture")),
                    },
                ) {
                    Ok(sim) => {
                        let first = match path {
                            "restored" | "rewound" if !pending => Indices::Repaired,
                            _ => Indices::Rebuilt,
                        };
                        paths.push((at, path, sim, Some(first), 4));
                    }
                    Err(what) => found.push(differ(at, path, at, what)),
                }
            }
        }
        let live_result = guarded(|| {
            let result = act(&mut live, &fixture, next);
            (result, seen(&mut live, &fixture), indices(&mut live))
        });
        let Ok(live_result) = live_result else {
            found.push(differ(at, "live", at, live_result.unwrap_err()));
            return found;
        };
        let mut kept = Vec::new();
        for (capture, path, mut sim, mut first, mut checks) in paths.drain(..) {
            let next = match (seed, path, next) {
                (Seed::SkipRepair, "forked", Act::Repair) => Act::Step,
                _ => next,
            };
            let other = guarded(|| {
                let result = act(&mut sim, &fixture, next);
                let accepted = matches!(result, Some(Ok(())));
                let rebuilt = checks == 0 || !accepted || sim.edit(|w| rebuilt_equals(w));
                (result, seen(&mut sim, &fixture), indices(&mut sim), rebuilt)
            });
            checks = checks.saturating_sub(1);
            // A refused step drops the index: the next accepted step rebuilds.
            if let Ok((Some(Err(_)), ..)) = &other {
                first = first.map(|_| Indices::Rebuilt);
            }
            let accepted = matches!(live_result.0, Some(Ok(())));
            let what = match &other {
                Err(panic) => Some(panic.clone()),
                Ok((result, ..)) if *result != live_result.0 => {
                    Some(format!("step {:?}, live {:?}", result, live_result.0))
                }
                Ok((.., false)) => Some("index differs from a rebuild".into()),
                Ok((_, _, got, _)) if accepted => {
                    let want = first.take().unwrap_or(live_result.2);
                    match *got == want {
                        true => differs(&other.as_ref().unwrap().1, &live_result.1),
                        false => Some(format!("indices {got:?}, expected {want:?}")),
                    }
                }
                Ok((_, seen, ..)) => differs(seen, &live_result.1),
            };
            match what {
                Some(what) => found.push(differ(capture, path, at, what)),
                None => kept.push((capture, path, sim, first, checks)),
            }
        }
        paths = kept;
    }
    found
}

/// Runs `cases` of `ticks` closing steps on a few threads, each making its own
/// worlds, and returns where they differ.
pub(super) fn run(cases: &[(Edit, Edit, bool)], seed: Seed, ticks: u64) -> Vec<Differ> {
    run_paths(cases, seed, ticks, false)
}

/// As [`run`], comparing the loaded world alone where `loaded_only`.
fn run_paths(
    cases: &[(Edit, Edit, bool)],
    seed: Seed,
    ticks: u64,
    loaded_only: bool,
) -> Vec<Differ> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let found = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads.min(cases.len()) {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&(first, second, asleep)) = cases.get(at) else {
                    break;
                };
                let differ = sequence(first, second, asleep, seed, ticks, loaded_only);
                found.lock().unwrap().extend(differ);
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort_by(|a, b| (&a.sequence, a.capture, a.path).cmp(&(&b.sequence, b.capture, b.path)));
    found
}

pub(super) fn report(found: &[Differ]) {
    for d in found {
        println!(
            "{} capture {} {} at {}: {}",
            d.sequence, d.capture, d.path, d.at, d.what
        );
    }
}

/// The named sequence, asleep, where the tier has both operations.
pub(super) fn named(first: &str, second: &str) -> Option<(Edit, Edit, bool)> {
    let ops = operations();
    let find = |name: &str| ops.iter().find(|op| op.0 == name).copied();
    Some((find(first)?, find(second)?, true))
}

/// The sequences the readings found: a transient joint, a removed joint
/// beside a refused step, an edit beside a refused child pose, a load of a
/// refused setting, a reparent, and a target beside a child's edit.
const READINGS: [(&str, &str); 6] = [
    ("add_free_joint", "remove_added"),
    ("remove_joint", "invalid_dt"),
    ("body_mass", "invalid_child"),
    ("invalid_setting", "velocity"),
    ("reparent", "body_mass"),
    ("kinematic_target", "child_material"),
];

/// Runs the readings' sequences, where the tier has both operations, with
/// `ticks` closing steps; returns how many ran and where they differ.
pub(super) fn readings(ticks: u64) -> (usize, Vec<Differ>) {
    let cases: Vec<_> = READINGS.iter().filter_map(|&(a, b)| named(a, b)).collect();
    let found = run(&cases, Seed::None, ticks);
    report(&found);
    (cases.len(), found)
}

/// Runs the tier's blocking sequence with two closing steps, on the loaded
/// world at each capture; returns where it differs.
pub(super) fn blocking() -> Vec<Differ> {
    let (first, second) = BLOCKING;
    let found = run_paths(&[named(first, second).unwrap()], Seed::None, 2, true);
    report(&found);
    found
}
