mod support;

use exact_game_core::{InputKind, Player};
use exact_game_greybox::Args;
use exact_game_session::DeviceEvent;
use support::{read, run, session};

#[test]
fn split_motion_adds_to_the_keys_for_one_tick() {
    let mut s = session(Args::default());
    let mut b = exact_game_session::Bindings::new();
    b.bind_axis(Player(0), "look", "PointerMotion", Default::default())
        .unwrap();
    b.bind_composite(
        Player(0),
        "look",
        ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"],
        Default::default(),
    )
    .unwrap();
    s.rebind(b).unwrap();
    run(&mut s, 1);
    s.device(DeviceEvent::Key("ArrowRight".into(), true))
        .unwrap();
    s.device(DeviceEvent::Motion([100.0, 0.0])).unwrap();
    s.device(DeviceEvent::PointerLock(true)).unwrap();
    for _ in 0..8 {
        s.device(DeviceEvent::Motion([0.00390625, 0.001953125]))
            .unwrap();
    }
    let axis = |s: &mut exact_game_session::Session| {
        read(s, |sim| {
            sim.holding()
                .into_iter()
                .find_map(|e| match e.kind {
                    InputKind::Axis(n, v) if n == "look" => Some(v),
                    _ => None,
                })
                .unwrap()
        })
    };
    run(&mut s, 1);
    assert_eq!(axis(&mut s), [1.03125, -0.015625]);
    run(&mut s, 1);
    assert_eq!(axis(&mut s), [1.0, 0.0]);
}

