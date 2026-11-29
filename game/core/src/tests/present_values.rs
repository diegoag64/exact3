//! Keeping the value before a one-field change copies none of its other fields.
use super::*;
#[derive(Debug, PartialEq)]
struct Counted {
    copies: Rc<Cell<u64>>,
    fields: Vec<u32>,
    changed: u32,
}
impl Clone for Counted {
    fn clone(&self) -> Self {
        self.copies
            .set(self.copies.get() + self.fields.len() as u64);
        Self {
            copies: self.copies.clone(),
            fields: self.fields.clone(),
            changed: self.changed,
        }
    }
}
components! { looks: [Counted], }
struct Values;
impl Game for Values {
    type Args = ();
    fn registration() -> Registration {
        Scene::registration().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        Scene::setup(w, &());
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
}
fn law(n: usize, seed: bool) -> bool {
    let mut sim = harness();
    sim.sim = Sim::new::<Values>((), 1, Identity::default()).unwrap();
    let copies = Rc::new(Cell::new(0));
    let draw = |p: &mut Present, changed| {
        p.global(|out| {
            out.instance("value").look(Counted {
                copies: copies.clone(),
                fields: vec![7; n],
                changed,
            });
        });
    };
    drive(&mut sim, |_, p, _| draw(p, 0));
    copies.set(0);
    sim.looks.clone_changed = seed;
    sim.scopes.settings = None;
    drive(&mut sim, |_, p, _| draw(p, 1));
    let copied = copies.get();
    let (owner, value) = sim.looks.instances::<Counted>().next().unwrap();
    let before = sim.looks.row::<Counted>(owner).unwrap().1.unwrap();
    assert_eq!((before.changed, value.changed), (0, 1));
    assert_eq!(before.fields, value.fields);
    println!("fields={n} copied={copied} bound=0 seed={seed}");
    copied == 0
}
#[test]
fn changing_one_field_copies_no_retained_fields() {
    for n in [32, 256] {
        assert!(law(n, false));
    }
}
#[test]
fn seeded_cloning_the_previous_value_is_refused() {
    for n in [32, 256] {
        assert!(!law(n, true));
    }
}
