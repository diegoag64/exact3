//! The ramp: a garden of 2,000 to 50,000 plants, with each fruit placed in the world
//! and as a child of its plant, measured and printed as one table. A measurement,
//! not a check; run it in a release build with nothing else building:
//!
//! `RUSTFLAGS="--cfg exact_game_development" cargo test --release -p exact-game-plant-life --test ramp -- --ignored --nocapture`
//!
//! `RAMP_SIZES=2000,10000` chooses the sizes; `--test ramp backpack` measures a
//! large backpack alone.

#![cfg(any(debug_assertions, exact_game_development))]

use exact_game_core::{Checkpoint, PresentReport, Settings, Sim, Transform};
use exact_game_plant_life::balance::seconds;
use exact_game_plant_life::*;
use exact_game_render_core::Renderer;
use std::time::Instant;

fn us(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e6
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn garden(plants: u32, placement: Placement) -> Sim {
    let args = Args {
        placement,
        ..Args::default()
    };
    let mut sim = Sim::new::<PlantLife>(args, 1, IDENTITY).unwrap();
    sim.input(exact_game_core::development::event(
        sim.tick(),
        Development::DevFill(plants),
    ))
    .unwrap();
    sim.step(1);
    sim
}

/// A live tick and its present, `n` times: mean and worst microseconds.
fn live(sim: &mut Sim, n: u32) -> (f64, f64) {
    let settings = Settings::default();
    let (mut sum, mut worst) = (0.0, 0.0f64);
    for _ in 0..n {
        let t = Instant::now();
        sim.step(1);
        sim.present(&settings);
        let took = us(t);
        sum += took;
        worst = worst.max(took);
    }
    (sum / f64::from(n), worst)
}

fn census(sim: &Sim) -> Census {
    *sim.world().resource::<Census>()
}

fn processed(sim: &Sim) -> u64 {
    sim.world().resource::<Schedule>().processed
}

/// What one present and one sync did: microseconds, and look rows changed or added.
struct Read {
    present_us: f64,
    present: PresentReport,
    sync_us: f64,
    poses: u64,
    bytes: u64,
}

fn read(sim: &mut Sim, renderer: &mut Renderer, change: impl FnOnce(&mut Sim)) -> Read {
    change(sim);
    sim.step(1);
    let t = Instant::now();
    let present = sim.present(&Settings::default());
    let present_us = us(t);
    let before = renderer.counters();
    let t = Instant::now();
    renderer.sync(sim, &[]);
    let sync_us = us(t);
    let after = renderer.counters();
    Read {
        present_us,
        present,
        sync_us,
        poses: after.poses_written - before.poses_written,
        bytes: after.bytes_uploaded - before.bytes_uploaded,
    }
}

/// One plant in a hundred tended (its look changes) and nudged (its pose changes,
/// with its fruit's where they are its children).
fn every_hundredth(sim: &mut Sim, nudge: bool) {
    sim.edit(|w| {
        let mut chosen = Vec::new();
        let mut i = 0u32;
        w.query::<&Plant>().for_each_entity(|e, _| {
            if i.is_multiple_of(100) {
                chosen.push(e);
            }
            i += 1;
        });
        for e in chosen {
            if nudge {
                w.require_mut::<Transform>(e).0.translation.y += 0.01;
            } else {
                let fed = w.require::<Plant>(e).fed;
                w.require_mut::<Plant>(e).fed = !fed;
            }
        }
    });
}

fn shown(r: &Read) -> String {
    let p = &r.present;
    format!(
        "{:.0} µs, {} rows, {} scopes / {:.0} µs, {} poses, {} B",
        r.present_us,
        p.added + p.changed + p.removed,
        p.scopes_rerun + p.scopes_always,
        r.sync_us,
        r.poses,
        r.bytes
    )
}

fn row(plants: u32, placement: Placement) {
    let mut sim = garden(plants, placement);
    sim.step(seconds(5));
    // The hour, stepped from a growing garden: every stage and ripening in it.
    let (events, t) = (processed(&sim), Instant::now());
    sim.step(seconds(3600));
    let hour = ms(t) / 1e3;
    let events = processed(&sim) - events;
    // The same hour brought forward at once, as a garden closed for it is.
    let mut away = garden(plants, placement);
    away.step(seconds(5));
    let t = Instant::now();
    away.send(COMMAND, Command::Away(seconds(3600))).unwrap();
    away.step(1);
    let brought = ms(t) / 1e3;
    assert_eq!(
        census(&away),
        census(&sim),
        "brought forward and stepped agree"
    );
    drop(away);
    let entities = sim.world().len();
    let c = census(&sim);
    assert_eq!(c.ripe, c.fruit, "a mature garden, all its fruit ripe");
    sim.present(&Settings::default());
    let (tick_mean, tick_worst) = live(&mut sim, 600);
    let t = Instant::now();
    let save = sim.save();
    let save_ms = ms(t);
    let t = Instant::now();
    let loaded = Sim::load::<PlantLife>(&save).unwrap();
    let load_ms = ms(t);
    assert_eq!(loaded.hash(), sim.hash());
    drop(loaded);
    sim.hold_confirmation();
    let t = Instant::now();
    let checkpoint: Checkpoint = sim.checkpoint();
    let checkpoint_ms = ms(t);
    sim.step(seconds(10));
    let t = Instant::now();
    sim.restore(&checkpoint).unwrap();
    let restore_ms = ms(t);
    let mut renderer = Renderer::new(Default::default(), 1, 1);
    sim.present(&Settings::default());
    renderer.sync(&sim, &[]);
    let rest = read(&mut sim, &mut renderer, |_| {});
    let tended = read(&mut sim, &mut renderer, |sim| every_hundredth(sim, false));
    let nudged = read(&mut sim, &mut renderer, |sim| every_hundredth(sim, true));
    println!(
        "| {plants} | {placement:?} | {entities} | {tick_mean:.1} / {tick_worst:.0} | {hour:.2} | {:.2} | {events} | {brought:.3} | {} | {save_ms:.1} | {load_ms:.1} | {checkpoint_ms:.2} | {restore_ms:.2} | {} | {} | {} |",
        hour * 1e6 / seconds(3600) as f64,
        save.len(),
        shown(&rest),
        shown(&tended),
        shown(&nudged),
    );
}

fn sizes() -> Vec<u32> {
    std::env::var("RAMP_SIZES")
        .ok()
        .map(|s| s.split(',').map(|n| n.parse().unwrap()).collect())
        .unwrap_or(vec![2_000, 10_000, 21_100, 50_000])
}

#[test]
#[ignore = "a measurement, not a check"]
fn ramp() {
    println!("| plants | fruit | entities | live tick + present µs mean / worst | hour stepped s | µs a tick | events | hour brought forward s | save B | save ms | load ms | checkpoint ms | restore ms | at rest: present / sync | 1 in 100 tended: present / sync | 1 in 100 moved: present / sync |");
    println!("|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---|---|");
    for plants in sizes() {
        for placement in [Placement::World, Placement::Child] {
            row(plants, placement);
        }
    }
}

/// What a large backpack costs: harvesting a whole mature garden into it, the
/// present that declares every new row, one plant's harvest with it full, selling
/// it all, and eight hours brought forward.
fn economy(plants: u32) {
    let settings = Settings::default();
    let mut sim = garden(plants, Placement::World);
    sim.step(seconds(1200));
    sim.present(&settings);
    let ripe = census(&sim).ripe;
    let t = Instant::now();
    sim.send(COMMAND, Command::HarvestAll).unwrap();
    sim.step(1);
    let harvest = ms(t);
    let bag = sim.world().resource::<Farm>().bag;
    let t = Instant::now();
    let first = sim.present(&settings);
    let first_ms = ms(t);
    sim.step(seconds(300));
    sim.present(&settings);
    sim.send(COMMAND, Command::Hold(1)).unwrap();
    sim.step(1);
    sim.edit(|w| {
        let e = farm::gardener_entity(w);
        w.require_mut::<Transform>(e).0.translation.x = 2.0;
    });
    sim.step(1);
    sim.present(&settings);
    let t = Instant::now();
    sim.input(exact_game_core::InputEvent {
        at: sim.tick(),
        player: exact_game_core::Player(0),
        kind: exact_game_core::InputKind::Pressed("act".into()),
    })
    .unwrap();
    sim.step(1);
    let one_tick = us(t);
    let t = Instant::now();
    let one = sim.present(&settings);
    let one_us = us(t);
    let t = Instant::now();
    sim.send(COMMAND, Command::SellAll).unwrap();
    sim.step(1);
    let sell = ms(t);
    let t = Instant::now();
    let sold = sim.present(&settings);
    let sold_ms = ms(t);
    let (before, t) = (processed(&sim), Instant::now());
    sim.send(COMMAND, Command::Away(seconds(8 * 3600))).unwrap();
    sim.step(1);
    let away = ms(t);
    println!(
        "| {plants} | {ripe} | {bag} | {harvest:.1} | {first_ms:.1} ({} rows) | {one_tick:.0} + {one_us:.0} ({} rows) | {sell:.1} | {sold_ms:.1} ({} rows) | {away:.1} | {} |",
        first.added + first.changed,
        one.added + one.changed + one.removed,
        sold.removed,
        processed(&sim) - before,
    );
}

#[test]
#[ignore = "a measurement, not a check"]
fn backpack() {
    println!("| plants | ripe | backpack | harvest all ms | its present ms | one plant harvested, full backpack: tick + present µs | sell all ms | its present ms | 8 h brought forward ms | events |");
    println!("|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for plants in sizes() {
        economy(plants);
    }
}
