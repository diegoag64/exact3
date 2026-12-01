//! Partial pose pages keep the slot path's frames and notifications.
#![cfg(debug_assertions)]
use crate::common;
use common::*;
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::encode;
use std::cell::RefCell;
use std::rc::Rc;

#[cfg(debug_assertions)]
#[derive(Default)]
struct MoveLog {
    events: Rc<RefCell<Vec<(Owner, Pose)>>>,
}

#[cfg(debug_assertions)]
impl Producer for MoveLog {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("move-log");
        r.look::<Ring>();
        r.poses();
        r.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, ring) in changes.of::<Ring>() {
            if ring.is_some() {
                out.set(owner, 0, Draw::new(0));
            } else {
                out.remove(owner, 0);
            }
        }
        for (owner, pose) in changes.changed_poses() {
            self.events.borrow_mut().push((owner.clone(), *pose));
        }
    }

    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

#[cfg(debug_assertions)]
#[test]
fn run_based_pose_sync_matches_slot_by_slot_frames_reports_and_generations() {
    let settings = Settings::default();
    let n = 1_100u32;
    let build = |fault: Option<RenderFault>| {
        let mut sim = stage(n);
        sim.edit(|w| {
            let mut q = w.query::<&mut Actor>();
            q.for_each_entity(|e, mut actor| {
                // Contiguous runs across store-page boundaries, with a gap at 512..516
                // and a break inside a run at tick 3 (entities 0, 511, 517, 1024).
                if !(512..516).contains(&e.index) {
                    actor.step = Vec3::new(0.05, 0.02, 0.0);
                    actor.until = 4;
                }
                if matches!(e.index, 0 | 511 | 517 | 1024) {
                    actor.jump = 3;
                    actor.to = Vec3::new(9.0, -4.0, 0.0);
                }
                if e.index % 97 == 0 {
                    actor.lit = 1;
                }
            });
        });
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut r = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
        r.add(exact_game_drift::sprites());
        r.add(MoveLog {
            events: log.clone(),
        });
        inject(&mut r, fault);
        let view = view(256, 256);
        let host = Host::new(&[[256, 256]]);
        (sim, r, view, host, log)
    };

    let (mut sim_a, mut ren_a, mut view_a, mut host_a, log_a) = build(None);
    let (mut sim_b, mut ren_b, mut view_b, mut host_b, log_b) =
        build(Some(RenderFault::PoseRunSlotBySlot));

    // Tick 0 (initial present), ticks 1..=4 (moving + tick 3 breaks + tick 4 removal),
    // tick 5 (all stop -> finish settles), tick 6 (rest -> 0 bytes), then restore (over).
    let mut checkpoint_a = None;
    let mut checkpoint_b = None;
    for step in 0..=7 {
        if step == 2 {
            checkpoint_a = Some(sim_a.checkpoint());
            checkpoint_b = Some(sim_b.checkpoint());
        }
        if step == 4 {
            // Remove a pose inside a run to exercise mixed present + removed marks.
            let target_a = actor(&sim_a, 600);
            let target_b = actor(&sim_b, 600);
            sim_a.edit(|w| {
                w.remove::<Transform>(target_a);
            });
            sim_b.edit(|w| {
                w.remove::<Transform>(target_b);
            });
        }
        if step == 7 {
            let mut open_a = checkpoint_a.as_ref().unwrap().open();
            let mut open_b = checkpoint_b.as_ref().unwrap().open();
            std::mem::swap(&mut sim_a, &mut open_a);
            std::mem::swap(&mut sim_b, &mut open_b);
        }
        let ticks = u64::from(step > 0 && step < 7);
        let before_a = ren_a.counters();
        let before_b = ren_b.counters();
        ren_a.advance(&mut sim_a, &mut [&mut view_a], ticks, &settings);
        ren_b.advance(&mut sim_b, &mut [&mut view_b], ticks, &settings);
        let after_a = ren_a.counters();
        let after_b = ren_b.counters();
        assert_eq!(
            after_a.bytes_uploaded - before_a.bytes_uploaded,
            after_b.bytes_uploaded - before_b.bytes_uploaded,
            "step {step}: bytes_uploaded diverged"
        );
        assert_eq!(
            after_a.poses_written - before_a.poses_written,
            after_b.poses_written - before_b.poses_written,
            "step {step}: poses_written diverged"
        );
        if step == 6 {
            assert_eq!(
                after_a.bytes_uploaded - before_a.bytes_uploaded,
                0,
                "rest tick after settling must mark zero bytes"
            );
        }
        assert_eq!(
            *log_a.borrow(),
            *log_b.borrow(),
            "step {step}: producer pose notifications diverged"
        );
        for phase in [0.5, 1.0] {
            let fa = ren_a.frame(&sim_a, &view_a, phase, target(0, 1));
            let fb = ren_b.frame(&sim_b, &view_b, phase, target(0, 1));
            host_a.submit(&fa).unwrap();
            host_b.submit(&fb).unwrap();
            assert_eq!(
                encode(&fa),
                encode(&fb),
                "step {step} phase {phase}: encoded frames diverged"
            );
            assert_eq!(
                ren_a.report(&sim_a, &view_a, phase),
                ren_b.report(&sim_b, &view_b, phase),
                "step {step} phase {phase}: look reports diverged"
            );
        }
    }
}

