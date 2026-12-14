use exact_game_xr::{trace::*, XrButton, XrInput};

#[test]
fn replay_preserves_samples_and_rejects_invalid_records() {
    let mut input = XrInput {
        head_tracked: true,
        recenters: 1,
        ..Default::default()
    };
    input.hands[1].buttons = XrButton::Trigger.bit();
    input.hands[1].aim.position.z = -0.2;
    let mut bytes = Vec::new();
    let mut out = Recording::new(&mut bytes, "demo", "build").unwrap();
    let first = Frame {
        time: 12,
        input,
        focused: true,
        epoch: 1,
        tick: 7,
        digest: Some(42),
        scene: "room".into(),
    };
    let second = Frame {
        time: 16,
        focused: false,
        epoch: 2,
        ..first.clone()
    };
    out.append(&first).unwrap();
    out.append(&second).unwrap();
    assert!(out.append(&first).is_err());
    let mut bad = Frame {
        time: 17,
        ..first.clone()
    };
    bad.input.hands[0].trigger = f32::NAN;
    assert!(out.append(&bad).is_err());
    assert!(Replay::new(&bytes[..], "other").is_err());
    let mut tape = Replay::new(&bytes[..], "demo").unwrap();
    assert_eq!(tape.build, "build");
    assert_eq!(tape.next_frame().unwrap(), Some(first));
    assert_eq!(tape.next_frame().unwrap(), Some(second));
    assert_eq!(tape.next_frame().unwrap(), None);
    bytes.pop();
    let mut tape = Replay::new(&bytes[..], "demo").unwrap();
    tape.next_frame().unwrap();
    assert!(tape.next_frame().is_err());
    bytes[0] = 0;
    assert!(Replay::new(&bytes[..], "demo").is_err());
}
