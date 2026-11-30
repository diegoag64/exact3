//! The hierarchy: what a tick costs that moves 1 % of a forest's entities, in
//! trees of ten (a root, three children, two under each), against the same
//! entities with no parents.
//!
//! The step after the tick recomputes the subtree under each mover: ten rows for a
//! root, one for a leaf or an entity with no parent. `core/tests/hier.rs` holds that
//! law at two sizes; this measures its time.

use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;

/// The entities a tick moves, in the order setup chose them.
#[derive(Clone, Data)]
pub struct Movers {
    #[data(owned)]
    pub list: Vec<Entity>,
}

components! { resources: [Movers] }

/// Which forest, and which of its entities move: one in a hundred.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Grove {
    pub entities: u32,
    /// Trees of ten, or no parents.
    pub trees: bool,
    /// The movers are leaves, not roots.
    pub leaves: bool,
}

impl Grove {
    /// The rows the step after a tick recomputes.
    pub fn law(&self) -> u64 {
        let movers = self.entities as u64 / 100;
        match (self.trees, self.leaves) {
            (true, false) => movers * 10,
            (true, true) => movers,
            (false, _) => 0,
        }
    }
}

pub struct Forest;

impl Game for Forest {
    type Args = Grove;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, g: &Grove) {
        let at = |i: u32| {
            Transform(Pose {
                translation: Vec3::new(i as f32, 0.0, 0.0),
                rotation: Quat::from_axis_angle(Vec3::Z, 0.1 * i as f32),
                scale: Vec3::ONE,
            })
        };
        let mut list = Vec::new();
        for tree in 0..g.entities / 10 {
            let root = w.spawn(at(0));
            let mut last = root;
            for child in 0..3 {
                let c = w.spawn(at(child));
                for leaf in 0..2 {
                    last = w.spawn(at(leaf));
                    if g.trees {
                        w.set_parent(last, Some(c)).unwrap();
                    }
                }
                if g.trees {
                    w.set_parent(c, Some(root)).unwrap();
                }
            }
            if tree % 10 == 0 {
                list.push(if g.leaves { last } else { root });
            }
        }
        w.insert_resource(Movers { list });
    }
    fn tick(w: &mut World, _: &Input, _: &Grove) {
        let movers = w.resource::<Movers>();
        for e in &movers.list {
            w.require_mut::<Transform>(*e).0.translation.y += 0.01;
        }
    }
}

/// One row of the table.
pub struct Row {
    pub grove: Grove,
    /// Rows the step recomputed, counted, or the law where nothing counts.
    pub rows: u64,
    /// The least time of a tick, in nanoseconds; and of an idle tick of the forest.
    pub tick: f64,
    pub idle: f64,
}

#[cfg(not(target_arch = "wasm32"))]
pub fn measure(grove: Grove) -> Row {
    let mut sim = Sim::new::<Forest>(grove, 1, Identity::default()).unwrap();
    sim.step(2);
    sim.reset_counters();
    sim.step(1);
    let rows = match Counters::COUNTED {
        true => sim.counters().rows_propagated(),
        false => grove.law(),
    };
    let tick = crate::least(30, || sim.step(1));
    let mut idle = Sim::new::<Idle>(grove, 1, Identity::default()).unwrap();
    // An idle tick is under the clock's resolution: a sample is a thousand.
    let idle = crate::least(30, || idle.step(1_000)) / 1e3;
    Row {
        grove,
        rows,
        tick,
        idle,
    }
}

/// The forest, with a tick that moves nothing.
pub struct Idle;

impl Game for Idle {
    type Args = Grove;
    fn registration() -> Registration {
        Forest::registration()
    }
    fn setup(w: &mut World, g: &Grove) {
        Forest::setup(w, g);
    }
    fn tick(_: &mut World, _: &Input, _: &Grove) {}
}
