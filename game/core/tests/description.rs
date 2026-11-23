use exact_game_core::*;
use exact_game_drift::Drift;
struct Unconstructible;
impl Game for Unconstructible {
    type Args = u32;
    fn registration() -> Registration {
        Drift::registration().capability(None, |_| panic!("no capability construction"))
    }
    fn setup(_: &mut World, _: &u32) {
        panic!("no setup");
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {
        panic!("no tick");
    }
}
#[test]
fn description_reads_registration_without_constructing_a_world() {
    let d = Sim::describe::<Unconstructible>();
    assert_eq!(d.chance, CHANCE_ID);
    assert_eq!(d.tick_rate, 60);
    assert_eq!(d.input_shapes, InputEvent::shape());
    assert_eq!(d.arguments, u32::shape());
    assert!(!d.columns.is_empty());
    assert!(d.columns.windows(2).all(|v| v[0].0 < v[1].0));
}
