//! Captures taken while a cold rebuild's cursor is mid-range, at quota one, in
//! worlds where a collider moved within its retained envelope before the
//! rebuild began, so a retained index and one built after a load differ. From
//! each capture a loaded, a forked and a restored world each run an operation
//! (none, a despawn of the cursor's next neighbour, a nudge of a collider)
//! beside the world that kept running, then step until the rebuild completes;
//! cursor, touching set, wake set and digest are compared after every step.
use super::common::*;
use super::edit_tier::*;

/// What a world shows after a step.
#[derive(Debug, PartialEq)]
struct Seen {
    cursor: RebuildState,
    touching: Vec<Pair>,
    awake: Vec<u32>,
    hash: u64,
}

fn seen(sim: &mut Sim) -> Seen {
    let hash = sim.hash();
    sim.edit(|w| {
        let mut awake = Vec::new();
        w.query::<&Velocity>().for_each_entity(|e, v| {
            if v.flags & FLAG_ASLEEP == 0 {
                awake.push(e.index);
            }
        });
        Seen {
            cursor: *w.resource::<RebuildState>(),
            touching: w
                .resource::<TouchingSet>()
                .0
                .iter()
                .map(|(k, _)| *k)
                .collect(),
            awake,
            hash,
        }
    })
}

fn sensor(w: &mut World, x: f32, half: f32) -> Entity {
    let e = body(w, x, 0., MotionKind::STATIC, block(half, 0.5));
    let mut c = *w.require::<Collider>(e);
    c.sensor = true;
    w.insert(e, c);
    e
}

fn moved(w: &mut World, e: Entity, x: f32) {
    let mut pose = w.require::<Transform>(e).0;
    pose.translation.x = x;
    w.insert(e, Transform(pose));
}

/// The worlds: `A < B < C (< D)` by entity index.
/// - `retained`: B starts 0.03 from A, moves 0.2 away in one step and stops,
///   so its retained envelope, fitted over that motion, still meets A while a
///   fresh one does not; C overlaps A.
/// - `sensors`: four overlapping static sensors.
/// - `settled`: a row of boxes dropped onto a floor, settled asleep, so each
///   moved a little from where its envelope was fitted.
fn world(kind: &str) -> Sim {
    let mut sim = scene();
    match kind {
        "retained" => {
            let b = sim.edit(|w| {
                no_gravity(w);
                sensor(w, 0., 0.5);
                let b = sensor(w, 0.98, 0.45);
                set(
                    w,
                    b,
                    Rigid {
                        motion_kind: MotionKind::DYNAMIC,
                        ..Default::default()
                    },
                );
                sensor(w, -0.6, 0.5);
                sensor(w, 4., 0.5);
                b
            });
            sim.step(1);
            sim.edit(|w| velocity(w, b, 12., 0.));
            sim.step(1);
            sim.edit(|w| velocity(w, b, 0., 0.));
            sim.step(1);
        }
        "sensors" => {
            sim.edit(|w| {
                for i in 0..4 {
                    sensor(w, 0.2 * i as f32, 0.5);
                }
            });
            sim.step(1);
        }
        _ => {
            sim.edit(|w| {
                w.resource_mut::<PhysicsConfig>().quiet_ticks = 8;
                body(w, 0., -0.5, MotionKind::STATIC, block(8., 0.5));
                for i in 0..6 {
                    let x = -5. + 1.9 * i as f32;
                    body(w, x, 0.52, MotionKind::DYNAMIC, block(0.5, 0.5));
                    body(w, x + 0.95, 0.53, MotionKind::DYNAMIC, block(0.4, 0.5));
                }
            });
            sim.step(90);
        }
    }
    sim.edit(begin_cold_rebuild);
    sim
}

/// The operation each path and the live world run after the capture.
fn operate(sim: &mut Sim, op: &str) {
    sim.edit(|w| {
        let cursor = w.resource::<RebuildState>().cursor;
        let mut colliders = Vec::new();
        w.query::<&Collider>()
            .for_each_entity(|e, _| colliders.push(e));
        colliders.sort_by_key(|e| e.index);
        let next = colliders
            .iter()
            .find(|e| e.index > cursor.low.index && e.index >= cursor.high.index)
            .copied();
        match (op, next) {
            ("despawn_next", Some(e)) => {
                w.despawn(e);
            }
            ("nudge", Some(e)) => {
                let x = w.require::<Transform>(e).0.translation.x;
                moved(w, e, x + 0.01);
            }
            _ => {}
        }
    });
}

/// Where each path first differs from the live world, for one world and
/// operation, over every mid-range capture.
fn run(kind: &str, op: &str, arm: Option<fn(&mut World)>) -> (usize, Vec<String>) {
    let mut found = Vec::new();
    let mut captures = 0;
    let budget = exact_game_core::ForkBudget {
        ticks: 64,
        bytes: 1 << 20,
    };
    for tick in 0..32 {
        // The world that kept running: built again and stepped to the capture.
        let mut live = world(kind);
        if let Some(arm) = arm {
            live.edit(arm);
        }
        live.step(tick);
        if live.world().resource::<RebuildState>().pending == 0 {
            break;
        }
        captures += 1;
        let save = live.save();
        let mut paths = vec![
            ("loaded", Sim::load::<Scene>(&save).unwrap()),
            ("forked", live.fork(budget).unwrap()),
        ];
        let mut restored = live.fork(budget).unwrap();
        restored.hold_confirmation();
        let checkpoint = restored.checkpoint();
        restored.step(2);
        restored.restore(&checkpoint).unwrap();
        paths.push(("restored", restored));
        let copy = &mut live;
        operate(copy, op);
        for (_, sim) in &mut paths {
            operate(sim, op);
        }
        for at in 0..32 {
            let accepted = copy.edit(|w| step(w).is_ok());
            let want = seen(copy);
            paths.retain_mut(|(path, sim)| {
                let ok = sim.edit(|w| step(w).is_ok());
                let got = seen(sim);
                let what = if ok != accepted {
                    Some(format!("accepted {ok}, live {accepted}"))
                } else if got.cursor != want.cursor {
                    Some(format!("cursor {:?}, live {:?}", got.cursor, want.cursor))
                } else if got.touching != want.touching {
                    Some(format!(
                        "touching {:?}, live {:?}",
                        got.touching, want.touching
                    ))
                } else if got.awake != want.awake {
                    Some("wake set".into())
                } else if got.hash != want.hash {
                    Some("digest".into())
                } else {
                    None
                };
                if let Some(what) = &what {
                    found.push(format!(
                        "{TIER} {kind} {op} capture {tick} {path} step {at}: {what}"
                    ));
                }
                what.is_none()
            });
            if want.cursor.pending == 0 && at > 0 {
                break;
            }
        }
    }
    (captures, found)
}

/// Every continuation that differs, over the three worlds and three
/// operations; `arm` seeds the world that kept running.
pub(super) fn check(arm: Option<fn(&mut World)>) -> Vec<String> {
    let mut all = Vec::new();
    for kind in ["retained", "sensors", "settled"] {
        for op in ["none", "despawn_next", "nudge"] {
            let (captures, found) = run(kind, op, arm);
            println!(
                "{TIER} {kind} {op}: {captures} mid-range captures, {} differ",
                found.len()
            );
            assert!(captures >= 2, "{kind}: the rebuild was not mid-range twice");
            all.extend(found);
        }
    }
    for line in &all {
        println!("{line}");
    }
    all
}
