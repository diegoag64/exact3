//! Run under the native delivery configuration; the browser build checks the same door.
use exact_game_core::*;

struct Empty;
impl Game for Empty {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
fn event(topic: String) -> InputEvent {
    InputEvent {
        at: Tick(0),
        player: Player(0),
        kind: InputKind::Message(Inbound {
            topic,
            payload: vec![],
        }),
    }
}

#[test]
fn reserved_prefix_is_exact_and_bounded() {
    for suffix in ["", "Fill", "not-declared"] {
        let topic = format!("{}{suffix}", development::PREFIX);
        assert!(development::topic_reserved(&topic));
        for i in 0..development::PREFIX.len() {
            let mut bytes = topic.clone().into_bytes();
            bytes[i] = b'?';
            assert!(!development::topic_reserved(
                std::str::from_utf8(&bytes).unwrap()
            ));
        }
    }
}

#[test]
#[ignore = "native delivery configuration runs hourly"]
fn delivery_refuses_live_and_pending_commands_without_changing_state() {
    assert!(
        std::hint::black_box(development::DELIVERY),
        "build with --release and no development cfg"
    );
    let mut s = Sim::new::<Empty>((), 0, Identity::default()).unwrap();
    let before = s.save();
    let error = s.input(event(development::PREFIX.into())).unwrap_err();
    assert!(matches!(error, Refused::Content(ref e) if e.data.code == "E0760"));
    assert_eq!(s.save(), before);
    let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        s.send(development::PREFIX, 1u32)
    }));
    assert!(matches!(answer, Ok(Err(Refused::Content(e))) if e.data.code == "E0760"));
    assert_eq!(s.save(), before);
    let ordinary = development::PREFIX.replace('/', "?");
    s.input(event(ordinary.clone())).unwrap();
    let mut saved = s.save();
    let at = saved
        .windows(ordinary.len())
        .position(|b| b == ordinary.as_bytes())
        .unwrap();
    saved[at..at + ordinary.len()].copy_from_slice(development::PREFIX.as_bytes());
    let before = s.save();
    assert!(
        matches!(Sim::load::<Empty>(&saved), Err(LoadError::Content(e)) if e.data.code == "E0760")
    );
    assert!(matches!(Sim::inspect(&saved), Err(LoadError::Content(e)) if e.data.code == "E0760"));
    assert_eq!(s.save(), before);
}

#[test]
fn argument_bytes_are_not_a_message_door() {
    struct Arguments;
    impl Game for Arguments {
        type Args = String;
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &String) {}
        fn tick(_: &mut World, input: &Input, _: &String) {
            assert!(input.messages().is_empty());
        }
    }
    let value = || development::PREFIX.to_string();
    let mut sim = Sim::new::<Arguments>(value(), 0, Identity::default()).unwrap();
    let _trace = sim.record_capsule_inputs().unwrap();
    sim.set_args(value());
    assert!(matches!(
        sim.inputs_queued(0).unwrap()[0].1.kind,
        InputKind::Arguments(_)
    ));
    sim.step(1);
}
