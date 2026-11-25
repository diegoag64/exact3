//! Writes a synthetic earlier-schema save by converting the current second-bell state.
//! The fixture is not a capture from an independently shipped earlier build.
#![forbid(unsafe_code)]
#[path = "../tests/migration_support.rs"]
mod migration_support;
use exact_game_belfry::{Belfry, BelfryArgs, Bell, Climber, PhaseState, RunState};
use exact_game_core::*;
use exact_game_scenario::{Drive, DriveInput, DrivePin};
use migration_support::*;
fn main() {
    let paths: Vec<_> = std::env::args().skip(1).collect();
    assert!(
        paths.is_empty() || paths.len() == 2,
        "pass a release save path and drive path, or no paths for the synthetic fixture"
    );
    let args = BelfryArgs {
        paused: false,
        soot_speed: 0.0,
        cinder_interval: u16::MAX,
    };
    let mut sim = Sim::new::<Belfry>(args, 11, Identity::default()).unwrap();
    let mut drive = Drive {
        arguments: data::encode(&args),
        seed: 11,
        identity: Identity::default(),
        inputs: Vec::new(),
        pins: Vec::new(),
    };
    let bits = sim.world().resource::<RunState>().layout_bits;
    let side = |tier: u32| if bits & (1u8 << tier) == 0 { 4.0 } else { 14.0 };
    let goals = [
        (14.0, 4.4),
        (9.0, 7.4),
        (side(0), 10.4),
        (9.0, 13.4),
        (side(1), 16.4),
        (9.0, 19.4),
        (4.0, 22.4),
        (9.0, 25.4),
        (side(2), 28.4),
        (9.0, 31.4),
    ];
    let mut stage = 0;
    let mut kept = None;
    for _ in 0..6000 {
        let (x, y, velocity, grounded) = {
            let w = sim.world();
            let (e, c) = w
                .query::<&Climber>()
                .iter()
                .next()
                .map(|(e, c)| (e, *c))
                .unwrap();
            let p = w.require::<Transform>(e).0.translation;
            (p.x, p.y, c.velocity.x, c.grounded)
        };
        if grounded
            && y >= goals[stage].1
            && (x - goals[stage].0).abs() < 0.3
            && stage + 1 < goals.len()
        {
            stage += 1;
        }
        let axis = ((goals[stage].0 - x) * 2.0 - velocity * 0.25).clamp(-1.0, 1.0);
        let jump = if grounded && y >= goals[stage].1 && (x - goals[stage].0).abs() >= 0.3 {
            0.0
        } else {
            1.0
        };
        let event = InputEvent {
            at: sim.tick(),
            player: Player(0),
            kind: InputKind::Axis("move".into(), [axis, jump]),
        };
        sim.input(event.clone()).unwrap();
        if kept.is_some() {
            drive.inputs.push(DriveInput {
                enqueue: sim.tick(),
                event,
            });
        }
        sim.step(1);
        let w = sim.world();
        let run = w.resource::<RunState>();
        if run.bells_rung == 2 && kept.is_none() {
            eprintln!("second bell at {}", sim.tick().0);
            kept = Some(sim.save());
        }
        if sim.tick().0.is_multiple_of(500) {
            eprintln!(
                "tick={} stage={stage} x={x} y={y} bells={}",
                sim.tick().0,
                run.bells_rung
            );
        }
        if run.phase == PhaseState::Won {
            drive.pins.push(DrivePin {
                tick: sim.tick(),
                input_cursor: drive.inputs.len() as u64,
            });
            eprintln!("summit tick={} hash={:016x}", sim.tick().0, sim.hash());
            let captured = kept.expect("second bell reached");
            if let [save_path, drive_path] = paths.as_slice() {
                hex(save_path, &captured);
                hex(drive_path, &drive.encode());
                return;
            }
            let save = historical(&captured);
            let loaded = Sim::load::<Continued>(&save).unwrap();
            assert_eq!(loaded.world().resource::<RunState>().bells_rung, 2);
            hex(
                "game/fixtures/belfry/tests/fixtures/second-bell.save.hex",
                &save,
            );
            hex(
                "game/fixtures/belfry/tests/fixtures/summit.drive.hex",
                &drive.encode(),
            );
            return;
        }
    }
    let bells: Vec<_> = sim
        .world()
        .query::<&Bell>()
        .iter()
        .map(|(_, b)| (b.tier, b.rung))
        .collect();
    panic!("drive did not reach the summit: {bells:?}");
}
fn hex(path: &str, bytes: &[u8]) {
    use std::fmt::Write;
    let mut text = String::new();
    for chunk in bytes.chunks(32) {
        for byte in chunk {
            write!(text, "{byte:02x}").unwrap();
        }
        text.push('\n');
    }
    std::fs::write(path, text).unwrap();
}
fn rows<T: Data, U: Data>(bytes: &[u8], convert: impl Fn(T) -> U) -> Vec<u8> {
    let mut r = data::Reader::new(bytes);
    let mut count = 0;
    for _ in 0..r.count().unwrap() {
        r.u32().unwrap();
        count += r.u32().unwrap();
    }
    let mut w = data::Writer::new();
    w.raw(&bytes[..r.position()]);
    for _ in 0..count {
        convert(T::decode(&mut r).unwrap()).encode(&mut w);
    }
    r.finish().unwrap();
    w.into_bytes()
}
fn historical(bytes: &[u8]) -> Vec<u8> {
    use data::{Reader, Shape, Writer};
    let (mut r, mut w) = (Reader::new(bytes), Writer::new());
    w.raw(r.take(12).unwrap());
    Identity::decode(&mut r).unwrap();
    EARLIER.encode(&mut w);
    w.raw(r.take(12).unwrap());
    Shape::decode(&mut r).unwrap().encode(&mut w);
    let mut columns = Vec::new();
    let mut resources = Vec::new();
    for ids in [&mut columns, &mut resources] {
        let n = r.count().unwrap();
        w.len(n);
        for _ in 0..n {
            let id = r.u64().unwrap();
            ids.push(id);
            w.u64(id);
            let storage = r.u8().unwrap();
            w.u8(storage);
            if storage == 0 {
                let shape = Shape::decode(&mut r).unwrap();
                if id == Climber::ID {
                    EarlierClimber::shape().encode(&mut w);
                } else {
                    shape.encode(&mut w);
                }
            } else {
                let digest = r.u64().unwrap();
                w.u64(if id == exact_game_clips::Library::ID {
                    old_library_digest()
                } else {
                    digest
                });
            }
        }
    }
    w.raw(r.take(16).unwrap());
    for _ in 0..3 {
        w.bytes(r.bytes().unwrap());
    }
    for id in columns {
        let bytes = r.bytes().unwrap();
        let out = if id == Climber::ID {
            rows::<Climber, EarlierClimber>(bytes, |c| {
                let Climber {
                    velocity,
                    facing,
                    grounded,
                    coyote,
                    hp,
                    invuln,
                    spark_cooldown,
                    aim,
                    trauma,
                } = c;
                EarlierClimber {
                    velocity,
                    facing,
                    grounded,
                    coyote,
                    hp,
                    invuln: invuln.into(),
                    spark_cooldown,
                    aim,
                    trauma,
                }
            })
        } else if id == exact_game_clips::Playing::ID {
            rows::<EarlierPlaying, EarlierPlaying>(bytes, |mut p| {
                if p.clip == exact_game_clips::ClipId::of("bell_sway") {
                    p.clip = exact_game_clips::ClipId::of("bell_ring");
                }
                p
            })
        } else {
            bytes.to_vec()
        };
        w.bytes(&out);
    }
    w.raw(r.rest());
    w.into_bytes()
}
fn old_library_digest() -> u64 {
    let mut bytes = data::encode(&exact_game_belfry::animation_library());
    let at = bytes.windows(9).position(|w| w == b"bell_sway").unwrap();
    bytes[at..at + 9].copy_from_slice(b"bell_ring");
    let library = data::decode::<exact_game_clips::Library>(&bytes).unwrap();
    Content::default().add(data::encode(&library))
}
