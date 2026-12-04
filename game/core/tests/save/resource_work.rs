use super::*;
use crate::registry::{List, ResourceEntry};
use std::cell::Cell;

#[derive(Default)]
pub(crate) struct LoadWork {
    pub order: Cell<u64>,
    pub removed: Cell<u64>,
    pub scan_order: bool,
    pub scan_removed: bool,
}
fn listed(resources: Vec<ResourceEntry>) -> &'static List {
    Box::leak(Box::new(List {
        id: exact_game_store::ListId(91),
        name: "load-work",
        path: "load_work",
        columns: &[],
        looks: &[],
        resources: Box::leak(resources.into_boxed_slice()),
        cues: &[],
        deadlines: None,
    }))
}
struct Resources<const N: usize, const SCAN: bool>;
impl<const N: usize, const SCAN: bool> Game for Resources<N, SCAN> {
    type Args = ();
    fn registration() -> Registration {
        let resources = (0..N)
            .map(|id| ResourceEntry {
                id: id as u64 + 1,
                name: "resource",
                short: "resource",
                about: crate::data::About::plain,
                shape: || Shape::U8,
                decode: |_| unreachable!("the fixture holds absent resource values"),
            })
            .collect();
        let mut r = Registration::new().list(listed(resources));
        r.load_work = Rc::new(LoadWork {
            scan_order: SCAN,
            ..Default::default()
        });
        r
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &crate::Input, _: &()) {}
}
fn resource_accepts<const N: usize, const SCAN: bool>() -> bool {
    let save = Sim::new::<Resources<N, SCAN>>((), 0, Identity::default())
        .unwrap()
        .save();
    let mut accepts = true;
    for (route, sim) in [
        ("ordinary", Sim::load::<Resources<N, SCAN>>(&save).unwrap()),
        (
            "reported",
            Sim::load_reported::<Resources<N, SCAN>>(&save).unwrap().0,
        ),
    ] {
        let comparisons = sim.world.schema.registration.load_work.order.get();
        assert_eq!(sim.save(), save);
        assert!(
            comparisons > 0,
            "the loader did not count its header comparisons"
        );
        eprintln!("resource header {N} {route} scan={SCAN}: {comparisons} comparisons");
        // A reported load parses two headers; each checks one preceding id per row.
        accepts &= comparisons <= 2 * N as u64;
    }
    accepts
}
#[test]
fn resource_order_is_checked_in_one_pass_through_both_loaders() {
    assert!(resource_accepts::<128, false>());
    assert!(resource_accepts::<1024, false>());
}
#[test]
fn seeded_all_predecessors_exceed_the_loaders_bound() {
    assert!(!resource_accepts::<128, true>());
    assert!(!resource_accepts::<1024, true>());
}

const OLD: Identity = Identity {
    logic: 1,
    content: 0,
};
const NOW: Identity = Identity {
    logic: 2,
    content: 0,
};
const WIDE: u64 = 17;
#[derive(Clone)]
struct Wide(Vec<u8>);
impl crate::resources::AnyResource for Wide {
    fn clone_rc(&self) -> Rc<dyn crate::resources::AnyResource> {
        Rc::new(self.clone())
    }
    fn encode(&self, w: &mut Writer) {
        w.raw(&self.0);
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
fn shape<const N: usize>() -> Shape {
    Shape::Record(crate::data::Record {
        id: WIDE,
        name: "load-work.Wide",
        fields: (0..N)
            .map(|tag| crate::data::Field {
                tag: tag as u32,
                name: "",
                shape: Shape::U8,
                default: None,
            })
            .collect(),
        retired: crate::data::Retired::default(),
    })
}
struct Earlier<const N: usize>;
impl<const N: usize> Game for Earlier<N> {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(listed(vec![ResourceEntry {
            id: WIDE,
            name: "load-work.Wide",
            short: "Wide",
            about: crate::data::About::plain,
            shape: shape::<N>,
            decode: |r| Ok(Rc::new(Wide(r.take(N)?.to_vec()))),
        }]))
    }
    fn setup(w: &mut World, _: &()) {
        w.resources
            .set(0, Rc::new(Wide(vec![0; N])), crate::Revision(0));
    }
    fn tick(_: &mut World, _: &crate::Input, _: &()) {}
}
struct Dropped<const SCAN: bool>;
impl<const SCAN: bool> Game for Dropped<SCAN> {
    type Args = ();
    fn registration() -> Registration {
        let mut r = Registration::new().continues(NOW, OLD, vec![crate::data::dropped(WIDE)]);
        r.load_work = Rc::new(LoadWork {
            scan_removed: SCAN,
            ..Default::default()
        });
        r
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &crate::Input, _: &()) {}
}
fn dropped_accepts<const N: usize, const SCAN: bool>() -> bool {
    let save = Sim::new::<Earlier<N>>((), 0, OLD).unwrap().save();
    let ordinary = Sim::load::<Dropped<SCAN>>(&save).unwrap();
    let (reported, report) = Sim::load_reported::<Dropped<SCAN>>(&save).unwrap();
    assert_eq!(ordinary.save(), reported.save());
    assert_eq!(report.fields.len(), N);
    assert!(report
        .fields
        .iter()
        .all(|f| f.removed == 1 && f.changed == 0));
    let mut accepts = true;
    for (route, sim) in [("ordinary", ordinary), ("reported", reported)] {
        let work = sim.world.schema.registration.load_work.removed.get();
        if route == "reported" {
            assert!(
                work >= N as u64,
                "the loader did not count its removed fields"
            );
        }
        eprintln!("dropped fields {N} {route} scan={SCAN}: {work} comparisons/entries");
        // One indexed accumulation per removed field, including the existing report index.
        accepts &= work <= 8 * N as u64 * (N.ilog2() as u64 + 1);
    }
    accepts
}
#[test]
fn dropped_fields_are_counted_through_both_loaders() {
    assert!(dropped_accepts::<256, false>());
    assert!(dropped_accepts::<2048, false>());
}
#[test]
fn seeded_counterpart_scans_exceed_the_reported_load_bound() {
    assert!(!dropped_accepts::<256, true>());
    assert!(!dropped_accepts::<2048, true>());
}
