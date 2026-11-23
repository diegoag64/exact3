//! A capability of the test's own: `Follow` keeps, on each posed entity, its
//! distance from the world's origin as the engine-owned `Distance`, following the
//! subtrees the hierarchy's step changed. It reads marks and writes `Distance`
//! through the key it was made with. A game reads `Distance` and cannot write it,
//! and another capability's key is refused.

use super::*;
use engine::EngineKey;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// An entity's distance from the world's origin, as `Follow` last saw its pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Distance(pub f32);

pub mod owned {
    use super::Distance;
    exact_game_core::components! {
        engine: [Distance],
    }
}

impl Rebuild for Distance {
    const READS: &'static [u64] = &[Transform::ID];
    fn rebuild(w: &mut World, _: Cleared<'_>) {
        let key = w.capability::<Follow>().key;
        let posed: Vec<(Entity, WorldPose)> = w
            .query::<&WorldPose>()
            .iter()
            .map(|(e, p)| (e, *p))
            .collect();
        for (e, pose) in posed {
            engine::insert(w, &key, e, Distance(pose.0.translation.length()));
        }
    }
}

/// Follows the hierarchy. What it keeps outside the world's pages is the revision
/// it has read up to, in this store, since the last restore or load. A restore
/// and a fork open pages taken between ticks, when a distance may still be the
/// pose of the tick before, and a fork's store counts revisions of its own; so
/// after either, and after a load, it computes every distance again.
pub struct Follow {
    key: EngineKey,
    since: Option<Revision>,
}

impl Follow {
    pub fn made(key: EngineKey) -> Box<dyn Capability> {
        Box::new(Follow { key, since: None })
    }

    /// Brings every distance up to the world poses: those under the subtrees the
    /// step changed since the last call, or every one. With `history`, a seed, each
    /// changed root is given instead how many subtrees changed since the world
    /// began: a count a continuous run and a loaded one do not share.
    pub fn step(w: &mut World, history: bool) {
        let (key, since) = (w.capability::<Follow>().key, w.capability::<Follow>().since);
        let marks = engine::marks(w, &key);
        let counted = history.then(|| marks.changed_subtrees(Revision(0)).len() as f32);
        let roots = match since {
            Some(since) => marks.changed_subtrees(since),
            None => {
                let mut all: Vec<Entity> = w.query::<&WorldPose>().iter().map(|r| r.0).collect();
                all.extend(w.query::<&Distance>().iter().map(|r| r.0));
                all.sort_unstable();
                all.dedup();
                all
            }
        };
        for root in roots {
            let under = since.map(|_| w.descendants(root)).into_iter().flatten();
            let under: Vec<Entity> = [root].into_iter().chain(under).collect();
            for e in under {
                let far = w.get::<WorldPose>(e).map(|p| p.0.translation.length());
                let far = counted.filter(|_| e == root && far.is_some()).or(far);
                match (far, w.has::<Distance>(e)) {
                    (Some(far), true) => {
                        let mut kept = engine::get_mut::<Distance>(w, &key, e).unwrap();
                        kept.set_if_neq(Distance(far));
                    }
                    (Some(far), false) => engine::insert(w, &key, e, Distance(far)),
                    (None, true) => drop(engine::remove::<Distance>(w, &key, e)),
                    (None, false) => {}
                }
            }
        }
        w.capability_mut::<Follow>().since = Some(engine::marks(w, &key).revision());
    }
}

