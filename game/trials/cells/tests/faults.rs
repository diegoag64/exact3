//! The three faults of the first pass, each a check first seen to fail.

use exact_game_cells_trial::{Bounds, Cell, Generator, World};

fn cells(world: &World, bounds: Bounds) -> Vec<Cell> {
    let mut out = Vec::new();
    for y in bounds.min[1] * 16..bounds.max[1] * 16 {
        for x in bounds.min[0] * 16..bounds.max[0] * 16 {
            out.push(world.get([x, y]));
        }
    }
    out
}

/// Water still spreading on a floor: a sideways move draws a roll every pass.
fn moving_water() -> (World, Bounds) {
    let bounds = Bounds::new([0, 0], [3, 2]);
    let mut world = World::new(Generator::flat(0x5eed, bounds)).unwrap();
    for x in 0..48 {
        world.set([x, 0], Cell::STONE);
    }
    for x in 20..28 {
        for y in 1..14 {
            world.set([x, y], Cell::WATER);
        }
    }
    (world, bounds)
}

#[test]
fn a_save_holds_the_whole_pass() {
    for at in [1, 2, 3, 7] {
        let (mut world, bounds) = moving_water();
        for _ in 0..at {
            world.step();
        }
        let mut loaded = World::load(&world.save()).unwrap();
        for tick in 0..64 {
            world.step();
            loaded.step();
            assert!(
                cells(&world, bounds) == cells(&loaded, bounds),
                "loaded at pass {at}: cells differ {tick} ticks on"
            );
        }
    }
}

#[test]
fn odd_passes_reach_the_lower_and_left_edges() {
    let bounds = Bounds::new([0, 0], [1, 1]);
    let mut world = World::new(Generator::flat(1, bounds)).unwrap();
    world.set([0, 2], Cell::SAND);
    for _ in 0..8 {
        world.step();
    }
    assert_eq!(world.get([0, 0]), Cell::SAND, "sand hangs at the left edge");
}

#[test]
fn a_restore_keeps_only_its_own_generators_cache() {
    let bounds = Bounds::new([-1, -1], [2, 2]);
    let smoke = World::new(Generator::smoke(4, bounds)).unwrap();
    let mut held = smoke.clone();
    let checkpoint = held.checkpoint();
    let mut flat = World::new(Generator::flat(4, bounds)).unwrap();
    assert_eq!(flat.get([1, 0]), Cell::EMPTY);
    flat.restore(&checkpoint);
    assert_eq!(
        flat.get([1, 0]),
        smoke.get([1, 0]),
        "a restore read another generator's cells"
    );
    let mut kept = World::new(Generator::flat(4, bounds)).unwrap();
    let own = kept.checkpoint();
    kept.get([1, 0]);
    let cached = kept.cache_entries();
    kept.restore(&own);
    assert_eq!(
        kept.cache_entries(),
        cached,
        "a restore dropped its own cache"
    );
}

#[test]
fn every_cell_is_in_exactly_one_block_of_a_pass() {
    for bounds in [Bounds::new([0, 0], [1, 1]), Bounds::new([-3, -2], [2, 4])] {
        for pass in [0, 1] {
            let (x0, y0) = (bounds.min[0] * 16, bounds.min[1] * 16);
            let (w, h) = (
                (bounds.max[0] - bounds.min[0]) * 16,
                (bounds.max[1] - bounds.min[1]) * 16,
            );
            let mut held = vec![0u8; (w * h) as usize];
            for ll in exact_game_cells_trial::pass_blocks(bounds, pass) {
                for c in [
                    ll,
                    [ll[0] + 1, ll[1]],
                    [ll[0], ll[1] + 1],
                    [ll[0] + 1, ll[1] + 1],
                ] {
                    let (x, y) = (c[0] - x0, c[1] - y0);
                    if (0..w).contains(&x) && (0..h).contains(&y) {
                        held[(y * w + x) as usize] += 1;
                    }
                }
            }
            assert!(held.iter().all(|&n| n == 1), "{bounds:?} pass {pass}");
        }
    }
}

#[test]
fn the_difference_leaves_out_write_backs_and_compacted_rows() {
    let bounds = Bounds::new([0, 0], [2, 2]);
    let mut world = World::new(Generator::flat(3, bounds)).unwrap();
    world.set([20, 20], Cell::STONE);
    let held = world.checkpoint();
    let before = World::fork(&held);
    world.set([3, 3], Cell::SAND);
    world.set([3, 3], Cell::EMPTY);
    let mut seen = Vec::new();
    world
        .cells()
        .changes(before.cells(), |place| seen.push(place));
    assert!(seen.is_empty(), "a write-back is a difference: {seen:?}");
    assert_eq!(world.committed_rows(), 2, "a write-back kept its row");
    let loaded = World::load(&world.save()).unwrap();
    assert_eq!(
        loaded.committed_rows(),
        1,
        "a load makes only the differing rows"
    );
    loaded
        .cells()
        .changes(world.cells(), |place| seen.push(place));
    assert!(seen.is_empty(), "a compacted row is a difference: {seen:?}");
    world.set([4, 20], Cell::WATER);
    world
        .cells()
        .changes(before.cells(), |place| seen.push(place));
    assert_eq!(seen, vec![[0, 1]]);
}

#[test]
fn unknown_generator_versions_are_refused() {
    let world = World::new(Generator::flat(7, Bounds::new([-2, -2], [2, 2]))).unwrap();
    let mut save = world.save();
    save[13] = 2;
    assert_eq!(
        World::load(&save).err(),
        Some(exact_game_cells_trial::LoadError::GeneratorVersion)
    );
}