use exact_game_core::{Tick, Transform, ViewId};
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
use exact_game_native::{Event, World};

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
const CASES: &str = include_str!("../../../session/tests/fixtures/pointer-travel.txt");

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn host_grid(round_callbacks: bool) -> Result<(), String> {
    for row in CASES.lines().filter(|r| !r.starts_with('#')) {
        let mut pairs = row.split('|').map(|pair| {
            let mut parts = pair.split_whitespace().map(|n| n.parse::<f64>().unwrap());
            [parts.next().unwrap(), parts.next().unwrap()]
        });
        let [x, y] = pairs.next().unwrap();
        let expected = [x as f32, -(y as f32)].map(|v| v / 64.0 * 0.0025);
        let mut host = World::new(
            session(Args::default()),
            Some(exact_game_greybox::bindings()),
            Box::new(()),
        )?;
        host.apply(Event::PointerLock(true))?;
        for mut delta in pairs {
            if round_callbacks {
                delta = delta.map(|v| (v * 64.0).round() / 64.0);
            }
            host.apply(Event::Motion(delta))?;
        }
        host.session.advance(1)?;
        let observed = host
            .sim()
            .holding()
            .into_iter()
            .find_map(|e| match e.kind {
                InputKind::Axis(n, v) if n == "look" => Some(v),
                _ => None,
            })
            .unwrap_or_default();
        if observed != expected {
            return Err(format!("{row}: {observed:?} != {expected:?}"));
        }
    }
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
#[test]
fn window_callbacks_sum_before_the_tick_grid() {
    host_grid(false).unwrap();
}
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
#[test]
#[cfg(debug_assertions)]
fn rounding_each_callback_loses_subgrid_motion() {
    assert!(host_grid(true).is_err());
}

fn history(regrant: bool, rewind: bool) -> bool {
    let mut s = session(Args::default());
    s.advance(1).unwrap();
    let before = s.view(ViewId(0)).unwrap().camera().unwrap().0.pose.rotation;
    s.device(DeviceEvent::PointerLock(true)).unwrap();
    s.device(DeviceEvent::Motion([100., 0.])).unwrap();
    let bytes = s.save().unwrap();
    s.hold().unwrap();
    s.advance(1).unwrap();
    if rewind {
        s.rewind().unwrap();
    } else {
        s.load(&bytes).unwrap();
    }
    if regrant {
        s.device(DeviceEvent::PointerLock(true)).unwrap();
    }
    s.device(DeviceEvent::Motion([100., 0.])).unwrap();
    s.advance(1).unwrap();
    s.view(ViewId(0)).unwrap().camera().unwrap().0.pose.rotation == before
}
#[test]
fn load_and_rewind_discard_grant_and_pending_turn() {
    for rewind in [false, true] {
        assert!(history(false, rewind));
    }
}
#[test]
#[cfg(debug_assertions)]
fn granting_the_replaced_world_turns_the_camera() {
    for rewind in [false, true] {
        assert!(!history(true, rewind));
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
#[test]
fn the_window_rejects_a_grant_and_motion_queued_before_load() {
    use exact_game_native::Capture;
    let mut world = World::new(
        session(Args::default()),
        Some(exact_game_greybox::bindings()),
        Box::new(()),
    )
    .unwrap();
    let old = world.session.device_epoch();
    let save = world.session.save().unwrap();
    world.session.load(&save).unwrap();
    let fresh = world.session.device_epoch();
    assert_ne!(old, fresh);
    for (grant, motion, axis) in [(old, old, 0.), (fresh, old, 0.), (fresh, fresh, 0.25)] {
        world
            .apply(Event::Captured(grant, Capture::Lock(true)))
            .unwrap();
        world
            .apply(Event::Captured(motion, Capture::Motion([100., 0.])))
            .unwrap();
        world.session.advance(1).unwrap();
        let look = world
            .sim()
            .holding()
            .into_iter()
            .find_map(|e| match e.kind {
                InputKind::Axis(n, value) if n == "look" => Some(value[0]),
                _ => None,
            })
            .unwrap_or_default();
        assert_eq!(look, axis);
    }
}

#[test]
fn the_presented_camera_turns_by_a_quarter_radian() {
    let mut s = session(Args::default());
    run(&mut s, 1);
    let before = s.view(ViewId(0)).unwrap().camera().unwrap().0.pose.rotation;
    s.device(DeviceEvent::PointerLock(true)).unwrap();
    s.device(DeviceEvent::Motion([100.0, 0.0])).unwrap();
    run(&mut s, 1);
    use exact_game_core::math::{Quat, Vec3};
    let want = Quat::from_axis_angle(Vec3::Y, -0.25) * before;
    let actual = s.view(ViewId(0)).unwrap().camera().unwrap().0.pose.rotation;
    assert!((actual.rotate(Vec3::Z) - want.rotate(Vec3::Z)).length() < 0.00001);
    let pose = read(&mut s, |sim| {
        sim.world()
            .require::<Transform>(support::world_player(sim))
            .0
    });
    run(&mut s, 8);
    assert_eq!(s.next_tick().unwrap(), Tick(10));
    assert_eq!(
        pose,
        read(&mut s, |sim| sim
            .world()
            .require::<Transform>(support::world_player(sim))
            .0)
    );
}

fn neutral_after_loss(omit_loss: bool) -> Result<bool, String> {
    for kind in 0..4 {
        let mut s = session(Args::default());
        s.device(DeviceEvent::PointerLock(true))?;
        s.device(DeviceEvent::Motion([80.0, 20.0]))?;
        if !omit_loss {
            match kind {
                0 => s.device(DeviceEvent::Focus(false))?,
                1 => s.device(DeviceEvent::PointerLock(false))?,
                2 => s.rebind(exact_game_session::Bindings::new())?,
                _ => {
                    s.device(DeviceEvent::PointerLock(false))?;
                    s.device(DeviceEvent::Focus(false))?;
                }
            }
        }
        s.device(DeviceEvent::Motion([80.0, 0.0]))?;
        run(&mut s, 1);
        let facing = read(&mut s, |sim| {
            sim.world()
                .require::<Transform>(support::world_player(sim))
                .0
                .rotation
        });
        if facing != exact_game_core::math::Quat::IDENTITY {
            return Ok(false);
        }
    }
    Ok(true)
}
#[test]
fn revocation_focus_and_withdrawal_drop_pending_motion() {
    assert!(neutral_after_loss(false).unwrap());
}
#[test]
#[cfg(debug_assertions)]
fn keeping_the_host_grant_admits_the_unowned_turn() {
    assert!(!neutral_after_loss(true).unwrap());
}

fn corrected_turn(keep_reset: bool) -> bool {
    use exact_game_replay::{Frame, Rollback};
    let mut live = session(Args::default());
    let _record = read(&mut live, |s| s.record_inputs());
    live.device(DeviceEvent::PointerLock(true)).unwrap();
    live.device(DeviceEvent::Motion([100.0, 0.0])).unwrap();
    run(&mut live, 1);
    let log = read(&mut live, |s| s.inputs_queued(0).unwrap());
    assert_eq!(log.len(), 2);
    let mut corrected = Rollback::new(support::field(Args::default()));
    corrected.advance([]).unwrap();
    corrected.advance([]).unwrap();
    let late = Frame::Player {
        tick: Tick(0),
        ordinal: 0,
        player: Player(0),
        events: log
            .into_iter()
            .map(|(_, e)| e)
            .filter(|e| keep_reset || e.at == Tick(0))
            .collect(),
    };
    assert_eq!(corrected.receive(late).unwrap().resimulated_ticks, 2);
    run(&mut live, 1);
    for _ in 0..3 {
        if corrected.sim().hash() != live.hash().unwrap() {
            return false;
        }
        run(&mut live, 1);
        corrected.advance([]).unwrap();
    }
    true
}
#[test]
fn a_late_turn_rolls_back_across_the_consuming_tick() {
    assert!(corrected_turn(true));
}
#[cfg(debug_assertions)]
#[test]
fn a_recording_that_keeps_turning_the_next_tick_is_refused() {
    assert!(!corrected_turn(false));
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn pause_drops_capture(game_pause: bool) {
    let mut world = World::new(
        session(Args::default()),
        Some(exact_game_greybox::bindings()),
        Box::new(()),
    )
    .unwrap();
    world.apply(Event::PointerLock(true)).unwrap();
    world.apply(Event::Motion([100.0, 0.0])).unwrap();
    for paused in [true, false] {
        if game_pause {
            let args = Args {
                paused,
                ..Args::default()
            };
            world
                .session
                .input(exact_game_core::InputEvent {
                    at: world.sim().tick(),
                    player: Player(0),
                    kind: InputKind::Arguments(exact_game_core::data::encode(&args)),
                })
                .unwrap();
        } else {
            world.apply(Event::Suspend(paused)).unwrap();
            if !paused {
                world.apply(Event::Focus(true)).unwrap();
            }
        }
        world.session.advance(1).unwrap();
    }
    let rotation = |w: &World| {
        w.sim()
            .world()
            .require::<Transform>(support::world_player(w.sim()))
            .0
            .rotation
    };
    let neutral = exact_game_core::math::Quat::IDENTITY;
    assert_eq!(rotation(&world), neutral, "pending turn survived pause");
    world.apply(Event::Motion([100.0, 0.0])).unwrap();
    world.session.advance(1).unwrap();
    assert_eq!(rotation(&world), neutral, "grant survived pause");
    world.apply(Event::PointerLock(true)).unwrap();
    world.apply(Event::Motion([100.0, 0.0])).unwrap();
    world.session.advance(1).unwrap();
    assert_ne!(rotation(&world), neutral);
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
#[test]
fn argument_pause_ends_capture() {
    pause_drops_capture(true);
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
#[test]
fn host_suspension_ends_capture() {
    pause_drops_capture(false);
}
