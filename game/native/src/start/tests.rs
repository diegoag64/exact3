use crate::{live_world, Bindings, Event, Held, Options, Start};
use exact_game_core::{InputKind, Player};
use exact_game_web_fixture::{Args, Drift, IDENTITY};

#[test]
fn live_start_drops_pending_travel_and_releases_physical_controls() {
    let path = std::env::temp_dir().join(format!("exact-live-travel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    let mut bindings = Bindings::new();
    bindings
        .bind_axis(Player(0), "look", "PointerMotion", Default::default())
        .unwrap();
    bindings
        .bind_action(Player(0), "cycle", "WheelDown")
        .unwrap();
    bindings.bind_action(Player(0), "right", "KeyD").unwrap();
    let options = Options {
        title: "travel",
        start: Start::<Drift>::new(IDENTITY, Args::default()).store(&path),
        bindings: Some(bindings),
        size: [64.0; 2],
    };
    let open = || live_world(&options, Box::new(()), options.size, 1.0, None).unwrap();
    let mut world = open();
    world.apply(Event::Key("KeyD".into(), true)).unwrap();
    world.session.advance(1).unwrap();
    world.apply(Event::PointerLock(true)).unwrap();
    world.apply(Event::Motion([0.0625, -2.0])).unwrap();
    world.apply(Event::Wheel([0.0, 0.75])).unwrap();
    world.persist().unwrap();
    drop(world);
    let mut loaded = open();
    std::fs::remove_dir_all(path).unwrap();
    let _log = loaded.sim().record_inputs();
    loaded.apply(Event::Motion([100.0, 0.0])).unwrap();
    loaded.apply(Event::PointerLock(true)).unwrap();
    loaded.apply(Event::Wheel([0.0, 0.25])).unwrap();
    loaded.session.advance(1).unwrap();
    let events = loaded.sim().inputs_queued(0).unwrap();
    assert!(
        !events
            .iter()
            .any(|(_, e)| matches!(&e.kind, InputKind::Axis(n,v) if n == "look" && *v != [0.;2])),
        "{events:?}"
    );
    assert!(!events
        .iter()
        .any(|(_, e)| matches!(&e.kind, InputKind::Pressed(n) if n == "cycle")));
    assert!(events
        .iter()
        .any(|(_, e)| matches!(&e.kind, InputKind::Released(n) if n == "right")));
    assert!(!loaded.held().iter().any(|h| matches!(h, Held::Key(_))));
}
