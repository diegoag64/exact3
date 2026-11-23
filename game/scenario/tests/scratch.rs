#![cfg(debug_assertions)]
use exact_game_core::*;
use exact_game_scenario::{Scenario, Start, Status, Step};
#[derive(Default)]
struct Leaking(u32);
impl Scratch for Leaking {
    fn clear(&mut self) {}
}
#[derive(Clone, Copy, Data)]
struct Total(u32);
#[derive(Clone, Copy)]
struct DerivedCounter(u32);
components! { resources: [Total], derived: [DerivedCounter] }
impl Rebuild for DerivedCounter {
    const READS: &'static [u64] = &[Transform::ID];
    fn rebuild(w: &mut World, _: Cleared<'_>) {
        let all: Vec<_> = w.query::<&Transform>().iter().map(|r| r.0).collect();
        for e in all {
            w.insert(e, DerivedCounter(0));
        }
    }
}
struct Seed;
impl Game for Seed {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Total(0));
        w.spawn((Transform::default(), DerivedCounter(0)));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        w.with_scratch::<Leaking, _>(|w, s| {
            let (e, n) = w
                .query::<&DerivedCounter>()
                .iter()
                .map(|(e, d)| (e, d.0))
                .next()
                .unwrap();
            w.resource_mut::<Total>().0 = n;
            w.require_mut::<DerivedCounter>(e).0 = s.0;
            s.0 += 1;
        });
    }
}
#[test]
fn a_scenario_reports_the_leaking_scratch_and_its_first_tick() {
    let report = Scenario::new("scratch proof", Start::new(&(), 1, Identity::default()))
        .prove_scratch()
        .step(Step::advance(3))
        .run::<Seed>();
    assert!(report
        .lines
        .iter()
        .any(|line| line.status == Status::Failed));
    let text = format!("{report:?}");
    assert!(
        text.contains("Leaking") && text.contains("tick 2"),
        "{text}"
    );
}
