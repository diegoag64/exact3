use exact_game_core::*;
use exact_game_scenario::{RunOutcome, Scenario, Start, Step};
#[derive(Clone, Copy, Data)]
struct Table(u32);
components! { resources: [Table] }
struct Supplied;
impl Game for Supplied {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .supplied::<Table>(|v, _| Ok(v))
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(w: &mut World, _: &Input, _: &()) {
        assert_eq!(w.resource::<Table>().0, 17);
    }
}
fn source_save() -> (Content, Vec<u8>) {
    let source = Content::default();
    let digest = source.add(data::encode(&Table(17)));
    let save =
        Sim::new_with::<Supplied>((), 0, Identity::default(), &source, &[(Table::ID, digest)])
            .unwrap()
            .save();
    (source, save)
}
#[test]
fn save_start_retains_the_source_across_another_save_load() {
    let (source, save) = source_save();
    let start = Start::save_with(save, &source);
    let decoded: Start = data::decode(&data::encode(&start)).unwrap();
    let report = Scenario::new("content start", decoded)
        .step(Step::advance(1))
        .step(Step::save_load())
        .run::<Supplied>();
    assert!(matches!(report.outcome(), RunOutcome::Opened), "{report:?}");
    assert!(report
        .lines
        .iter()
        .all(|l| matches!(l.status, exact_game_scenario::Status::Passed)));
}

#[test]
fn seeded_source_missing_is_refused() {
    let (_, save) = source_save();
    let report = Scenario::new("missing source", Start::save(save))
        .step(Step::advance(1))
        .run::<Supplied>();
    assert!(matches!(report.outcome(), RunOutcome::Refused { .. }));
}
