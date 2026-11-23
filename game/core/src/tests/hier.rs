//! The hierarchy's marks (`InHierarchy`): after every operation their rows are
//! the entities with a transform or a parent, which is what a rebuild makes, so
//! a rebuilt world holds the column a continuous one does.

use crate::hier::{HierFault, InHierarchy, Links};
use crate::math::Pose;
use crate::{Entity, Game, Identity, Input, Registration, Sim, Transform, World};

struct Bare;

impl Game for Bare {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// The first entity where the marks and the entities placed differ.
fn unlike(w: &World) -> Option<Entity> {
    let mut rows: Vec<Entity> = w
        .store
        .query::<&InHierarchy>()
        .iter()
        .map(|r| r.0)
        .collect();
    let mut placed: Vec<Entity> = w.store.query::<&Transform>().iter().map(|r| r.0).collect();
    let links: Vec<(Entity, Links)> = w
        .store
        .query::<&Links>()
        .iter()
        .map(|(e, l)| (e, *l))
        .collect();
    placed.extend(
        links
            .into_iter()
            .filter(|(e, _)| w.parent(*e).is_some())
            .map(|r| r.0),
    );
    rows.sort_unstable();
    placed.sort_unstable();
    placed.dedup();
    let pair = rows.iter().zip(&placed).find(|(a, b)| a != b);
    let longer = |a: &[Entity], b: &[Entity]| a.get(b.len()).copied();
    pair.map(|(a, b)| *a.min(b))
        .or_else(|| longer(&rows, &placed).or_else(|| longer(&placed, &rows)))
}

fn kept(fault: Option<HierFault>) -> Result<(), String> {
    let mut sim = Sim::new::<Bare>((), 1, Identity::default()).map_err(|e| e.to_string())?;
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|f| sim.inject_hier(f));
    #[cfg(not(debug_assertions))]
    let _ = fault;
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut roll = move |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    for step in 0..5_000 {
        // Several operations a step, so a changed entity can be under another.
        let operations = 1 + roll(4);
        sim.edit(|w| {
            for _ in 0..operations {
                let all: Vec<Entity> = (0..64).filter_map(|i| w.store.at(i)).collect();
                let (what, at, to) = (roll(6), roll(all.len().max(1)), roll(all.len().max(1)));
                let (e, other) = (all.get(at).copied(), all.get(to).copied());
                match e {
                    None => drop(w.spawn(Transform(Pose::IDENTITY))),
                    Some(e) => match what {
                        0 if all.len() < 48 => drop(w.spawn(())),
                        1 if all.len() < 48 => drop(w.spawn(Transform(Pose::IDENTITY))),
                        2 => drop(w.despawn(e)),
                        3 => drop(w.remove::<Transform>(e)),
                        4 => w.insert(e, Transform(Pose::IDENTITY)),
                        _ => drop(w.set_parent(e, other.filter(|p| p.index % 3 != 0))),
                    },
                }
            }
        });
        if let Some(e) = unlike(&sim.world) {
            return Err(format!(
                "step {step}: the marks and the entities placed differ at {e}"
            ));
        }
    }
    sim.rebuild_derived();
    match unlike(&sim.world) {
        Some(e) => Err(format!("a rebuild's marks differ at {e}")),
        None => Ok(()),
    }
}

#[test]
fn the_marks_are_the_entities_placed_after_every_operation_and_a_rebuild() {
    kept(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_marks_written_on_roots_alone_are_refused() {
    let found = kept(Some(HierFault::PlaceRootsOnly)).unwrap_err();
    assert!(
        found.contains("the marks and the entities placed differ"),
        "{found}"
    );
}
