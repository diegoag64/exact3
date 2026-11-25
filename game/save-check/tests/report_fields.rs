use exact_game_core::{data::migrate, *};
const OLD: Identity = Identity {
    logic: 31,
    content: 1,
};
const NOW: Identity = Identity {
    logic: 32,
    content: 1,
};
#[derive(Clone, Copy, Default, Data)]
#[data(name = "report.Args")]
struct Old {
    x: u32,
}
#[derive(Clone, Copy, Default, Data)]
#[data(name = "report.Args")]
struct New {
    x: u32,
    y: u32,
}
struct Earlier;
impl Game for Earlier {
    type Args = Old;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &Old) {}
    fn tick(_: &mut World, _: &Input, _: &Old) {}
}
struct Current;
impl Game for Current {
    type Args = New;
    fn registration() -> Registration {
        Registration::new().continues(
            NOW,
            OLD,
            vec![migrate::<Old, New>(|old| Some(New { x: old.x, y: 7 }))],
        )
    }
    fn setup(_: &mut World, _: &New) {}
    fn tick(_: &mut World, _: &Input, _: &New) {}
}
fn load() -> data::LoadReport {
    let save = Sim::new::<Earlier>(Old { x: 3 }, 0, OLD).unwrap().save();
    let (sim, report) = Sim::load_reported::<Current>(&save).unwrap();
    let value: New = data::decode(&Sim::inspect(&sim.save()).unwrap().arguments).unwrap();
    assert_eq!((value.x, value.y), (3, 7));
    report
}
fn accepts(report: &data::LoadReport) -> bool {
    let data::Shape::Record(shape) = New::shape() else {
        unreachable!()
    };
    let tag = shape.fields.iter().find(|f| f.name == "y").unwrap().tag;
    let field = report.fields.iter().find(|f| f.tag == tag).unwrap();
    (field.changed, field.defaulted) == (1, 0)
        && (report.records[0].migrated, report.records[0].defaulted) == (1, 0)
}
#[test]
fn a_step_supplies_a_field_without_a_default() {
    assert!(accepts(&load()));
}
#[test]
#[cfg(debug_assertions)]
fn seeded_supplied_field_reported_as_default_is_refused() {
    let mut report = load();
    report.fields[0].changed = 0;
    report.fields[0].defaulted = 1;
    report.records[0].defaulted = 1;
    assert!(!accepts(&report));
}
#[test]
#[cfg(debug_assertions)]
fn seeded_arguments_reported_twice_are_refused() {
    let mut report = load();
    report.records[0].migrated = 2;
    report.fields[0].changed = 2;
    assert!(!accepts(&report));
}