#[test]
fn threshold_pages_match_rows_with_unmarked_poses_holes_and_removal() {
    threshold(None);
}
fn threshold(fault: Option<RenderFault>) {
    for marked in [15u32, 16, 17] {
        let mut sim = stage(1_100);
        sim.edit(|w| {
            w.query::<&mut Actor>().for_each(|mut a| a.lit = 1);
            let mut holes = Vec::new();
            w.query::<&Actor>().for_each_entity(|e, _| {
                if (512..516).contains(&e.index) {
                    holes.push(e);
                }
            });
            for e in holes {
                w.remove::<Transform>(e);
            }
        });
        let make = |fault| {
            let log = Rc::new(RefCell::new(Vec::new()));
            let mut r = renderer(None);
            r.add(MoveLog {
                events: log.clone(),
            });
            inject(&mut r, fault);
            (r, log)
        };
        let (mut a, la) = make(fault);
        let (mut b, lb) = make(Some(RenderFault::PoseRunSlotBySlot));
        let mut v = view(256, 256);
        sim.present(&Settings::default());
        sim.view(&mut v, &Settings::default());
        a.sync(&sim, &[&v]);
        b.sync(&sim, &[&v]);
        assert!(
            encode(&a.frame(&sim, &v, 1.0, target(0, 1)))
                == encode(&b.frame(&sim, &v, 1.0, target(0, 1))),
            "frames differ at marked={marked}"
        );
        let checkpoint = sim.checkpoint();
        sim.step(1);
        let removed = actor(&sim, 526);
        sim.edit(|w| {
            w.query::<&mut Transform>().for_each_entity(|e, mut t| {
                if (520..520 + marked).contains(&e.index) {
                    t.0 = at(5.0, e.index as f32);
                }
            });
            w.remove::<Transform>(removed);
        });
        sim.present(&Settings::default());
        let (ba, bb) = (a.counters(), b.counters());
        a.sync(&sim, &[&v]);
        b.sync(&sim, &[&v]);
        let (aa, ab) = (a.counters(), b.counters());
        assert_eq!(aa.poses_written - ba.poses_written, u64::from(marked - 1));
        assert_eq!(
            aa.poses_written - ba.poses_written,
            ab.poses_written - bb.poses_written
        );
        assert_eq!(
            aa.bytes_uploaded - ba.bytes_uploaded,
            ab.bytes_uploaded - bb.bytes_uploaded
        );
        assert_eq!(*la.borrow(), *lb.borrow());
        for phase in [0.0, 0.5, 1.0] {
            assert!(
                encode(&a.frame(&sim, &v, phase, target(0, 1)))
                    == encode(&b.frame(&sim, &v, phase, target(0, 1))),
                "frames differ at marked={marked}"
            );
            assert_eq!(a.report(&sim, &v, phase), b.report(&sim, &v, phase));
        }
        assert_eq!(
            aa.pose_rows_visited - ba.pose_rows_visited,
            if marked < 16 { u64::from(marked) } else { 1 },
            "marked={marked}"
        );
        let mut opened = checkpoint.open();
        std::mem::swap(&mut sim, &mut opened);
        sim.present(&Settings::default());
        sim.view(&mut v, &Settings::default());
        a.sync(&sim, &[&v]);
        b.sync(&sim, &[&v]);
        assert_eq!(*la.borrow(), *lb.borrow());
        assert!(
            encode(&a.frame(&sim, &v, 0.5, target(0, 1)))
                == encode(&b.frame(&sim, &v, 0.5, target(0, 1))),
            "frames differ at marked={marked}"
        );
    }
}

#[test]
fn seeded_dense_page_copying_unmarked_poses_is_refused() {
    assert!(
        std::panic::catch_unwind(|| threshold(Some(RenderFault::PoseDenseAllPresent))).is_err()
    );
}
