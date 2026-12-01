//! Restore provenance survives catch-up and several restores before presentation.
use crate::common;
use common::*;
use exact_game_core::*;
use exact_game_render_core::*;
use std::{cell::RefCell, rc::Rc};

struct Probe(Rc<RefCell<Vec<Option<Restart>>>>, u8);
impl Producer for Probe {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("restart seam");
        r.look::<Ring>();
        r.poses();
        r.pipeline(Pipeline::new(Role::DepthOnly, "unused", &[]));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        let restart = if (self.1 == 1 && c.starts_over())
            || (self.1 == 2 && c.restart() == Some(Restart::AnotherHistory))
        {
            Some(Restart::Restore(c.tick()))
        } else {
            c.restart()
        };
        self.0.borrow_mut().push(restart);
        for (o, l) in c.of::<Ring>() {
            if l.is_some() {
                out.set(o, 0, Draw::new(0));
            } else {
                out.remove(o, 0);
            }
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
fn law(seed: u8) -> Check {
    let mut s = stage(1);
    direct(&mut s, 0, |a| a.lit = 1);
    s.hold_confirmation();
    s.step(2);
    let low = s.checkpoint();
    s.step(3);
    let middle = s.checkpoint();
    s.step(2);
    let high = s.checkpoint();
    s.present(&Settings::default());
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut r = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
    r.add(Probe(seen.clone(), seed));
    r.sync(&s, &[]);
    seen.borrow_mut().clear();
    for c in [&middle, &low, &high] {
        s.restore(c).unwrap();
    }
    s.step(5);
    s.present(&Settings::default());
    r.sync(&s, &[]);
    ensure!(
        seen.borrow().as_slice() == [Some(Restart::Restore(Tick(2)))],
        "the least restore tick, not the frontier"
    );
    let serial = s.looks().serial();
    s.restore(&middle).unwrap();
    s.present(&Settings::default());
    ensure!(
        s.looks().restart(Some(serial)) == Some(Restart::Restore(Tick(5))),
        "a reader consumes only later restores"
    );
    let mut loaded = Sim::load::<Stage>(&s.save()).unwrap();
    loaded.present(&Settings::default());
    seen.borrow_mut().clear();
    r.sync(&loaded, &[]);
    ensure!(
        seen.borrow().last() == Some(&Some(Restart::AnotherHistory)),
        "a load is another history"
    );
    Ok(())
}
#[test]
fn three_restores_report_the_least_then_load_reports_another_history() {
    law(0).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_frontier_tick_is_refused() {
    refused(law(1), "least restore tick");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_load_reported_as_a_restore_is_refused() {
    refused(law(2), "load is another history");
}

struct Overlay;
impl Game for Overlay {
    type Args = u32;
    fn registration() -> Registration {
        Stage::registration()
    }
    fn setup(w: &mut World, n: &u32) {
        Stage::setup(w, n);
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, v: &mut ViewTick) {
        v.instance(&0u32).look(Ring);
    }
}
#[test]
fn a_view_receives_its_worlds_restore_tick() {
    view_restore(false);
}
#[test]
fn a_view_read_after_the_world_keeps_its_restore_tick() {
    view_restore(true);
}
fn view_restore(world_first: bool) {
    let mut s = Sim::new::<Overlay>(1, 1, Identity::default()).unwrap();
    s.hold_confirmation();
    s.step(2);
    let checkpoint = s.checkpoint();
    let (mut v, seen) = (view(32, 32), Rc::new(RefCell::new(Vec::new())));
    let mut r = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
    r.add(Probe(seen.clone(), 0));
    advance(&mut r, &mut s, &mut [&mut v], 3);
    seen.borrow_mut().clear();
    s.restore(&checkpoint).unwrap();
    s.step(3);
    s.present(&Settings::default());
    if world_first {
        r.sync(&s, &[]);
    }
    s.view(&mut v, &Settings::default());
    r.sync(&s, &[&v]);
    assert_eq!(seen.borrow().as_slice(), [Some(Restart::Restore(Tick(2)))]);
}
