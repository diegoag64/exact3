use exact_game_core::{data, InputEvent, InputKind, Player, Tick};
use exact_game_web::Session;
use exact_game_web_fixture::{Args, Drift};
use exact_gpu_device::{decode, validate, Capabilities, ResourceTable, SurfaceId};

fn start(rest: bool) -> Session {
    let mut session = Session::new(1, 1);
    let mut bytes = data::encode(&Args {
        rest,
        ..Args::default()
    });
    bytes.extend(exact_game_drift::SEED.to_le_bytes());
    session.bytes = bytes;
    assert_eq!(session.make::<Drift>(), 0, "{}", session.message);
    assert_eq!(session.attach(0, 544., 544., 1.), 0);
    session
}

fn pinned(seed: bool) -> Result<(), String> {
    let mut session = start(false);
    assert_eq!(session.advance(if seed { 59 } else { 60 }), 0);
    assert_eq!(session.hash(), 0);
    let found = String::from_utf8(session.output.clone()).unwrap();
    if found != include_str!("pin.txt").trim() {
        return Err(format!("native pin: {found}"));
    }
    Ok(())
}

#[test]
fn native_script_matches_the_pin() {
    pinned(false).unwrap();
}

#[test]
fn seeded_wrong_tick_is_refused_by_the_pin() {
    assert!(pinned(true).unwrap_err().contains("native pin"));
}

#[test]
fn frames_validate_and_a_stale_generation_is_refused() {
    let mut s = start(false);
    assert_eq!(s.advance(60), 0);
    assert_eq!(s.frame(0, 1.), 0);
    let frame = decode(&s.output).unwrap();
    let mut table = ResourceTable::new(1, Capabilities::default());
    table.attach(SurfaceId(0));
    validate(&frame, &table).unwrap();
    let mut stale = ResourceTable::new(2, Capabilities::default());
    stale.attach(SurfaceId(0));
    assert!(validate(&frame, &stale).is_err());
}

#[test]
fn invalid_input_is_refused_before_the_world_changes() {
    let mut s = start(true);
    s.hash();
    let before = s.output.clone();
    s.bytes = vec![255; 3];
    assert_ne!(s.input(), 0);
    s.hash();
    assert_eq!(s.output, before);
    s.bytes = data::encode(&InputEvent {
        at: Tick(s.next_tick()),
        player: Player(0),
        kind: InputKind::Pressed("right".into()),
    });
    assert_eq!(s.input(), 0);
    assert_eq!(s.advance(1), 0);
    s.hash();
    assert_ne!(s.output, before);
}

#[test]
fn a_panic_poison_refuses_later_exports() {
    let mut s = Session::new(1, 1);
    s.bytes = data::encode(&Args {
        panic_at: 3,
        ..Args::default()
    });
    s.bytes.extend(exact_game_drift::SEED.to_le_bytes());
    assert_eq!(s.make::<Drift>(), 0);
    assert_eq!(s.attach(0, 544., 544., 1.), 0);
    assert_eq!(s.advance(3), 2);
    assert!(s.message.contains("fixture panic at tick 3"));
    assert_eq!(s.advance(1), 2);
    assert_eq!(s.save(), 2);
    assert!(s.panicked());
    assert!(s.allocate(4).is_null());
}

#[test]
fn resizing_twice_and_reattaching_preserves_the_world_and_validates() {
    let mut s = start(true);
    s.hash();
    let world = s.output.clone();
    let mut table = ResourceTable::new(1, Capabilities::default());
    table.attach(SurfaceId(0));
    let submit = |s: &Session, table: &mut ResourceTable| {
        let changes = validate(&decode(&s.output).unwrap(), table).unwrap();
        table.commit(changes);
    };
    assert_eq!(s.frame(0, 1.), 0);
    submit(&s, &mut table);
    assert_eq!(s.resize(0, 400., 300., 1.), 0);
    assert_eq!(s.resize(0, 200., 150., 2.), 0);
    assert_eq!(s.frame(0, 1.), 0);
    submit(&s, &mut table);
    assert_eq!(s.detach(0), 0);
    submit(&s, &mut table);
    assert_eq!(s.attach(0, 544., 544., 1.), 0);
    assert_eq!(s.frame(0, 1.), 0);
    submit(&s, &mut table);
    s.hash();
    assert_eq!(s.output, world);
}
