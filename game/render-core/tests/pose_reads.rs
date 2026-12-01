//! Producer reads include cached owners with no current record.
use crate::common;
use common::*;
use exact_game_core::math::Pose;
use exact_game_core::*;
use exact_game_render_core::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
struct Look(u32);
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Value(u32);
components! { saved: [Value], looks: [Look] }
struct Scene;
impl Game for Scene {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, n: &u32) {
        for _ in 0..*n {
            w.spawn((Value(0), Transform(at(1.0, 0.0))));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Value>(w, |_, v, out| {
            out.look(Look(v.0));
        });
    }
    fn view(_: &Read, _: &mut ViewTick) {}
}
struct Cache {
    owners: Vec<Owner>,
    reads: Rc<RefCell<Vec<(Owner, Pose)>>>,
    initially_drawn: bool,
    return_at: u64,
}
impl Producer for Cache {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("cached-poses");
        r.look::<Look>();
        r.poses();
        r.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, value) in changes.of::<Look>() {
            if value.is_some() && !self.owners.contains(owner) {
                self.owners.push(owner.clone());
            }
        }
        let draw = if changes.tick().0 == 0 {
            self.initially_drawn
        } else {
            changes.tick().0 >= self.return_at
        };
        for owner in &self.owners {
            if changes.tick().0 > 0 {
                self.reads
                    .borrow_mut()
                    .push((owner.clone(), changes.pose(owner)));
            }
            if draw {
                out.set(owner, 0, Draw::new(0));
            } else {
                out.remove(owner, 0);
            }
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
fn cached_owner(fault: Option<RenderFault>, initially_drawn: bool, return_at: u64) -> Check {
    let mut sim = Sim::new::<Scene>(2, 1, Identity::default()).unwrap();
    let reads = Rc::new(RefCell::new(Vec::new()));
    let mut r = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
    r.add(Cache {
        owners: Vec::new(),
        reads: reads.clone(),
        initially_drawn,
        return_at,
    });
    inject(&mut r, fault);
    let settings = Settings::default();
    r.advance(&mut sim, &mut [], 0, &settings);
    let mut owners = Vec::new();
    sim.world()
        .query::<&Value>()
        .for_each_entity(|e, _| owners.push(e));
    for tick in 1..=4 {
        sim.step(1);
        sim.edit(|w| {
            w.require_mut::<Value>(owners[0]).0 += 1;
            // Tick four reads the latest value while its generation awaits settling.
            if tick < 4 {
                w.require_mut::<Transform>(owners[1]).0 = at(tick as f32 + 1.0, 0.0);
            }
        });
        sim.present(&settings);
        reads.borrow_mut().clear();
        r.sync(&sim, &[]);
        let got = reads
            .borrow()
            .iter()
            .find(|(o, _)| *o == Owner::Entity(owners[1]))
            .unwrap()
            .1;
        let want = at(tick.min(3) as f32 + 1.0, 0.0);
        ensure!(
            got == want,
            "tick {tick}: cached owner read {got:?}, expected {want:?}"
        );
    }
    Ok(())
}
#[test]
fn cached_owner_reads_current_without_a_record() {
    cached_owner(None, false, 1).unwrap();
}
#[test]
fn removed_owner_reads_current_when_its_record_returns() {
    cached_owner(None, true, 3).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn uncached_owner_reads_count_pending_membership() {
    uncached_reads(None);
}
#[cfg(debug_assertions)]
fn uncached_reads(fault: Option<RenderFault>) {
    for n in [64, 512] {
        let mut sim = Sim::new::<Scene>(n, 1, Identity::default()).unwrap();
        sim.step(1);
        sim.present(&Settings::default());
        let reads = Rc::new(RefCell::new(Vec::new()));
        let mut r = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
        r.add(Cache {
            owners: Vec::new(),
            reads,
            initially_drawn: false,
            return_at: 4,
        });
        inject(&mut r, fault);
        r.sync(&sim, &[]);
        // One pending membership lookup per uncached owner actually read.
        assert_eq!(r.counters().pose_set_lookups, u64::from(n));
    }
}

#[cfg(debug_assertions)]
#[test]
fn restored_page_counts_each_absence() {
    absences(None);
}
#[cfg(debug_assertions)]
fn absences(fault: Option<RenderFault>) {
    let mut sim = Sim::new::<Scene>(512, 1, Identity::default()).unwrap();
    let mut entities = Vec::new();
    sim.world()
        .query::<&Value>()
        .for_each_entity(|e, _| entities.push(e));
    sim.edit(|w| {
        for e in &entities[20..24] {
            w.remove::<Transform>(*e);
        }
    });
    sim.present(&Settings::default());
    let checkpoint = sim.checkpoint();
    let mut r = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
    r.sync(&sim, &[]);
    sim.edit(|w| {
        for e in &entities[20..24] {
            w.insert(*e, Transform(at(2.0, 0.0)));
        }
    });
    sim.present(&Settings::default());
    r.sync(&sim, &[]);
    sim.restore(&checkpoint).unwrap();
    sim.present(&Settings::default());
    inject(&mut r, fault);
    let before = r.counters();
    r.sync(&sim, &[]);
    assert_eq!(r.counters().pose_rows_visited - before.pose_rows_visited, 4);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_unconditional_cache_read_is_refused() {
    for drawn in [false, true] {
        refused(
            cached_owner(
                Some(RenderFault::CachedOwnerPose),
                drawn,
                if drawn { 3 } else { 1 },
            ),
            "cached owner read",
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_missing_work_is_refused() {
    assert!(
        std::panic::catch_unwind(|| uncached_reads(Some(RenderFault::UncountedPoseReads))).is_err()
    );
    assert!(
        std::panic::catch_unwind(|| absences(Some(RenderFault::UncountedPoseAbsences))).is_err()
    );
}

#[test]
fn unsubscribed_owner_reads_pending_settlement() {
    cached_owner(None, false, 4).unwrap();
}

fn reused_owner(fault: Option<RenderFault>, dense: bool, drawn: bool) -> Check {
    let mut sim = Sim::new::<Scene>(if dense { 512 } else { 2 }, 1, Identity::default()).unwrap();
    let reads = Rc::new(RefCell::new(Vec::new()));
    let mut renderer = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
    renderer.add(Cache {
        owners: Vec::new(),
        reads: reads.clone(),
        initially_drawn: drawn,
        return_at: u64::MAX,
    });
    inject(&mut renderer, fault);
    let settings = Settings::default();
    renderer.advance(&mut sim, &mut [], 0, &settings);
    let mut entities = Vec::new();
    sim.world()
        .query::<&Value>()
        .for_each_entity(|e, _| entities.push(e));
    let old = entities[1];
    let mut replacement = old;
    sim.step(1);
    sim.edit(|w| {
        w.despawn(old);
        replacement = w.spawn((Value(1), Transform(at(9.0, 0.0))));
        if dense {
            w.query::<&mut Transform>()
                .for_each(|mut pose| pose.0 = at(9.0, 0.0));
        }
    });
    ensure!(
        old.index == replacement.index && old.generation != replacement.generation,
        "the fixture must reuse the slot with a new generation"
    );
    sim.present(&settings);
    #[cfg(debug_assertions)]
    let visited = renderer.counters().pose_rows_visited;
    renderer.sync(&sim, &[]);
    #[cfg(debug_assertions)]
    ensure!(
        renderer.counters().pose_rows_visited - visited == if dense { 0 } else { 1 },
        "the fixture must select the dense or slot traversal"
    );
    for (entity, want) in [(old, Pose::IDENTITY), (replacement, at(9.0, 0.0))] {
        let got = reads
            .borrow()
            .iter()
            .find(|(owner, _)| *owner == Owner::Entity(entity))
            .unwrap()
            .1;
        ensure!(got == want, "cached generation: dense={dense}, drawn={drawn}, owner={entity:?}, read {got:?}, expected {want:?}");
    }
    reads.borrow_mut().clear();
    sim.step(1);
    sim.edit(|w| w.despawn(replacement));
    sim.present(&settings);
    renderer.sync(&sim, &[]);
    for entity in [old, replacement] {
        let got = reads
            .borrow()
            .iter()
            .find(|(owner, _)| *owner == Owner::Entity(entity))
            .unwrap()
            .1;
        ensure!(
            got == Pose::IDENTITY,
            "dead generation: owner={entity:?}, read {got:?}"
        );
    }
    Ok(())
}

#[test]
fn cached_generation_does_not_read_replacement_pose() {
    for dense in [false, true] {
        for drawn in [false, true] {
            reused_owner(None, dense, drawn).unwrap();
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_generation_bypass_is_refused() {
    for dense in [false, true] {
        for drawn in [false, true] {
            refused(
                reused_owner(Some(RenderFault::StaleOwnerGeneration), dense, drawn),
                "cached generation",
            );
        }
    }
}
