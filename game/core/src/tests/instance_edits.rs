//! A retained instance changes its values without editing its unchanged ownership index.
use crate::*;
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Value(u64);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Changed(u64);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kept;
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Force(u8);
components! { saved: [Value], resources: [Force], looks: [Changed, Kept], }
struct Instances;
impl Game for Instances {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, n: &u32) {
        w.insert_resource(Force(0));
        for _ in 0..*n {
            w.spawn(Value(0));
        }
    }
    fn tick(w: &mut World, _: &Input, _: &u32) {
        w.query::<&mut Value>().for_each(|mut v| v.0 += 1);
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.looks.repeat_instance_edits = w.resource::<Force>().0 == 1;
        p.looks.rejudge_retained = w.resource::<Force>().0 == 2;
        p.each::<Value>(w, |_, value, out| {
            out.instance("piece").look(Changed(value.0)).look(Kept);
        });
    }
}
fn work(n: u32, seed: u8) -> PresentWork {
    let mut sim = Sim::new::<Instances>(n, 1, Identity::default()).unwrap();
    sim.present(&Settings::default());
    sim.edit(|w| w.insert_resource(Force(seed)));
    sim.step(1);
    sim.reset_counters();
    let report = sim.present(&Settings::default());
    let work = sim.present_work();
    assert_eq!((report.changed, report.kept), (n.into(), n.into()));
    for (owner, value) in sim.looks().instances::<Changed>() {
        assert_eq!(*value, Changed(1));
        assert_eq!(
            sim.looks().row::<Changed>(owner).unwrap().1,
            Some(&Changed(0))
        );
    }
    println!(
        "N={n} seed={seed}: replayed={} lookups={} judgments={}",
        work.replayed, work.lookups, work.judgments
    );
    work
}
#[test]
fn retained_instance_indexes_have_no_edits_at_eightfold_sizes() {
    for n in [32, 256] {
        assert_eq!(work(n, 0).replayed, 0);
    }
}
#[test]
fn seeded_repeated_ownership_edits_are_refused() {
    for n in [32, 256] {
        assert!(work(n, 1).replayed > 0);
    }
}
#[test]
fn retained_keys_need_only_one_judgment_per_row() {
    for n in [32, 256] {
        assert!(work(n, 0).judgments <= 2 * u64::from(n));
    }
}
#[test]
fn seeded_repeated_retained_judgments_are_refused() {
    for n in [32, 256] {
        assert!(work(n, 2).judgments > 2 * u64::from(n));
    }
}
