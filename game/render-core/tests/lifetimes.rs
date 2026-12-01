//! Allocation refusals through a producer's real sync, with state checked after refusal.
use crate::common;
use common::*;
use exact_game_2d::Sprite;
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::Capabilities;
use std::{
    cell::RefCell,
    panic::{catch_unwind, AssertUnwindSafe},
    rc::Rc,
};

fn refuses(f: impl FnOnce(), fix: &str) -> Check {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(()) => Err(format!("accepted allocation misuse: expected {fix}")),
        Err(panic) => {
            let text = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("");
            ensure!(text.contains(fix), "refusal has no fix `{fix}`: {text}");
            Ok(())
        }
    }
}
struct Allocator {
    case: u32,
    result: Rc<RefCell<Check>>,
}
impl Producer for Allocator {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("allocation-check");
        r.look::<Sprite>();
        r.payload(4);
        r.pipeline(
            Pipeline::new(Role::Color, "vertex", &[VertexFormat::Float32x2]).fragment("fragment"),
        );
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, _) in changes.of::<Sprite>() {
            *self.result.borrow_mut() = allocation(self.case, out, owner);
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
fn allocation(case: u32, out: &mut Records<'_>, owner: &Owner) -> Check {
    let p = out.payload(&[1; 4]);
    let run = out.poses(2);
    out.set(owner, 0, Draw::new(0).payload(p).poses(run));
    let before = out.record(owner, 0);
    match case {
        0 => refuses(|| out.free_payload(p), "remove them")?,
        1 => refuses(|| out.free_poses(run), "remove them")?,
        _ => {
            out.remove(owner, 0);
            out.free_payload(p);
            out.free_poses(run);
            if case >= 4 {
                let q = out.payload(&[2; 4]);
                let next = out.poses(2);
                ensure!(
                    q.index() == p.index() && next.slot() == run.slot(),
                    "allocation did not reuse lowest run"
                );
                out.set(owner, 0, Draw::new(0).payload(q).poses(next));
            }
            let saved = out.record(owner, 0);
            match case {
                2 => refuses(|| out.free_payload(p), "free it once")?,
                3 => refuses(|| out.free_poses(run), "free it once")?,
                4 => refuses(|| out.update_payload(p, &[9; 4]), "Records::payload")?,
                5 => refuses(
                    || out.pose(run, 0, &exact_game_core::math::Pose::IDENTITY),
                    "Records::poses",
                )?,
                6 => refuses(
                    || out.set(owner, 0, Draw::new(0).payload(p)),
                    "Records::payload",
                )?,
                7 => refuses(
                    || out.set(owner, 0, Draw::new(0).poses(run)),
                    "Records::poses",
                )?,
                8 => refuses(|| out.free_payload(p), "free it once")?,
                9 => refuses(|| out.free_poses(run), "free it once")?,
                _ => unreachable!(),
            }
            ensure!(out.record(owner, 0) == saved, "refusal changed a record");
            // A refusal must leave the current allocation usable and singly owned.
            if let Some(saved) = saved {
                out.update_payload(saved.payload.unwrap(), &[3; 4]);
                out.pose(
                    saved.poses.unwrap(),
                    0,
                    &exact_game_core::math::Pose::IDENTITY,
                );
                out.remove(owner, 0);
                out.free_payload(saved.payload.unwrap());
                out.free_poses(saved.poses.unwrap());
            }
            return Ok(());
        }
    }
    ensure!(
        out.record(owner, 0) == before,
        "live free changed the record"
    );
    out.update_payload(p, &[3; 4]);
    out.pose(run, 0, &exact_game_core::math::Pose::IDENTITY);
    out.remove(owner, 0);
    out.free_payload(p);
    out.free_poses(run);
    let next = out.poses(2);
    let other = out.poses(2);
    ensure!(
        next.slot() + next.len() <= other.slot(),
        "pose runs overlap after refusal"
    );
    Ok(())
}
fn check(case: u32, fault: Option<RenderFault>) -> Check {
    let result = Rc::new(RefCell::new(Err("sync was not called".into())));
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(Allocator {
        case,
        result: result.clone(),
    });
    inject(&mut renderer, fault);
    let (mut sim, mut view) = (stage(1), view(256, 256));
    advance(&mut renderer, &mut sim, &mut [&mut view], 1);
    let result = result.borrow().clone();
    result
}
#[test]
fn live_stale_and_twice_freed_allocations_are_refused_before_mutation() {
    for case in 0..10 {
        check(case, None).unwrap_or_else(|e| panic!("case {case}: {e}"));
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_unchecked_allocations_are_refused() {
    for case in 0..10 {
        let refused = catch_unwind(AssertUnwindSafe(|| {
            check(case, Some(RenderFault::UncheckedAllocation))
        }));
        match refused {
            Ok(result) => common::refused(result, "accepted allocation misuse"),
            Err(panic) => panic!("case {case} failed outside the acceptance check: {panic:?}"),
        }
    }
}

#[derive(Default)]
struct Tokens {
    geometry: Option<GeometryId>,
    payload: Option<PayloadId>,
    poses: Option<PoseRange>,
}
struct Ownership {
    case: u32,
    thief: bool,
    tokens: Rc<RefCell<Tokens>>,
    result: Rc<RefCell<Check>>,
}
impl Producer for Ownership {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name(if self.thief { "borrower" } else { "owner" });
        if self.thief {
            r.look::<Ring>();
        } else {
            r.look::<Sprite>();
        }
        r.payload(4);
        let geometry = r.geometry(&[VertexFormat::Float32x2], quad(1.0), None);
        if !self.thief {
            self.tokens.borrow_mut().geometry = Some(geometry);
        }
        r.pipeline(
            Pipeline::new(Role::Color, "vertex", &[VertexFormat::Float32x2]).fragment("fragment"),
        );
    }
    fn sync(&mut self, _: &Changes<'_>, out: &mut Records<'_>) {
        let p = out.payload(&[0; 4]);
        let run = out.poses(2);
        if !self.thief {
            let mut t = self.tokens.borrow_mut();
            t.payload = Some(p);
            t.poses = Some(run);
            return;
        }
        let t = self.tokens.borrow();
        *self.result.borrow_mut() = (|| {
            match self.case {
                0 => refuses(
                    || out.update_payload(t.payload.unwrap(), &[1; 4]),
                    "this producer",
                )?,
                1 => refuses(
                    || out.pose(t.poses.unwrap(), 0, &exact_game_core::math::Pose::IDENTITY),
                    "this producer",
                )?,
                _ => refuses(
                    || out.vertices(t.geometry.unwrap(), 0, &[0; 8]),
                    "this producer",
                )?,
            }
            out.update_payload(p, &[1; 4]);
            out.pose(run, 0, &exact_game_core::math::Pose::IDENTITY);
            Ok(())
        })();
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
fn ownership(case: u32, fault: Option<RenderFault>) -> Check {
    let tokens = Rc::new(RefCell::new(Tokens::default()));
    let result = Rc::new(RefCell::new(Err("sync not called".into())));
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    for thief in [false, true] {
        r.add(Ownership {
            case,
            thief,
            tokens: tokens.clone(),
            result: result.clone(),
        });
    }
    inject(&mut r, fault);
    let (mut sim, mut v) = (stage(1), view(256, 256));
    direct(&mut sim, 0, |a| a.lit = 1);
    advance(&mut r, &mut sim, &mut [&mut v], 1);
    let result = result.borrow().clone();
    result
}
#[test]
fn allocations_belong_to_their_producer() {
    for case in 0..3 {
        ownership(case, None).unwrap();
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_foreign_allocation_use_is_refused() {
    for case in 0..3 {
        common::refused(
            ownership(case, Some(RenderFault::UncheckedAllocation)),
            "accepted allocation misuse",
        );
    }
}

struct ForeignRenderer {
    tokens: Rc<RefCell<Tokens>>,
    result: Rc<RefCell<Check>>,
    own: Option<(PipelineId, GeometryId)>,
    borrower: bool,
    freed: bool,
    case: u32,
}
impl Producer for ForeignRenderer {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("renderer-owner");
        r.look::<Sprite>();
        r.payload(4);
        let g = r.geometry(&[VertexFormat::Float32x2], quad(1.0), None);
        let p = r.pipeline(
            Pipeline::new(Role::Color, "vertex", &[VertexFormat::Float32x2]).fragment("fragment"),
        );
        self.own = Some((p, g));
        if !self.borrower {
            self.tokens.borrow_mut().geometry = Some(g);
        }
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        let p = out.payload(&[0; 4]);
        let run = out.poses(2);
        let owner = c.of::<Sprite>().next().unwrap().0;
        if !self.borrower {
            let mut t = self.tokens.borrow_mut();
            t.payload = Some(p);
            t.poses = Some(run);
            if self.freed {
                out.free_payload(p);
                out.free_poses(run);
            }
            return;
        }
        let t = self.tokens.borrow();
        *self.result.borrow_mut() = match self.case {
            0 => refuses(
                || out.update_payload(t.payload.unwrap(), &[1; 4]),
                "another renderer",
            ),
            1 => refuses(
                || out.set(owner, 0, Draw::new(0).payload(t.payload.unwrap())),
                "another renderer",
            ),
            2 => refuses(|| out.free_payload(t.payload.unwrap()), "another renderer"),
            3 => refuses(
                || out.pose(t.poses.unwrap(), 0, &exact_game_core::math::Pose::IDENTITY),
                "another renderer",
            ),
            4 => refuses(
                || out.set(owner, 0, Draw::new(0).poses(t.poses.unwrap())),
                "another renderer",
            ),
            5 => refuses(|| out.free_poses(t.poses.unwrap()), "another renderer"),
            6 => refuses(
                || out.vertices(t.geometry.unwrap(), 0, &[0; 8]),
                "another renderer",
            ),
            _ => Ok(()),
        };
        out.set(owner, 0, Draw::new(0).payload(p).poses(run));
    }
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        if self.borrower && self.case == 7 {
            *self.result.borrow_mut() = refuses(
                || {
                    pass.draw(Batch::new(
                        self.own.unwrap().0,
                        self.tokens.borrow().geometry.unwrap(),
                    ))
                },
                "another renderer",
            );
        }
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
fn renderers(case: u32, freed: bool, fault: Option<RenderFault>) -> Check {
    let t = Rc::new(RefCell::new(Tokens::default()));
    let result = Rc::new(RefCell::new(Err("not checked".into())));
    let (mut sim, mut v) = (stage(1), view(256, 256));
    let mut a = Renderer::new(Capabilities::default(), 1, 1);
    let mut b = Renderer::new(Capabilities::default(), 1, 2);
    for (r, borrower) in [(&mut a, false), (&mut b, true)] {
        r.add(ForeignRenderer {
            tokens: t.clone(),
            result: result.clone(),
            own: None,
            borrower,
            freed,
            case,
        });
        inject(r, fault);
        advance(r, &mut sim, &mut [&mut v], 0);
    }
    if freed {
        drop(a);
    }
    b.frame(&sim, &v, 1.0, target(0, 1));
    let result = result.borrow().clone();
    result
}
#[test]
fn tokens_belong_to_the_renderer_lifetime_on_every_use() {
    for freed in [false, true] {
        for case in 0..8 {
            renderers(case, freed, None)
                .unwrap_or_else(|e| panic!("case {case}, freed {freed}: {e}"));
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_renderer_identity_bypass_is_refused_on_every_use() {
    for freed in [false, true] {
        for case in 0..8 {
            common::refused(
                renderers(case, freed, Some(RenderFault::UncheckedAllocation)),
                "accepted allocation misuse",
            );
        }
    }
}
