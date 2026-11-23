//! History (check 6): a save keeps the hierarchy and its poses, and a load checks the
//! relation before anything walks it.

use super::reads::{Grove, RANDOM};
use super::*;

/// Rows written by hand, by entity: its parent, prev, next, first and last.
#[cfg(debug_assertions)]
type Forged = fn(&[Entity], Entity) -> Vec<(usize, [Option<Entity>; 5])>;

/// A world of four entities whose relation rows are written by hand, saved, and
/// loaded: what the load refused with, or that it loaded.
#[cfg(debug_assertions)]
fn forge(rows: Forged, seed: Option<HierFault>) -> Result<String, String> {
    let mut sim = empty(None)?;
    // The spawns' breaks are applied before the rows are forged, so nothing walks
    // them before the load.
    let (all, gone) = sim.edit(|w| {
        let all: Vec<Entity> = (0..4).map(|i| w.spawn(Node(i))).collect();
        let gone = w.spawn(Node(9));
        w.despawn(gone);
        (all, gone)
    });
    sim.edit(|w| {
        for (at, links) in rows(&all, gone) {
            w.forge_links(all[at], links);
        }
    });
    let loaded = match seed {
        Some(fault) => Sim::load_hier_seeded::<Empty>(&sim.save(), fault),
        None => Sim::load::<Empty>(&sim.save()),
    };
    match loaded {
        Ok(_) => Err("the save loaded".into()),
        Err(error) => Ok(error.to_string()),
    }
}

#[cfg(debug_assertions)]
const BROKEN: [(&str, Forged); 7] = [
    ("at 0v0: it names 4v0, which is not alive", |_, gone| {
        vec![(0, [Some(gone), None, None, None, None])]
    }),
    // A child that is its own next sibling: its parent's last child is no end.
    (
        "at 0v0: its first or its last child is not an end of its list",
        |e, _| {
            vec![
                (0, [None, None, None, Some(e[1]), Some(e[1])]),
                (1, [Some(e[0]), None, Some(e[1]), None, None]),
            ]
        },
    ),
    ("at 1v0: it and a sibling do not name each other", |e, _| {
        vec![
            (0, [None, None, None, Some(e[1]), Some(e[2])]),
            (1, [Some(e[0]), None, Some(e[2]), None, None]),
            (2, [Some(e[0]), None, None, None, None]),
        ]
    }),
    (
        "at 0v0: its first or its last child is not an end of its list",
        |e, _| {
            vec![
                (0, [None, None, None, Some(e[1]), Some(e[1])]),
                (1, [Some(e[0]), None, Some(e[2]), None, None]),
                (2, [Some(e[0]), Some(e[1]), None, None, None]),
            ]
        },
    ),
    (
        "at 1v0: it is not in its parent's list of children",
        |e, _| vec![(1, [Some(e[0]), None, None, None, None])],
    ),
    (
        "at 2v0: it is not in its parent's list of children",
        |e, _| {
            vec![
                (0, [None, None, None, Some(e[2]), Some(e[2])]),
                (2, [Some(e[1]), None, None, None, None]),
            ]
        },
    ),
    ("at 0v0: it is under itself", |e, _| {
        vec![
            (0, [Some(e[1]), None, None, Some(e[1]), Some(e[1])]),
            (1, [Some(e[0]), None, None, Some(e[0]), Some(e[0])]),
        ]
    }),
];

