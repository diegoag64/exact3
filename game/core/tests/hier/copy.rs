//! A moved entity with no parent costs a copy (LLP 1183 §8): its transform written
//! by the game and its world pose by the step, and nothing else; no membership
//! written that does not change; no search among the roots; and a merge of the
//! changed entities with the roots that compares at most both.

use super::*;

/// `n` entities, each its own root or in trees of ten (a root, three children,
/// two under each), of which those whose `Node` is a multiple of `every` turn
/// each tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Field {
    pub n: u32,
    pub trees: bool,
    pub every: u32,
}

struct Moving;

impl Game for Moving {
    type Args = Field;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, f: &Field) {
        let mut all = Vec::new();
        for i in 0..f.n {
            let at = pose([i as f32, -0.0, 1.0], turn(Vec3::Z, i as f32), [1.0; 3]);
            let e = w.spawn((Transform(at), Node(i)));
            let parent = match i % 10 {
                0 => None,
                j @ 1..=3 => Some(i - j),
                j => Some(i - j + 1 + (j - 4) / 2),
            };
            if let Some(p) = parent.filter(|_| f.trees) {
                w.set_parent(e, Some(all[p as usize])).unwrap();
            }
            all.push(e);
        }
    }
    fn tick(w: &mut World, _: &Input, f: &Field) {
        let step = turn(Vec3::Y, 1.0);
        w.query::<(&Node, &mut Transform)>()
            .for_each(|(node, mut t)| {
                if node.0 % f.every == 0 {
                    t.0.rotation = (step * t.0.rotation).normalize();
                }
            });
    }
}

/// One tick of a field, counted after two that settle it.
fn counted(field: Field, seed: Option<Seed>) -> Result<(Counters, HierWork), String> {
    let mut sim = Sim::new::<Moving>(field, 1, Identity::default()).map_err(text)?;
    inject(&sim, seed);
    sim.step(2);
    sim.reset_counters();
    sim.step(1);
    Ok((sim.counters(), sim.hier_work()))
}

/// The laws, stated before the run, at 1,000, 8,000 and 64,000 entities.
fn copied(seed: Option<Seed>) -> Check {
    if !Counters::COUNTED {
        return Ok(());
    }
    for n in [1_000u32, 8_000, 64_000] {
        // Every entity turns and none has a parent.
        let field = Field {
            n,
            trees: false,
            every: 1,
        };
        let (c, h) = counted(field, seed)?;
        let what = format!("N = {n}, no parents");
        ensure!(
            c.rows_written() == 2 * n as u64 && c.rows_marked() == c.rows_written(),
            "{what}: {} rows written and {} marked; the law is two a moved entity, {}",
            c.rows_written(),
            c.rows_marked(),
            2 * n
        );
        ensure!(
            c.rows_propagated() == n as u64,
            "{what}: {} rows propagated, not {n}",
            c.rows_propagated()
        );
        ensure!(
            h.placed == 0,
            "{what}: {} membership rows written in a tick that changes no parent",
            h.placed
        );
        ensure!(
            h.searches == 0 && h.merged == 0,
            "{what}: {} searches among the roots and {} comparisons in the merge",
            h.searches,
            h.merged
        );
        // The root of one tree in ten turns: the merge compares at most the
        // changed entities and the roots, here one of each a mover.
        let movers = n as u64 / 100;
        let field = Field {
            n,
            trees: true,
            every: 100,
        };
        let (c, h) = counted(field, seed)?;
        let what = format!("N = {n}, trees of ten");
        ensure!(
            c.rows_written() == 11 * movers && c.rows_propagated() == 10 * movers,
            "{what}: {} rows written and {} propagated; the law is {} and {}",
            c.rows_written(),
            c.rows_propagated(),
            11 * movers,
            10 * movers
        );
        ensure!(
            h.placed == 0 && h.searches == 0,
            "{what}: {} membership rows written and {} searches among the roots",
            h.placed,
            h.searches
        );
        ensure!(
            h.merged <= 2 * movers,
            "{what}: {} comparisons in the merge; the law is at most {}",
            h.merged,
            2 * movers
        );
    }
    // Ten of N move: the work is ten copies at either size.
    for n in [1_000u32, 64_000] {
        let field = Field {
            n,
            trees: false,
            every: n / 10,
        };
        let (c, h) = counted(field, seed)?;
        ensure!(
            c.rows_written() == 20 && c.rows_propagated() == 10 && h.placed == 0,
            "N = {n}, ten moving: {} rows written and {} propagated; the law is 20 and 10",
            c.rows_written(),
            c.rows_propagated()
        );
    }
    Ok(())
}

#[test]
fn a_moved_entity_with_no_parent_costs_two_rows_and_no_search() {
    copied(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_step_that_searches_among_the_roots_is_refused() {
    refused(
        copied(Some(Seed::Hier(HierFault::SearchRoots))),
        "N = 1000, no parents: 1000 searches among the roots",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_step_that_rewrites_membership_is_refused() {
    refused(
        copied(Some(Seed::Hier(HierFault::RewriteMembership))),
        "N = 1000, no parents: 3000 rows written and 3000 marked",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_step_that_copies_every_pose_is_refused() {
    refused(
        copied(Some(Seed::Store(Fault::PropagateEveryPose))),
        "N = 1000, trees of ten: 1010 rows written and 1000 propagated",
    );
}
