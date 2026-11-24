#![forbid(unsafe_code)]
use exact_game_core::*;
use exact_game_scenario::*;
use exact_game_tiles::{Cell, Layer, SOLID};

#[derive(Clone, Data)]
struct State {
    layer: Layer,
    kept: Layer,
    values: PagedVec<f32>,
    old: PagedVec<f32>,
    total: u64,
}
components! { resources: [State], }
struct Comparison;
impl Game for Comparison {
    type Args = bool;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &bool) {
        let mut layer = Layer::default();
        layer.set(
            [0, 0],
            Cell {
                tile: 1,
                flags: SOLID,
            },
        );
        let values: PagedVec<f32> = [f32::NAN, 3.0].into_iter().collect();
        w.insert_resource(State {
            kept: layer.clone(),
            layer,
            old: values.clone(),
            values,
            total: 0,
        });
    }
    fn tick(w: &mut World, input: &Input, _seed: &bool) {
        let mut state = w.resource_mut::<State>();
        #[cfg(debug_assertions)]
        if *_seed {
            state.layer.seed_identity_equality();
        }
        if input.player(Player(0)).held("write") {
            state.layer.set(
                [0, 0],
                Cell {
                    tile: 2,
                    flags: SOLID,
                },
            );
            *state.values.get_mut(1).unwrap() = 4.0;
        }
        state.total += if state.layer == state.kept { 1 } else { 100 };
        state.total += if state.values == state.old { 1 } else { 100 };
        let mut count = 0;
        state.layer.changes(&state.kept, |_| count += 1);
        state.values.changes(&state.old, |_| count += 1);
        state.total += count;
        state.kept = state.layer.clone();
        state.old = state.values.clone();
    }
}
fn scenario(seed: bool) -> Scenario {
    Scenario::new(
        "paged comparisons in a tick",
        Start::new(&seed, 0, Identity::default()).player(PlayerStart::new(Player(0), &["write"])),
    )
    .step(Step::advance(1))
    .step(Step::save_load())
    .step(Step::advance(1))
    .step(Step::rollback_with(
        4,
        vec![RollbackInput::new(
            1,
            Player(0),
            InputKind::Pressed("write".into()),
        )],
    ))
    .step(Step::save_load())
    .step(Step::advance(2))
    .step(Step::record_replay())
}
#[test]
fn a_tick_may_compare_through_save_rollback_and_replay() {
    scenario(false).run::<Comparison>().assert();
}
#[test]
#[cfg(debug_assertions)]
fn seeded_root_identity_diverges_at_tick_two() {
    let report = scenario(true).run::<Comparison>();
    assert_eq!(report.lines[2].status, Status::Failed, "{report}");
    assert!(report.lines[2].seen.contains("tick 2"), "{report}");
    eprintln!("{}", report.lines[2].seen);
}
