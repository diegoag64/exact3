//! Work follows change (check 2; LLP 1177.010 W10): the rows a tick propagates, and the
//! compositions, ancestor visits and breaks the step does for them.

use super::*;

fn work_follows_change(seed: Option<Seed>) -> Check {
    for n in [1_000u32, 64_000] {
        let mut sim = forest(n)?;
        inject(&sim, seed);
        let all = entities(&sim);
        let tree = (n / 20) as usize * 10;
        let (root, leaf) = (all[tree], all[tree + 9]);
        // The bounds, stated before the run: the rows under what moved, at any N.
        let cases: [(&str, &[Entity], bool, u64); 4] = [
            ("moving one leaf", &[leaf], false, 1),
            ("moving one root", &[root], false, 10),
            ("an idle tick", &[], false, 0),
            ("a write of the same value", &[root], true, 0),
        ];
        for (what, movers, same, bound) in cases {
            plan(&mut sim, movers, same);
            let since = sim.world().revision();
            sim.reset_counters();
            sim.step(1);
            let rows = sim.counters().rows_propagated();
            ensure!(
                !Counters::COUNTED || rows == bound,
                "N = {n}: {what} propagated {rows} rows, not {bound}"
            );
            let marked = sim.world().changed::<WorldPose>(since).count() as u64;
            ensure!(
                marked == bound,
                "N = {n}: {what} marked {marked} world poses, not {bound}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_tick_propagates_the_subtrees_under_what_it_changed() {
    work_follows_change(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_propagate_that_walks_every_entity_is_refused() {
    refused(
        work_follows_change(Some(Seed::Store(Fault::PropagateEveryPose))),
        "N = 1000: moving one leaf propagated 1000 rows, not 1",
    );
}

/// What the law allows one change, computed from the hierarchy as the world reports
/// it: the roots of the moved and of the teleported entities (those with no
/// ancestor among them), the rows under each set of roots, and their depths.
// Work counters and the laws that read them exist only in development builds.
#[cfg(debug_assertions)]
struct Allowed {
    rows: u64,
    broken: u64,
    ancestors: u64,
}

#[cfg(debug_assertions)]
fn allowed(sim: &Sim, moved: &[Entity], teleported: &[Entity]) -> Allowed {
    let w = sim.world();
    let depth = |e: Entity| std::iter::successors(w.parent(e), |a| w.parent(*a)).count() as u64;
    let under = |set: &[Entity]| {
        let roots = set.iter().filter(|e| {
            let mut above = std::iter::successors(w.parent(**e), |a| w.parent(*a));
            !above.any(|a| set.contains(&a))
        });
        let rows = roots.clone().map(|r| 1 + w.descendants(*r).count() as u64);
        (rows.sum::<u64>(), roots.map(|r| depth(*r)).sum::<u64>())
    };
    let ((rows, above), (broken, broken_above)) = (under(moved), under(teleported));
    Allowed {
        rows,
        broken,
        ancestors: above + rows + broken_above + broken,
    }
}

/// One edit that moves and teleports entities, and the law it is held to, stated
/// before it runs:
///
/// - every row propagated is one composition, and the rows are those under the
///   roots of what moved;
/// - the entities broken are those under the roots of what was teleported, each
///   once;
/// - the ancestors read are at most each root's depth, once, plus one for each row
///   propagated or broken: never a depth for each descendant.
#[cfg(debug_assertions)]
fn held(sim: &mut Sim, what: &str, moved: &[Entity], teleported: &[Entity]) -> Check {
    let law = allowed(sim, moved, teleported);
    sim.reset_counters();
    sim.edit(|w| {
        moved
            .iter()
            .for_each(|e| w.require_mut::<Transform>(*e).0.translation.x += 1.0);
        teleported.iter().for_each(|e| w.teleport(*e));
    });
    let (rows, work) = (sim.counters().rows_propagated(), sim.hier_work());
    ensure!(
        rows == law.rows && work.compositions == rows,
        "{what}: {rows} rows propagated and {} compositions; the law is {} of each",
        work.compositions,
        law.rows
    );
    ensure!(
        work.broken == law.broken,
        "{what}: {} entities broken; the law is {}",
        work.broken,
        law.broken
    );
    ensure!(
        work.ancestors <= law.ancestors,
        "{what}: {} ancestors read; the law allows {}",
        work.ancestors,
        law.ancestors
    );
    Ok(())
}

#[cfg(debug_assertions)]
fn the_law(seed: Option<Seed>) -> Check {
    for depth in [8usize, 64] {
        let mut sim = empty(seed)?;
        let step = pose([1.0, 0.0, 0.0], turn(Vec3::Z, 5.0), [1.0; 3]);
        // A chain `depth` deep, and as many leaves under its last entity.
        let (line, leaves) = sim.edit(|w| {
            let line = chain(w, &vec![step; depth]);
            let leaves: Vec<Entity> = (0..depth)
                .map(|i| {
                    let leaf = w.spawn((Transform(step), Node(i as u32)));
                    w.set_parent(leaf, line.last().copied()).unwrap();
                    leaf
                })
                .collect();
            (line, leaves)
        });
        let every: Vec<Entity> = line.iter().chain(&leaves).copied().collect();
        let mut top_and_leaves = vec![line[0]];
        top_and_leaves.extend(&leaves);
        let cases: [(&str, &[Entity], &[Entity]); 4] = [
            ("moving a leaf", &leaves[..1], &[]),
            ("moving the top", &line[..1], &[]),
            ("moving and teleporting every entity", &every, &every),
            ("moving the top and every leaf", &top_and_leaves, &[]),
        ];
        for (what, moved, teleported) in cases {
            held(
                &mut sim,
                &format!("depth {depth}: {what}"),
                moved,
                teleported,
            )?;
        }
        // The same shape with no transform on every other entity of the chain: a
        // walk passes through each of those, and that is work it counts.
        let mut sim = empty(seed)?;
        let (line, leaves) = sim.edit(|w| {
            let mut line: Vec<Entity> = Vec::new();
            for i in 0..depth {
                let e = match i % 2 {
                    0 => w.spawn((Transform(step), Node(i as u32))),
                    _ => w.spawn(Node(i as u32)),
                };
                if let Some(parent) = line.last() {
                    w.set_parent(e, Some(*parent)).unwrap();
                }
                line.push(e);
            }
            let leaves: Vec<Entity> = (0..depth)
                .map(|i| {
                    let leaf = w.spawn((Transform(step), Node(i as u32)));
                    w.set_parent(leaf, line.last().copied()).unwrap();
                    leaf
                })
                .collect();
            (line, leaves)
        });
        let bare = format!("depth {depth}, every other with no transform");
        held(
            &mut sim,
            &format!("{bare}: moving a leaf"),
            &leaves[..1],
            &[],
        )?;
        held(
            &mut sim,
            &format!("{bare}: moving the top"),
            &line[..1],
            &[],
        )?;
    }
    for n in [1_000u32, 64_000] {
        let mut sim = forest(n)?;
        inject(&sim, seed);
        let all = entities(&sim);
        let tree = (n / 20) as usize * 10;
        let roots: Vec<Entity> = all.iter().step_by(100).copied().collect();
        let cases: [(&str, &[Entity], &[Entity]); 4] = [
            ("moving one leaf", &all[tree + 9..tree + 10], &[]),
            ("moving one root", &all[tree..tree + 1], &[]),
            (
                "moving and teleporting one tree",
                &all[tree..tree + 10],
                &all[tree..tree + 10],
            ),
            ("moving one root in ten", &roots, &[]),
        ];
        for (what, moved, teleported) in cases {
            held(&mut sim, &format!("N = {n}: {what}"), moved, teleported)?;
        }
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn compositions_are_rows_and_ancestors_are_read_once_a_root_at_two_sizes() {
    the_law(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_step_that_recomposes_the_chain_above_a_root_is_refused() {
    refused(
        the_law(Some(Seed::Hier(HierFault::RecomposeChain))),
        "depth 8: moving a leaf: 1 rows propagated and 9 compositions",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_walk_that_does_not_count_passing_through_an_entity_with_no_transform_is_refused() {
    refused(
        the_law(Some(Seed::Hier(HierFault::PassThroughUncounted))),
        "depth 8, every other with no transform: moving the top: 16 rows propagated and 12",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_breaks_that_walk_overlapping_subtrees_are_refused() {
    refused(
        the_law(Some(Seed::Hier(HierFault::BreaksOverlap))),
        "depth 8: moving and teleporting every entity: 108 entities broken; the law is 16",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_root_finding_that_reads_a_depth_for_each_descendant_is_refused() {
    refused(
        the_law(Some(Seed::Hier(HierFault::NoAncestorMemo))),
        "depth 8: moving the top and every leaf",
    );
}

#[cfg(debug_assertions)]
fn high_index_memo_law(n: u32, seed: Option<Seed>) -> Check {
    let mut sim = empty(seed)?;
    let (parent, child) = sim.edit(|w| {
        let mut last = None;
        let mut prev = None;
        for i in 0..n {
            prev = last;
            last = Some(w.spawn((Transform(Pose::IDENTITY), Node(i))));
        }
        let (parent, child) = (prev.unwrap(), last.unwrap());
        w.set_parent(child, Some(parent)).unwrap();
        (parent, child)
    });
    assert_eq!(parent.index, n - 2);
    sim.reset_counters();
    sim.edit(|w| w.require_mut::<Transform>(child).0.translation.x += 1.0);
    let work = sim.hier_work();
    let bound = 8;
    ensure!(
        work.memo <= bound,
        "N = {n}: ancestor memo touched {} slots; bound is {bound}",
        work.memo
    );
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn high_index_ancestor_memo_ignores_the_world_size() {
    for n in [1_000u32, 64_000] {
        high_index_memo_law(n, None).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_dense_ancestor_memo_is_refused() {
    for n in [1_000u32, 64_000] {
        refused(
            high_index_memo_law(n, Some(Seed::Hier(HierFault::DenseMemo))),
            "ancestor memo touched",
        );
    }
}
