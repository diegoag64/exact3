//! Scopes are told apart when their calls share a source location: two calls of
//! one helper that declares a world scope, or every call in a build that keeps
//! no location detail (a page's delivery), are two scopes, each keeping its looks.

use exact_game_core::*;

#[derive(Clone, Copy, Default, Data)]
struct Counts {
    a: u32,
    b: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
struct Shown(u32);

components! {
    looks: [Shown],
    resources: [Counts],
}

/// One world scope, declared from this line whoever calls it.
fn world_scope(read: &Read, present: &mut Present, name: &'static str, pick: fn(&Counts) -> u32) {
    present.global(|out| {
        let value = pick(&out.resource::<Counts>(read));
        out.instance(name).look(Shown(value));
    });
}

struct Two;

impl Game for Two {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Counts::default());
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let mut counts = w.resource_mut::<Counts>();
        if w.tick().0.is_multiple_of(2) {
            counts.a += 1;
        } else {
            counts.b += 1;
        }
    }
    fn present(read: &Read, present: &mut Present, _: &Settings) {
        world_scope(read, present, "a", |c| c.a);
        world_scope(read, present, "b", |c| c.b);
    }
    fn view(_: &Read, _: &mut ViewTick) {}
}

#[test]
fn two_world_scopes_from_one_place_keep_their_own_looks() {
    let mut sim = Sim::new::<Two>((), 1, Identity::default()).unwrap();
    for ticks in 1..=4u32 {
        sim.step(1);
        sim.present(&Settings::default());
        let mut shown: Vec<u32> = sim.looks().instances::<Shown>().map(|(_, s)| s.0).collect();
        shown.sort();
        let (a, b) = (ticks.div_ceil(2), ticks / 2);
        let mut expected = vec![a, b];
        expected.sort();
        assert_eq!(shown, expected, "after {ticks} ticks, both scopes' looks");
    }
}
