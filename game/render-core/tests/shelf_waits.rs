//! Shelf identity and scope removal exercise the real arrival dispatcher.
use exact_game_core::{math::Pose, *};
use exact_game_render_core::*;
use std::{cell::Cell, rc::Rc};
#[derive(Clone, PartialEq)]
struct Mark;
components! { looks: [Mark], }
struct Stage;
impl Game for Stage {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, v: &mut ViewTick) {
        v.instance("wait").look(Mark);
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(8.0)));
    }
}
struct Waiter {
    ready: [Rc<Cell<bool>>; 2],
    keys: [Rc<()>; 2],
    visits: Rc<Cell<u32>>,
}
impl Producer for Waiter {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("waiter");
        r.pending_pictures();
        r.look::<Mark>();
        r.pipeline(Pipeline::new(Role::DepthOnly, "unused", &[]));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        if c.arrival() {
            self.visits.set(self.visits.get() + 1);
            return;
        }
        for (key, ready) in self.keys.iter().zip(&self.ready) {
            let ready = ready.clone();
            out.wait_for_ready(key, move || ready.get());
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
type Rig = (Renderer, Sim, View, [Rc<Cell<bool>>; 2], Rc<Cell<u32>>);
fn rig() -> Rig {
    let ready = [Rc::default(), Rc::default()];
    let visits: Rc<Cell<u32>> = Rc::default();
    let mut renderer = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
    renderer.add(Waiter {
        ready: ready.clone(),
        keys: [Rc::default(), Rc::default()],
        visits: visits.clone(),
    });
    let mut sim = Sim::new::<Stage>((), 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    );
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    (renderer, sim, view, ready, visits)
}
#[test]
fn two_shelves_in_one_producer_and_scope_do_not_coalesce() {
    let (mut renderer, sim, view, ready, visits) = rig();
    ready[1].set(true);
    renderer.sync(&sim, &[&view]);
    assert_eq!(visits.get(), 1, "the second shelf resolves independently");
    ready[0].set(true);
    renderer.sync(&sim, &[&view]);
    assert_eq!(visits.get(), 2);
}
#[test]
fn removal_sync_cannot_recreate_a_retired_views_wait() {
    let (mut renderer, sim, _, ready, visits) = rig();
    renderer.forget(ViewId(0));
    for shelf in ready {
        shelf.set(true);
    }
    renderer.sync(&sim, &[]);
    assert_eq!(visits.get(), 0, "retirement cancels after the removal sync");
}
