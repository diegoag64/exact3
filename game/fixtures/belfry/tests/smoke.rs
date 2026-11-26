use exact_game_belfry::{
    add_producers, bindings, Belfry, BelfryArgs, Climber, PhaseState, RunState,
};
use exact_game_core::*;
use exact_game_input::{ConnectionId, Device, Hub, RawEvent};
use exact_game_render_core::Renderer;

#[test]
fn physical_wasd_axes_move_the_climber_in_their_named_directions() {
    for (code, axis) in [
        ("KeyW", [0.0, 1.0]),
        ("KeyA", [-1.0, 0.0]),
        ("KeyS", [0.0, -1.0]),
        ("KeyD", [1.0, 0.0]),
    ] {
        let mut sim = Sim::new::<Belfry>(BelfryArgs::default(), 11, Identity::default()).unwrap();
        if code != "KeyS" {
            sim.step(30);
        }
        let mut hub = Hub::new(bindings());
        let keyboard = ConnectionId(1);
        hub.join(keyboard, Device::keyboard("test"), Some(Player(0)), Tick(0))
            .unwrap();
        let [event] = hub
            .raw(
                keyboard,
                RawEvent::Key {
                    code: code.into(),
                    down: true,
                },
                sim.tick(),
            )
            .try_into()
            .unwrap();
        assert_eq!(event.kind, InputKind::Axis("move".into(), axis));
        let entity = sim.world().query::<&Climber>().iter().next().unwrap().0;
        let before = sim.world().require::<Transform>(entity).0.translation;
        sim.input(event).unwrap();
        sim.step(1);
        let after = sim.world().require::<Transform>(entity).0.translation;
        assert!(
            (after.x - before.x) * axis[0] + (after.y - before.y) * axis[1] > 0.0,
            "{code}: {before:?} -> {after:?}"
        );
    }
}

#[test]
fn first_tick_and_picture() {
    let mut sim = Sim::new::<Belfry>(BelfryArgs::default(), 11, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 960.0,
            height: 540.0,
        },
        1.0,
    );
    let mut renderer = Renderer::new(Default::default(), 1, 1);
    add_producers(&mut renderer);
    let mut views = [&mut view];
    renderer.advance(&mut sim, &mut views, 30, &Settings::default());
    let report = renderer.report(&sim, views[0], 0.0);
    assert!(!report.seen.is_empty(), "expected drawn looks in report");

    let w = sim.world();
    let run = w.resource::<RunState>();
    assert_eq!(run.phase, PhaseState::Climbing);
    assert_eq!(run.run_ticks, 30);
    let (e, climber) = w
        .query::<&Climber>()
        .iter()
        .next()
        .map(|(e, c)| (e, *c))
        .unwrap();
    let y = w.require::<WorldPose>(e).0.translation.y;
    eprintln!(
        "After 30 ticks: grounded={}, y={:.4}, soot_y={:.4}, seen={}",
        climber.grounded,
        y,
        run.soot_y,
        report.seen.len()
    );
    assert!(climber.grounded, "climber should land on stone floor");
}

#[test]
fn jump_through_one_way_platform_and_land() {
    let mut sim = Sim::new::<Belfry>(BelfryArgs::default(), 11, Identity::default()).unwrap();
    sim.step(30); // settle on floor at x=9.0, y=~1.45

    // Move right under the right ledge (x=11..15, y=3)
    sim.input(InputEvent {
        at: sim.tick(),
        player: Player(0),
        kind: InputKind::Pressed("right".into()),
    })
    .unwrap();
    sim.step(35);
    sim.input(InputEvent {
        at: sim.tick(),
        player: Player(0),
        kind: InputKind::Released("right".into()),
    })
    .unwrap();

    let (x_before, y_before) = {
        let w = sim.world();
        let e = w.query::<&Climber>().iter().next().unwrap().0;
        let t = w.require::<WorldPose>(e).0.translation;
        (t.x, t.y)
    };
    eprintln!("Before jump under one-way platform: x={x_before:.2}, y={y_before:.2}");

    // Jump up through y=3 one-way platform (cell y=3 covers [3.0, 4.0])
    sim.input(InputEvent {
        at: sim.tick(),
        player: Player(0),
        kind: InputKind::Pressed("gust".into()),
    })
    .unwrap();
    sim.step(40);
    sim.input(InputEvent {
        at: sim.tick(),
        player: Player(0),
        kind: InputKind::Released("gust".into()),
    })
    .unwrap();
    sim.step(30);

    let (x_after, y_after, grounded) = {
        let w = sim.world();
        let (e, c) = w
            .query::<&Climber>()
            .iter()
            .next()
            .map(|(e, c)| (e, *c))
            .unwrap();
        let t = w.require::<WorldPose>(e).0.translation;
        (t.x, t.y, c.grounded)
    };
    eprintln!("After jump: x={x_after:.2}, y={y_after:.2}, grounded={grounded}");
    assert!(
        grounded && y_after > y_before + 2.0,
        "expected climber to jump through y=3 one-way ledge and land on top (y_before={y_before:.2}, y_after={y_after:.2}, grounded={grounded})"
    );
}
