use exact_game_core::*;
use exact_game_xr::*;
struct Demo;
impl Game for Demo {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(exact_game_xr::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(XrInput::default());
    }
    fn tick(w: &mut World, i: &Input, _: &()) {
        let frame = XrFrame::read(w, i);
        if w.tick().0 == 0 {
            assert!(frame.xr_pressed(XrHand::Left, XrButton::Trigger));
            assert!(frame.xr_released(XrHand::Left, XrButton::Trigger));
        } else {
            assert!(!frame.xr_pressed(XrHand::Left, XrButton::Trigger));
        }
        assert_eq!(frame.xr().head.position.y, 1.5);
    }
}
#[test]
fn edges_accumulate_but_only_the_last_pose_persists() {
    let mut sim = Sim::new::<Demo>((), 0, Identity::default()).unwrap();
    let mut input = XrInput::default();
    input.head.position.y = 1.5;
    input.hands[0].buttons = 1;
    input.queue(&mut sim).unwrap();
    input.hands[0].buttons = 0;
    input.queue(&mut sim).unwrap();
    sim.step(1);
    let mut restored = Sim::load::<Demo>(&sim.save()).unwrap();
    restored.step(1);
    sim.step(1);
    assert_eq!(sim.hash(), restored.hash());
}
#[test]
fn seeded_invalid_sample_never_enters_the_queue() {
    let mut sim = Sim::new::<Demo>((), 0, Identity::default()).unwrap();
    let mut bad = XrInput::default();
    bad.hands[0].trigger = f32::NAN;
    assert!(bad.queue(&mut sim).is_err());
    assert_eq!(sim.input_cursor(), 0);
}
