//! The fixture entry runs these checks with Plant Life's generated bake.
use exact_game_core::*;
#[cfg(debug_assertions)]
use exact_game_plant_life::tuning::Night;
use exact_game_plant_life::{Args, Drawn, IDENTITY, SEED};

#[test]
#[ignore = "the fixture build supplies the package bake"]
fn the_real_build_starts_from_its_finalized_bake() {
    assert!(Drawn::look_bake().unwrap().is_some());
    let mut sim = Sim::new::<Drawn>(Args::default(), SEED, IDENTITY).unwrap();
    sim.present(&Settings::default());
    assert!(sim.looks().serial() > 0);
}

#[test]
#[cfg(debug_assertions)]
#[ignore = "the fixture build supplies the package bake"]
fn seeded_undeclared_plant_key_is_typed_and_publishes_nothing() {
    struct BadKey;
    impl Game for BadKey {
        type Args = Args;
        fn registration() -> Registration {
            Drawn::registration()
        }
        fn look_bake() -> Result<Option<authoring::LookBake>, data::refusal::Fragment> {
            Drawn::look_bake()
        }
        fn setup(w: &mut World, args: &Args) {
            Drawn::setup(w, args);
        }
        fn tick(w: &mut World, input: &Input, args: &Args) {
            Drawn::tick(w, input, args);
        }
        fn present(read: &Read, out: &mut Present, settings: &Settings) {
            Drawn::present(read, out, settings);
            out.global(|out| {
                let _ = out.look_row::<Night>("undeclared");
            });
        }
    }
    let mut sim = Sim::new::<BadKey>(Args::default(), SEED, IDENTITY).unwrap();
    let before = sim.looks().serial();
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sim.present(&Settings::default())
    }))
    .unwrap_err();
    let refusal = refused
        .downcast_ref::<data::refusal::Fragment>()
        .expect("typed refusal");
    assert_eq!(refusal.data.code, "E0751");
    assert!(refusal.to_string().contains("Night") && refusal.to_string().contains("undeclared"));
    assert_eq!(sim.looks().serial(), before);
}