#[cfg(debug_assertions)]
fn refuses_each_rule(seed: Option<HierFault>) -> Check {
    for (why, rows) in BROKEN {
        let found = forge(rows, seed)?;
        ensure!(
            found.contains(why) && found.contains("relation"),
            "a save broken {why:?} was refused with {found:?}"
        );
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_load_refuses_each_broken_rule_of_the_relation_by_entity() {
    refuses_each_rule(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_load_that_does_not_check_the_relation_is_refused() {
    refused(
        refuses_each_rule(Some(HierFault::AcceptAnyLinks)),
        "the save loaded",
    );
}

/// Random valid hierarchies of up to twelve entities, each saved and loaded.
#[test]
fn ten_thousand_random_valid_hierarchies_load() {
    let mut sim = empty(None).unwrap();
    let (mut roll, mut model) = (Roll(0xfee1), Model::default());
    for step in 0..10_000u32 {
        for _ in 0..3 {
            let alive: Vec<Entity> = model.parent.keys().copied().collect();
            let pick = |roll: &mut Roll| alive[roll.below(alive.len())];
            match roll.below(6) {
                0 if alive.len() < 12 => {
                    let posed = roll.below(2) == 0;
                    let e = sim.edit(|w| match posed {
                        true => w.spawn((Transform(Pose::IDENTITY), Node(step))),
                        false => w.spawn(Node(step)),
                    });
                    model.spawn(e);
                }
                1 if alive.len() > 4 => {
                    let e = pick(&mut roll);
                    model.despawn(e);
                    sim.edit(|w| w.despawn(e));
                }
                _ if !alive.is_empty() => {
                    let (child, parent) = (pick(&mut roll), pick(&mut roll));
                    let parent = (roll.below(4) != 0).then_some(parent);
                    if model.refusal(child, parent).is_none() {
                        model.set_parent(child, parent);
                        sim.edit(|w| w.set_parent(child, parent)).unwrap();
                    }
                }
                _ => {}
            }
        }
        let loaded = Sim::load::<Empty>(&sim.save())
            .unwrap_or_else(|e| panic!("step {step}: a valid hierarchy was refused: {e}"));
        lists_agree(&loaded, &model, &format!("step {step}, loaded")).unwrap();
    }
}

/// The check's work, dense and sparse, each at two sizes eightfold apart: `n`
/// related entities from index 0, and from index 1,000,000 after as many with no
/// relation. Its work is counted from its first instruction: the runs and rows it
/// decodes, the entries it allocates and fills, the rows it reads and the page
/// slots it touches (one for a row's links, two for whether an entity is alive or
/// which one an index holds). The bound, stated before the run, is thirty for each
/// relation row, and four:
///
/// - decoding: at most `n` runs, read once and held in at most twice their number
///   of entries (four at least), and `n` rows, allocated and filled (5 n + 4);
/// - each row's entity, and the list of rows, allocated and filled (4 n);
/// - each row read with what it names: whether each of five is alive, and the
///   links of each (16 n);
/// - each child once in its parent's list (n), and each entity reached from a
///   root, with its first child and its next read (3 n).
// Work counters and the laws that read them exist only in development builds.
#[cfg(debug_assertions)]
fn check_is_linear(seed: Option<HierFault>) -> Check {
    let cases = [
        (1_000usize, 0u32),
        (8_000, 0),
        (2, 1_000_000),
        (16, 1_000_000),
    ];
    let mut over = Vec::new();
    for (n, from) in cases {
        let mut sim = empty(None)?;
        sim.edit(|w| {
            for _ in 0..from {
                w.spawn(());
            }
            let line = chain(w, &vec![Pose::IDENTITY; n / 2]);
            for i in 0..n / 2 {
                let leaf = w.spawn(Node(i as u32));
                w.set_parent(leaf, Some(line[i / 4])).unwrap();
            }
        });
        let saved = sim.save();
        let loaded = match seed {
            #[cfg(debug_assertions)]
            Some(fault) => Sim::load_hier_seeded::<Empty>(&saved, fault),
            _ => Sim::load::<Empty>(&saved),
        };
        let checked = loaded.map_err(text)?.hier_work().checked;
        let bound = 30 * n as u64 + 4;
        if checked > bound {
            over.push(format!(
                "{n} relation rows from index {from}: a load's check did {checked} work; the \
                 bound is {bound}"
            ));
        }
    }
    ensure!(over.is_empty(), "{}", over.join("; "));
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_loads_check_of_the_relation_costs_its_rows_wherever_they_are() {
    check_is_linear(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_check_that_walks_each_rows_ancestors_is_refused() {
    refused(
        check_is_linear(Some(HierFault::ValidateByAncestors)),
        "1000 relation rows from index 0: a load's check did",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_check_that_collects_its_rows_through_a_query_is_refused() {
    refused(
        check_is_linear(Some(HierFault::CollectedByQuery)),
        "2 relation rows from index 1000000: a load's check did",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_check_that_marks_what_it_reached_by_index_is_refused() {
    refused(
        check_is_linear(Some(HierFault::ReachedByIndex)),
        "2 relation rows from index 1000000: a load's check did",
    );
}

/// The world's hash, each entity's parent and children, and the world poses.
type Shape = (u64, Vec<(Entity, Option<Entity>, Vec<Entity>)>, Poses);

fn shape(sim: &Sim) -> Shape {
    let w = sim.world();
    let lists = entities(sim)
        .into_iter()
        .map(|e| (e, w.parent(e), w.children(e).collect()))
        .collect();
    (sim.hash(), lists, poses(sim))
}

fn kept_by_a_save(seed: Option<Seed>) -> Check {
    let start = || -> Result<Sim, String> {
        let sim = Sim::new::<Grove>(RANDOM, 3, Identity::default()).map_err(text)?;
        inject(&sim, seed);
        Ok(sim)
    };
    let mut continuous = start()?;
    continuous.step(200);
    let expected = shape(&continuous);

    let mut saved = start()?;
    saved.step(50);
    let mut loaded = Sim::load::<Grove>(&saved.save()).map_err(text)?;
    // A load rebuilds derived state; a fault injected now reaches the same rebuild.
    inject(&loaded, seed);
    loaded.rebuild_derived();
    ensure!(
        shape(&loaded) == shape(&saved),
        "a loaded save has another hierarchy or pose"
    );
    loaded.step(150);
    ensure!(
        shape(&loaded) == expected,
        "a loaded save continues to another hierarchy or pose"
    );
    Ok(())
}

#[test]
fn a_save_keeps_the_hierarchy_and_its_poses_over_two_hundred_ticks() {
    kept_by_a_save(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rebuild_flat_after_a_load_is_refused() {
    refused(
        kept_by_a_save(Some(Seed::Hier(HierFault::RebuildFlat))),
        "a loaded save has another hierarchy or pose",
    );
}
