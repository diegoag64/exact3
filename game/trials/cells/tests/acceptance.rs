//! Checks 1 to 4 of LLP 1183.008.022, each run again with the seeds it refuses.

mod oracle;

use exact_game_cells_trial::{collapse, script, Bounds, Cell, Generator, Seed, World};
use oracle::Grid;

/// Sets a seed: a development build's alone, so a release run passes none.
fn sow(world: &mut World, seed: Option<Seed>) {
    #[cfg(debug_assertions)]
    if let Some(seed) = seed {
        world.seed(seed);
    }
    #[cfg(not(debug_assertions))]
    assert!(seed.is_none() && world.pass() == 0);
}

/// A closed pool, 64 cells across, its surface between 4 and 11 cells high.
fn pool() -> World {
    let mut world = World::new(Generator::flat(1, Bounds::new([-3, -2], [3, 2]))).unwrap();
    for x in -33..=32 {
        world.set([x, 0], Cell::STONE);
    }
    for y in 1..=16 {
        world.set([-33, y], Cell::STONE);
        world.set([32, y], Cell::STONE);
    }
    for x in -32_i32..32 {
        for y in 1..=4 + (x.wrapping_mul(5) & 7) {
            world.set([x, y], Cell::WATER);
        }
    }
    world
}

fn spread(world: &World) -> i32 {
    let heights: Vec<i32> = (-32..32)
        .map(|x| {
            (1..32)
                .rev()
                .find(|&y| world.get([x, y]).kind() == Cell::WATER.kind())
                .unwrap_or(0)
        })
        .collect();
    heights.iter().max().unwrap() - heights.iter().min().unwrap()
}

/// The passes the pool takes to leave `Awake`, refused past 512 or a surface
/// more than two cells from level.
fn rest_pool(seed: Option<Seed>) -> Result<(World, u32), String> {
    let mut world = pool();
    sow(&mut world, seed);
    for pass in 0..512 {
        if world.awake_chunks() == 0 {
            let spread = spread(&world);
            return (spread <= 2)
                .then_some((world, pass))
                .ok_or_else(|| format!("surface spread {spread} exceeds two cells"));
        }
        world.step();
    }
    Err(format!(
        "{} chunks remained awake after 512 passes",
        world.awake_chunks()
    ))
}

/// The chunks owning the blocks, of either parity, that hold a cell.
fn holders(c: [i32; 2]) -> [[i32; 2]; 2] {
    let chunk = |x: i32, y: i32| [x.div_euclid(16), y.div_euclid(16)];
    [
        chunk(c[0] & !1, c[1] & !1),
        chunk((c[0] - 1) | 1, (c[1] - 1) | 1),
    ]
}

