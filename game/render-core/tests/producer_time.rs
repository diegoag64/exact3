//! Presented ticks, displayed time, and a producer's own frame deadline.
use crate::common;
use common::*;
use exact_game_core::*;
use exact_game_render_core::*;
use std::{cell::RefCell, rc::Rc};

type Reads = Rc<RefCell<Vec<(Option<Tick>, Tick)>>>;
struct Probe {
    reads: Reads,
    displayed: Rc<RefCell<Vec<Tick>>>,
    seed: u8,
}
impl Producer for Probe {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("producer time seam");
        r.look::<Ring>();
        r.poses();
        r.deadline();
        r.pipeline(Pipeline::new(Role::DepthOnly, "unused", &[]));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        let previous = if self.seed == 2 {
            Some(c.tick())
        } else {
            c.previous_tick()
        };
        self.reads.borrow_mut().push((previous, c.tick()));
        for (o, l) in c.of::<Ring>() {
            if l.is_some() {
                out.set(o, 0, Draw::new(0));
            } else {
                out.remove(o, 0);
            }
        }
    }
    fn until(&self, view: ViewId) -> Option<Tick> {
        (view == ViewId(0)).then_some(Tick(if self.seed == 1 { 4 } else { 5 }))
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, out: &mut Reported<'_>) {
        self.displayed
            .borrow_mut()
            .push(Tick(out.tick().0 + u64::from(self.seed == 3)));
    }
}
fn law(seed: u8) -> Check {
    let reads = Reads::default();
    let displayed = Rc::new(RefCell::new(Vec::new()));
    let mut r = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
    r.add(Probe {
        reads: reads.clone(),
        displayed: displayed.clone(),
        seed,
    });
    let (mut s, mut v, mut other) = (stage(1), view(32, 32), view_of(1, 32, 32));
    direct(&mut s, 0, |a| {
        a.lit = 1;
        a.step.x = 1.0;
        a.until = 20;
    });
    s.present(&Settings::default());
    advance(&mut r, &mut s, &mut [&mut v, &mut other], 0);
    advance(&mut r, &mut s, &mut [&mut v, &mut other], 4);
    ensure!(
        reads.borrow().as_slice()
            == [
                (None, Tick(0)),
                (Some(Tick(0)), Tick(3)),
                (Some(Tick(3)), Tick(4))
            ],
        "the prior read tick"
    );
    r.report(&s, &v, 0.5);
    ensure!(
        displayed.borrow().as_slice() == [Tick(3)],
        "the displayed tick"
    );
    for tick in 4..=6 {
        r.frame(&s, &v, 1.0, target(0, 1));
        r.frame(&s, &other, 1.0, target(1, 1));
        ensure!(
            r.wants_frame(&s, &v) == (tick <= 5),
            "the producer deadline includes tick five only"
        );
        ensure!(!r.wants_frame(&s, &other), "another view has no deadline");
        if tick < 6 {
            advance(&mut r, &mut s, &mut [&mut v, &mut other], 1);
        }
    }
    Ok(())
}
#[test]
fn ticks_and_deadlines_reach_the_producer_and_report() {
    law(0).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_early_producer_deadline_is_refused() {
    refused(law(1), "deadline includes");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_presented_tick_used_for_the_previous_read_is_refused() {
    refused(law(2), "prior read tick");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_presented_tick_used_for_display_is_refused() {
    refused(law(3), "displayed tick");
}

struct Idle(Rc<std::cell::Cell<u64>>, u8);
impl Producer for Idle {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("idle deadline probe");
        if self.1 == 1 {
            r.deadline();
        }
        r.shader("@vertex fn empty() -> @builtin(position) vec4f { return vec4f(0,0,0,1); }");
        let pipeline = Pipeline::new(Role::DepthOnly, "empty", &[]);
        r.pipeline(if self.1 == 2 {
            pipeline.procedural()
        } else {
            pipeline
        });
    }
    fn sync(&mut self, _: &Changes<'_>, _: &mut Records<'_>) {}
    fn until(&self, _: ViewId) -> Option<Tick> {
        self.0.set(self.0.get() + 1);
        None
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
#[cfg(debug_assertions)]
fn deadline_work(seed: bool) -> Check {
    for n in [1, 64] {
        let calls = Rc::new(std::cell::Cell::new(0));
        let mut r = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
        for _ in 0..n {
            r.add(Idle(calls.clone(), u8::from(seed)));
        }
        let (mut s, mut v) = (stage(1), view(32, 32));
        advance(&mut r, &mut s, &mut [&mut v], 0);
        r.frame(&s, &v, 1.0, target(0, 1));
        assert!(!r.wants_frame(&s, &v));
        eprintln!("producers={n}: deadline calls={}", calls.get());
        ensure!(calls.get() == 0, "unused deadlines were queried");
    }
    Ok(())
}
#[cfg(debug_assertions)]
#[test]
fn unused_deadlines_do_no_work_at_one_and_sixty_four_producers() {
    deadline_work(false).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_querying_unused_deadlines_is_refused() {
    refused(deadline_work(true), "unused deadlines were queried");
}
fn ordinary_layout(seed: bool) -> Check {
    let mut r = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
    r.add(Idle(Rc::default(), if seed { 2 } else { 0 }));
    let (mut s, mut v) = (stage(1), view(32, 32));
    advance(&mut r, &mut s, &mut [&mut v], 0);
    let frame = r.frame(&s, &v, 1.0, target(0, 1));
    let layouts: Vec<_> = frame
        .commands
        .iter()
        .filter_map(|c| match c {
            exact_gpu_device::Command::CreateRenderPipeline(_, desc) => Some(&desc.vertices),
            _ => None,
        })
        .collect();
    assert_eq!(layouts.len(), 1);
    ensure!(
        layouts[0].len() == 1,
        "ordinary pipeline descriptor changed"
    );
    assert_eq!(layouts[0][0].stride, 0);
    assert!(layouts[0][0].attributes.is_empty());
    Ok(())
}
#[test]
fn ordinary_empty_layout_keeps_one_vertex_buffer_descriptor() {
    ordinary_layout(false).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_procedural_marker_on_an_ordinary_pipeline_is_refused() {
    refused(
        ordinary_layout(true),
        "ordinary pipeline descriptor changed",
    );
}
