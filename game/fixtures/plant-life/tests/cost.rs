//! What work follows what changed, counted at two sizes eightfold apart against
//! bounds stated here before the run, each with a seeded piece that does more.
#![cfg(debug_assertions)]

mod support;

use exact_game_core::Settings;
use exact_game_plant_life::*;
use support::*;

/// A mature garden of `plants`, everything on the vine ripe, nothing due for a while,
/// with a backpack of about as many fruit; presented once.
fn mature(plants: u32, seeded: Seeded) -> Garden {
    let mut g = Garden::with(
        Args {
            seeded,
            ..Args::default()
        },
        3,
    );
    g.develop(Development::DevFill(plants));
    g.step(s(16 * 60));
    g.send(Command::HarvestAll);
    g.step(s(16 * 60));
    g.sim.present(&Settings::default());
    g
}

/// A tick at rest reads the gardener and the schedule's head and writes nothing.
const REST_ROWS_INSPECTED: u64 = 8;

fn rest(seeded: Seeded) -> Vec<(u64, u64)> {
    [500, 4_000]
        .into_iter()
        .map(|n| {
            let mut g = mature(n, seeded);
            g.step(1);
            g.sim.reset_counters();
            g.step(1);
            let c = g.sim.counters();
            (c.rows_inspected(), c.rows_written())
        })
        .collect()
}

#[test]
fn a_tick_at_rest_costs_nothing_per_plant() {
    let readings = rest(Seeded::None);
    println!("rows inspected and written by a tick at rest, at 500 and 4,000 plants: {readings:?}");
    for (inspected, written) in readings {
        assert!(
            inspected <= REST_ROWS_INSPECTED,
            "{inspected} rows inspected at rest"
        );
        assert_eq!(written, 0);
    }
}

#[test]
fn seeded_tick_that_visits_every_plant_is_refused() {
    let readings = rest(Seeded::VisitEveryPlant);
    println!("seeded: {readings:?}");
    assert!(
        readings
            .iter()
            .any(|&(inspected, _)| inspected > REST_ROWS_INSPECTED),
        "{readings:?}"
    );
}

/// A present after a tick at rest declares the clock alone.
const REST_LOOK_ROWS: u64 = 1;
/// A harvest of one plant's four fruit declares at most: four backpack rows, four
/// new fruit, the plant, the gardener's two looks, the status, the timers, a row a
/// seed for the shop, and the clock.
const HARVEST_LOOK_ROWS: u64 = 4 + 4 + 1 + 2 + 1 + 1 + 14 + 1;

fn present_rows(seeded: Seeded) -> Vec<(u64, u64)> {
    [500, 4_000]
        .into_iter()
        .map(|n| {
            let mut g = mature(n, seeded);
            g.step(1);
            g.sim.present(&Settings::default());
            g.sim.reset_counters();
            g.step(1);
            g.sim.present(&Settings::default());
            let rest = g.sim.counters().look_rows_written();
            // A strawberry two plots east: four ripe fruit.
            walk_ms(&mut g, hud::Dir::East, 500);
            g.sim.present(&Settings::default());
            g.sim.reset_counters();
            g.tap("act");
            g.sim.present(&Settings::default());
            (rest, g.sim.counters().look_rows_written())
        })
        .collect()
}

#[test]
fn a_present_declares_what_changed_however_large_the_garden_and_the_backpack() {
    let readings = present_rows(Seeded::None);
    println!("look rows at rest and for one harvest, at 500 and 4,000 plants: {readings:?}");
    for (rest, harvest) in readings {
        assert!(rest <= REST_LOOK_ROWS, "{rest} look rows at rest");
        assert!(
            harvest <= HARVEST_LOOK_ROWS,
            "{harvest} look rows for one plant's harvest"
        );
    }
}

#[test]
fn seeded_backpack_declared_every_present_is_refused() {
    let readings = present_rows(Seeded::PublishEveryRow);
    println!("seeded: {readings:?}");
    assert!(
        readings
            .iter()
            .any(|&(_, harvest)| harvest > HARVEST_LOOK_ROWS),
        "{readings:?}"
    );
}