#[test]
fn check_1_pool_rests_level_and_a_dig_wakes_only_change() {
    assert!(spread(&pool()) > 2, "the pool must start ragged");
    let (mut world, passes) = rest_pool(None).unwrap();
    eprintln!("one-byte cells: the pool rested in {passes} passes");
    let mut oracle = Grid::of(&world);
    let dug = [16, 0];
    world.set(dug, Cell::EMPTY);
    oracle.set(dug, Cell::EMPTY);
    let mut changing: Vec<[i32; 2]> = holders(dug).to_vec();
    let mut awake = Vec::new();
    for pass in 0..256 {
        awake.extend(world.awake_places());
        if world.awake_chunks() == 0 {
            eprintln!("the dig rested in {pass} passes");
            break;
        }
        let before = oracle.clone();
        world.step();
        oracle.step();
        assert_eq!(oracle.differs(&world), None, "differs at pass {pass}");
        changing.extend(oracle.changed(&before).into_iter().flat_map(holders));
    }
    assert_eq!(world.awake_chunks(), 0, "the dig did not rest");
    awake.sort_unstable();
    awake.dedup();
    changing.sort_unstable();
    changing.dedup();
    eprintln!("woken {awake:?}; the oracle's changing {changing:?}");
    assert!(awake.len() > 1, "the dig moved nothing");
    assert!(awake.iter().all(|place| changing.contains(place)));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_unbounded_spread_is_refused() {
    let refusal = rest_pool(Some(Seed::UnboundedSpread)).err().unwrap();
    eprintln!("refused: {refusal}");
    assert!(refusal.contains("remained awake"), "{refusal}");
}

fn compare(world: &World, grid: &Grid, what: &str, tick: u32) -> Result<(), String> {
    match grid.differs(world) {
        None => Ok(()),
        Some(cell) => Err(format!(
            "{what} differs from the oracle at tick {tick}, cell {cell:?}"
        )),
    }
}

/// Check 2: the collapse against the oracle at every tick, with a three-tick
/// rollback at tick 40, and a loaded and a forked world from tick 60 stepped on
/// beside it for 64 ticks.
fn check_2(seed: Option<Seed>, reverse: bool) -> Result<u64, String> {
    let mut world = collapse();
    sow(&mut world, seed);
    if reverse {
        #[cfg(debug_assertions)]
        world.visit_in_reverse();
    }
    let mut oracle = Grid::of(&world);
    let mut ahead = None;
    let mut followers: Vec<(&str, World)> = Vec::new();
    for tick in 0..600 {
        script(tick, &mut |c, v| world.set(c, v));
        script(tick, &mut |c, v| oracle.set(c, v));
        if tick == 9 && seed.is_none() {
            for place in [[1, 1], [2, 1], [1, 2]] {
                assert!(world.awake_places().contains(&place), "{place:?} asleep");
            }
        }
        if tick == 40 {
            let held = world.checkpoint();
            for _ in 0..3 {
                world.step();
            }
            ahead = Some(Grid::of(&world));
            world.restore(&held);
        }
        if tick == 60 {
            let loaded = World::load(&world.save()).map_err(|e| format!("load: {e:?}"))?;
            followers.push(("a world loaded at tick 60", loaded));
            followers.push(("a fork at tick 60", World::fork(&world.checkpoint())));
        }
        world.step();
        oracle.step();
        compare(&world, &oracle, "the sleeping world", tick)?;
        if tick == 42 {
            compare(&world, ahead.as_ref().unwrap(), "the rollback", tick)?;
        }
        for (what, follower) in &mut followers {
            if tick < 124 {
                follower.step();
                compare(follower, &oracle, what, tick)?;
            }
        }
    }
    Ok(world.digest())
}

#[test]
fn check_2_sleeping_matches_the_oracle_load_fork_and_rollback() {
    let digest = check_2(None, false).unwrap();
    eprintln!("600-tick digest {digest:#018x}");
}

#[cfg(debug_assertions)]
#[test]
fn owners_visited_forward_and_in_reverse_give_equal_worlds() {
    assert_eq!(check_2(None, true).unwrap(), check_2(None, false).unwrap());
}

#[cfg(debug_assertions)]
fn refused(seed: Seed) -> String {
    let refusal = check_2(Some(seed), false).unwrap_err();
    eprintln!("{seed:?} refused: {refusal}");
    refusal
}

#[cfg(debug_assertions)]
#[test]
fn seeded_sleeps_when_unchanged_is_refused() {
    refused(Seed::SleepsWhenUnchanged);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_scans_in_place_is_refused() {
    refused(Seed::ScansInPlace);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_shared_stream_is_refused_by_the_oracle_and_by_the_visiting_order() {
    refused(Seed::SharedStream);
    let order = |reverse| {
        let mut world = collapse();
        world.seed(Seed::SharedStream);
        if reverse {
            world.visit_in_reverse();
        }
        for tick in 0..200 {
            script(tick, &mut |c, v| world.set(c, v));
            world.step();
        }
        world.digest()
    };
    assert_ne!(
        order(false),
        order(true),
        "one stream gave one world in either order"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_wake_skips_corner_is_refused() {
    refused(Seed::WakeSkipsCorner);
}

/// Rows in insertion order: `chunks` chunks, each with a stone at its corner,
/// but for eight rows on one page that is not the last, each holding one smoke
/// cell that clears at the next pass, back to the generator's chunk.
#[cfg(debug_assertions)]
fn resident(chunks: i32) -> World {
    let mut world =
        World::new(Generator::flat(9, Bounds::new([0, 0], [128, chunks / 128]))).unwrap();
    let late = chunks - 72..chunks - 64;
    for n in 0..chunks {
        let corner = [(n % 128) * 16, (n / 128) * 16];
        if late.contains(&n) {
            world.set([corner[0] + 5, corner[1] + 5], Cell(0x63));
        } else {
            world.set(corner, Cell::STONE);
        }
    }
    world.set_awake_chunks(&late.map(|n| [n % 128, n / 128]).collect::<Vec<_>>());
    world
}

#[cfg(debug_assertions)]
fn cost(chunks: i32, seed: Option<Seed>) -> exact_game_cells_trial::Work {
    let mut world = resident(chunks);
    sow(&mut world, seed);
    let rows = world.committed_rows();
    let _held = world.checkpoint();
    world.step();
    assert_eq!(
        world.saved_rows(),
        chunks as usize - 8,
        "the smoke did not clear"
    );
    let work = world.work();
    eprintln!(
        "{chunks} chunks, {seed:?}: {work:?}, rows {rows} -> {}",
        world.committed_rows()
    );
    work
}

/// The law: 64 blocks an awake chunk; one page copied for the one page holding
/// the changed chunks, none of `Awake` (no entry changes) and no directory node.
#[cfg(debug_assertions)]
fn within_law(work: exact_game_cells_trial::Work) -> bool {
    work.blocks_visited == 8 * 64
        && work.content_pages == 1
        && work.awake_pages == 0
        && work.directory_pages == 0
}

#[cfg(debug_assertions)]
#[test]
fn check_3_work_follows_eight_awake_chunks_not_resident_chunks() {
    let (small, large) = (cost(1_024, None), cost(8_192, None));
    assert_eq!(small, large);
    assert!(within_law(small), "{small:?}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_steps_sleepers_is_refused() {
    let (small, large) = (
        cost(1_024, Some(Seed::StepsSleepers)),
        cost(8_192, Some(Seed::StepsSleepers)),
    );
    assert!(small != large && !within_law(small));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_removal_moves_a_row_is_refused() {
    let (small, large) = (
        cost(1_024, Some(Seed::RemovalMovesARow)),
        cost(8_192, Some(Seed::RemovalMovesARow)),
    );
    assert!(!within_law(small) && !within_law(large));
}

/// Check 4: the content save at each pass while the smoke's chunks are awake.
fn smoke(seed: Option<Seed>) -> Result<u32, String> {
    let mut world = World::new(Generator::flat(5, Bounds::new([-1, 0], [2, 3]))).unwrap();
    sow(&mut world, seed);
    let before = world.content_save();
    world.set([1, 1], Cell::SMOKE);
    world.set([17, 14], Cell::SMOKE);
    for pass in 0..20 {
        world.step();
        let cleared =
            (0..48).all(|x| (0..48).all(|y| world.get([x, y]).kind() != Cell::SMOKE.kind()));
        if cleared && world.awake_chunks() != 0 {
            return (world.content_save() == before)
                .then_some(pass)
                .ok_or_else(|| "generated content remained in the save".into());
        }
    }
    Err("smoke did not clear while its chunks were awake".into())
}

#[test]
fn check_4_cleared_smoke_leaves_the_save_as_it_was_while_awake() {
    let pass = smoke(None).unwrap();
    eprintln!("smoke cleared at pass {pass}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_keeps_generated_is_refused() {
    assert!(smoke(Some(Seed::KeepsGenerated))
        .unwrap_err()
        .contains("remained"));
}