impl Capability for Follow {
    fn name(&self) -> &'static str {
        "follow"
    }
    fn checkpoint(&self) -> Box<dyn std::any::Any> {
        Box::new(())
    }
    fn restore(&mut self, _: &dyn std::any::Any) {
        self.since = None;
    }
    fn save(&self, _: &mut data::Writer) {}
    fn load(&mut self, _: &mut data::Reader) -> Result<(), data::DecodeError> {
        self.since = None;
        Ok(())
    }
    fn checkpoint_cost(&self) -> Cost {
        Cost::Pages
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// A capability that registered no list, whose key the test holds.
pub struct Stranger(pub EngineKey);

impl Capability for Stranger {
    fn name(&self) -> &'static str {
        "stranger"
    }
    fn checkpoint(&self) -> Box<dyn std::any::Any> {
        Box::new(())
    }
    fn restore(&mut self, _: &dyn std::any::Any) {}
    fn save(&self, _: &mut data::Writer) {}
    fn load(&mut self, _: &mut data::Reader) -> Result<(), data::DecodeError> {
        Ok(())
    }
    fn checkpoint_cost(&self) -> Cost {
        Cost::Pages
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// The grove of the reading check, with a stranger beside the follower.
struct Strangers;

impl Game for Strangers {
    type Args = u8;
    fn registration() -> Registration {
        let stranger = |key| Box::new(Stranger(key)) as Box<dyn Capability>;
        reads::Grove::registration().capability(None, stranger)
    }
    fn setup(w: &mut World, script: &u8) {
        reads::Grove::setup(w, script);
    }
    fn tick(w: &mut World, input: &Input, script: &u8) {
        reads::Grove::tick(w, input, script);
    }
}

/// Each entity's distance, and its world pose's.
fn distances(sim: &Sim) -> Vec<(Entity, Option<f32>, Option<f32>)> {
    let w = sim.world();
    let mut all = Vec::new();
    w.query::<(&Node, Option<&Distance>, Option<&WorldPose>)>()
        .for_each_entity(|e, (_, d, p)| {
            all.push((e, d.map(|d| d.0), p.map(|p| p.0.translation.length())))
        });
    all
}

/// A write through the door: what it is, the component, the key's holder, and
/// the write.
type DoorWrite = (
    &'static str,
    &'static str,
    &'static str,
    fn(&mut World, Entity),
);

fn stranger(w: &World) -> EngineKey {
    w.capability::<Stranger>().0
}

fn follower(w: &World) -> EngineKey {
    w.capability::<Follow>().key
}

/// The follower's own code inserts, updates and removes its distances, each a
/// world pose's; the stranger's key, and the follower's on another list, are
/// refused before any write, naming the component and its owner.
fn owner_writes_alone(seed: Option<Seed>) -> Check {
    let mut sim = Sim::new::<Strangers>(reads::TAKEN_OFF, 3, Identity::default()).map_err(text)?;
    inject(&sim, seed);
    let mut seen = vec![distances(&sim)];
    for _ in 0..4 {
        sim.step(1);
        seen.push(distances(&sim));
    }
    // A tick's distances are the poses the step derived after the tick before. The
    // follower inserts at tick 0, removes the root that lost its pose at tick 1,
    // and updates the child that moved at tick 2.
    let (mut follows, mut writes) = (true, [0; 3]);
    for (was, now) in seen.iter().zip(&seen[1..]) {
        for ((_, from, pose), (_, to, _)) in was.iter().zip(now) {
            follows &= to == pose;
            match (from, to) {
                (None, Some(_)) => writes[0] += 1,
                (Some(a), Some(b)) if a != b => writes[1] += 1,
                (Some(_), None) => writes[2] += 1,
                _ => {}
            }
        }
    }
    ensure!(
        follows && writes.iter().all(|n| *n > 0),
        "the follower's distances are not the poses of the tick before, or it did not \
         insert, update and remove ({writes:?}): {seen:?}"
    );
    let e = seen[4].iter().find(|r| r.1.is_some()).map(|r| r.0).unwrap();
    let before = (sim.hash(), distances(&sim));
    let follows = "the capability `follow`'s";
    let writes: [DoorWrite; 6] = [
        ("an insert", "Distance", follows, |w, e| {
            engine::insert(w, &stranger(w), e, Distance(0.0))
        }),
        ("a removal", "Distance", follows, |w, e| {
            let _ = engine::remove::<Distance>(w, &stranger(w), e);
        }),
        ("a guard", "Distance", follows, |w, e| {
            drop(engine::get_mut::<Distance>(w, &stranger(w), e))
        }),
        ("an insert", "WorldPose", "the hierarchy's", |w, e| {
            engine::insert(w, &follower(w), e, WorldPose(Pose::IDENTITY))
        }),
        ("a removal", "WorldPose", "the hierarchy's", |w, e| {
            let _ = engine::remove::<WorldPose>(w, &stranger(w), e);
        }),
        (
            "a guard",
            "Node",
            "in no list a capability registered",
            |w, e| drop(engine::get_mut::<Node>(w, &follower(w), e)),
        ),
    ];
    for (what, name, owner, write) in writes {
        let found = sim.edit(|w| catch_unwind(AssertUnwindSafe(|| write(w, e))));
        let Err(panic) = found else {
            return Err(format!(
                "{what} of `{name}` through another's key was not refused"
            ));
        };
        let message = panic.downcast_ref::<String>().cloned().unwrap_or_default();
        ensure!(
            message.contains(&format!("::{name}` is")) && message.contains(owner),
            "{what} of `{name}` was refused with {message:?}"
        );
        ensure!(
            (sim.hash(), distances(&sim)) == before,
            "{what} of `{name}` was refused after it wrote"
        );
    }
    Ok(())
}

#[test]
fn a_capabilitys_key_writes_its_own_components_and_no_other_key_does() {
    owner_writes_alone(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_door_that_writes_for_any_key_is_refused() {
    refused(
        owner_writes_alone(Some(Seed::Hier(HierFault::DoorIgnoresKey))),
        "an insert of `Distance` through another's key was not refused",
    );
}

#[test]
fn a_capability_cannot_register_the_cores_list_or_another_capabilitys() {
    struct Claims;
    impl Game for Claims {
        type Args = ();
        fn registration() -> Registration {
            let claim = |key| Box::new(Stranger(key)) as Box<dyn Capability>;
            Registration::new().capability(Some(exact_game_core::list()), claim)
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    let refused = Sim::new::<Claims>((), 1, Identity::default()).err();
    assert!(
        matches!(refused, Some(SimError::DuplicateList { .. })),
        "a capability registered the core's list: {refused:?}"
    );
    struct Twice;
    impl Game for Twice {
        type Args = u8;
        fn registration() -> Registration {
            let claim = |key| Box::new(Stranger(key)) as Box<dyn Capability>;
            reads::Grove::registration().capability(Some(owned::list()), claim)
        }
        fn setup(_: &mut World, _: &u8) {}
        fn tick(_: &mut World, _: &Input, _: &u8) {}
    }
    let refused = Sim::new::<Twice>(0, 1, Identity::default()).err();
    assert!(
        matches!(refused, Some(SimError::DuplicateList { .. })),
        "two capabilities registered one list: {refused:?}"
    );
}
