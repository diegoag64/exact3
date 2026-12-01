//! Real-consumer cost laws for sparse pose sets and free-run predecessors.
#![cfg(debug_assertions)]

use crate::common;

use common::*;
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::Capabilities;
use std::cell::RefCell;
use std::rc::Rc;

fn sparse_pose_set_law(n: u32, fault: Option<RenderFault>) -> Check {
    let (mut sim, mut view) = (stage(n), view(256, 256));
    let mut r = renderer(fault);
    advance(&mut r, &mut sim, &mut [&mut view], 2);
    let last = actor(&sim, n - 1);
    sim.edit(|w| w.require_mut::<Transform>(last).0.translation.x += 1.0);
    let before = r.counters();
    advance(&mut r, &mut sim, &mut [&mut view], 0);
    // A second tick settles the moved slot through `Poses::finish`.
    advance(&mut r, &mut sim, &mut [&mut view], 1);
    let visits = r.counters().pose_set_visits - before.pose_set_visits;
    let bound = 16;
    ensure!(
        visits <= bound,
        "N = {n}: sparse high-index pose set visited {visits} entries; bound is {bound}"
    );
    Ok(())
}

#[test]
fn sparse_high_index_pose_move_ignores_the_world_size() {
    for n in [1_000u32, 64_000] {
        sparse_pose_set_law(n, None).unwrap();
    }
}

#[test]
fn seeded_dense_pose_sets_are_refused() {
    for n in [1_000u32, 64_000] {
        refused(
            sparse_pose_set_law(n, Some(RenderFault::DensePoseSets)),
            "pose set visited",
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Step(u32);
#[derive(Clone, Copy, Debug, PartialEq)]
struct PoolStep(u32);
components! { saved: [Step], looks: [PoolStep], }

struct PoolGame;
impl Game for PoolGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(Step(0));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Step>(w, |_, step, out| {
            out.look(PoolStep(step.0));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(
            exact_game_core::math::Pose::IDENTITY,
            Lens::orthographic(16.0),
        ));
    }
}

struct RunAllocator {
    count: u32,
    runs: Rc<RefCell<Vec<PoseRange>>>,
}

impl Producer for RunAllocator {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("run-allocator");
        r.look::<PoolStep>();
        r.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (_, step) in changes.of::<PoolStep>() {
            match step {
                Some(PoolStep(0)) => {
                    // Allocate 2*count single-slot runs, then free every even one so
                    // `count` disjoint free runs sit below the final odd run.
                    let mut runs = Vec::with_capacity((self.count * 2) as usize);
                    for _ in 0..self.count * 2 {
                        runs.push(out.poses(1));
                    }
                    for i in (0..runs.len()).step_by(2) {
                        out.free_poses(runs[i]);
                    }
                    *self.runs.borrow_mut() = runs;
                }
                Some(PoolStep(1)) => {
                    let target = self.runs.borrow()[(self.count * 2 - 3) as usize];
                    out.free_poses(target);
                }
                _ => {}
            }
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

fn free_run_predecessor_law(n: u32, fault: Option<RenderFault>) -> Check {
    let mut sim = Sim::new::<PoolGame>((), 1, Identity::default()).unwrap();
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(RunAllocator {
        count: n,
        runs: Rc::new(RefCell::new(Vec::new())),
    });
    let mut v = view(64, 64);
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    inject(&mut r, fault);
    sim.edit(|w| w.query::<&mut Step>().for_each(|mut s| s.0 = 1));
    let before = r.counters().free_run_steps;
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    let steps = r.counters().free_run_steps - before;
    let bound = 2 * (u32::BITS - n.leading_zeros()) as u64 + 4;
    ensure!(
        steps <= bound,
        "N = {n}: free-run predecessor took {steps} steps; bound is {bound}"
    );
    Ok(())
}

#[test]
fn free_run_predecessor_descends_once_at_both_sizes() {
    for n in [1_000u32, 64_000] {
        free_run_predecessor_law(n, None).unwrap();
    }
}

#[test]
fn seeded_scanning_free_runs_is_refused() {
    for n in [1_000u32, 64_000] {
        refused(
            free_run_predecessor_law(n, Some(RenderFault::ScanFreeRuns)),
            "free-run predecessor took",
        );
    }
}
