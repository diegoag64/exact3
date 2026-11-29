//! The game's rules, each through the path a player or a HUD takes: inputs and
//! commands in, notes, looks and saved state out.

mod support;

use exact_game_core::math::Vec3;
use exact_game_core::Sim;
#[exact_game_core::development_only]
use exact_game_core::{Settings, WorldPose};
use exact_game_plant_life::balance::{self, value, CHILLED, CROPS, GOLD, RAINBOW, WET};
use exact_game_plant_life::hud::{Dir, Hint, Planting, Prompt, Tended};
use exact_game_plant_life::*;
use support::*;

fn held(g: &mut Garden, kind: u8, seeds: u32) {
    g.edit(|w| {
        let mut farm = w.resource_mut::<Farm>();
        farm.seeds[kind as usize] = seeds;
        farm.held = Some(kind);
    });
}

fn coins(g: &mut Garden, coins: u64) {
    g.edit(|w| w.resource_mut::<Farm>().coins = coins);
}

#[test]
fn plant_grow_harvest_sell() {
    let mut g = Garden::new(7);
    assert_eq!(g.farm().coins, 20);
    g.tap("act");
    assert_eq!(g.census().plants, 1);
    assert_eq!(g.farm().seeds[0], 0);
    assert!(matches!(
        hud(&mut g).prompt,
        Prompt::Growing { kind: 0, .. }
    ));
    g.tap("act");
    assert_eq!(g.last(), What::NothingRipe);
    assert!(g.bag().is_empty());
    g.step(s(20));
    assert_eq!(g.census().ripe, 1);
    assert_eq!(hud(&mut g).prompt, Prompt::Harvest { kind: 0, count: 1 });
    g.tap("act");
    let bag = g.bag();
    assert_eq!(bag.len(), 1);
    assert_eq!(g.census().plants, 0, "a carrot is a single harvest");
    assert_eq!(g.plant_at([0, 0]), None);
    let worth = bag[0].1.value();
    g.send(Command::SellAll);
    assert_eq!(g.farm().coins, 20 + worth);
    assert_eq!(status(&mut g).bag, 0);
}

#[test]
fn buy_from_the_shop_and_regrow() {
    let mut g = Garden::new(7);
    g.edit(|w| w.resource_mut::<Shop>().stock[1] = 1);
    g.send(Command::Buy(0));
    assert_eq!(g.farm().coins, 10);
    assert_eq!(g.farm().seeds[0], 2);
    g.send(Command::Buy(1));
    let last = *g.notes.last().unwrap();
    assert_eq!((last.what, last.coins), (What::Costs, 50));
    coins(&mut g, 1000);
    g.send(Command::Buy(1));
    assert_eq!(g.farm().seeds[1], 1);
    g.send(Command::Hold(1));
    assert_eq!(g.farm().held, Some(1));
    g.tap("act");
    g.step(s(40 + 30) + 6);
    assert_eq!(g.census().ripe, 4, "four slots ripen together");
    g.tap("act");
    assert_eq!(g.bag().len(), 4);
    let c = g.census();
    assert_eq!(
        (c.plants, c.fruit, c.ripe),
        (1, 4, 0),
        "a regrowing crop sets new fruit"
    );
    g.step(s(30) + 3);
    assert_eq!(g.census().ripe, 4);
}

#[test]
fn shop_restocks_every_five_minutes() {
    let mut g = Garden::new(3);
    assert_eq!(g.r().resource::<Shop>().restocks, 1);
    let timers = instance::<Timers>(&mut g);
    assert_eq!(timers.restock_at, s(300));
    g.step(s(60) + 3);
    assert_eq!(instance::<Timers>(&mut g).restock_at - g.now(), s(240) - 3);
    g.step(s(240));
    assert_eq!(g.r().resource::<Shop>().restocks, 2);
    assert!(
        g.r().resource::<Shop>().stock[0] > 0,
        "carrots always appear"
    );
}

#[exact_game_core::development_only]
fn grown(seed: u64, plants: u32, minutes: u64) -> (Vec<u8>, u64) {
    let mut g = Garden::new(seed);
    g.develop(Development::DevFill(plants));
    g.step(s(minutes * 60));
    (garden_digest(&g), g.hash())
}

#[exact_game_core::development_only]
#[test]
fn same_seed_same_mutations_other_seed_other_mutations() {
    let (a, ha) = grown(11, 400, 15);
    let (b, hb) = grown(11, 400, 15);
    let (c, _) = grown(12, 400, 15);
    assert_eq!((a, ha), (b, hb));
    let mut g = Garden::new(11);
    g.develop(Development::DevFill(400));
    g.step(s(15 * 60));
    assert!(
        g.census().mutated > 0,
        "fifteen minutes of 400 plants mutates something"
    );
    assert_ne!(garden_digest(&g), c);
}

/// Being closed for a span and playing through it make the same garden: the same
/// events in the same order, drawing the same chance.
#[exact_game_core::development_only]
fn away_and_played(seeded: Seeded) -> (Garden, Garden) {
    let args = Args {
        seeded,
        ..Args::default()
    };
    let start = |g: &mut Garden| {
        g.develop(Development::DevFill(300));
        g.edit(|w| w.resource_mut::<Farm>().food = 1);
        g.tap("water");
        g.tap("feed");
    };
    let mut live = Garden::with(args, 5);
    let mut away = Garden::with(args, 5);
    start(&mut live);
    start(&mut away);
    let span = s(20 * 60);
    live.step(span + 1);
    away.send(Command::Away(span));
    (live, away)
}

/// The garden's digest leaves out the clock, the transforms, the rules and the
/// gardener; each is checked here apart.
#[exact_game_core::development_only]
#[test]
fn away_is_the_same_as_playing_through() {
    let (mut live, mut away) = away_and_played(Seeded::None);
    assert_eq!(live.now(), away.now());
    assert_eq!(garden_digest(&live), garden_digest(&away));
    assert!(placed(&live) == placed(&away), "everything stands alike");
    let note = *away.notes.last().unwrap();
    assert_eq!(note.what, What::Away);
    assert!(note.coins > 1000, "the span ran its events: {}", note.coins);
    live.step(s(60));
    away.step(s(60));
    assert_eq!(
        garden_digest(&live),
        garden_digest(&away),
        "and they go on alike"
    );
    assert!(
        gardener_and_seed(&live) == gardener_and_seed(&away),
        "the gardener, whose gesture ends on the world's tick, is alike once it has"
    );
}

#[exact_game_core::development_only]
#[test]
fn seeded_away_by_world_tick_is_refused() {
    let (live, away) = away_and_played(Seeded::AwayByWorldTick);
    assert_ne!(garden_digest(&live), garden_digest(&away));
}

#[exact_game_core::development_only]
#[test]
fn seeded_away_that_drops_events_is_refused() {
    let (live, away) = away_and_played(Seeded::AwayDropsEvents);
    assert_ne!(garden_digest(&live), garden_digest(&away));
}

fn watering_once(seeded: Seeded) {
    for delay in [3, 147, 153, 447, 570] {
        let mut g = Garden::with(
            Args {
                seeded,
                ..Args::default()
            },
            7,
        );
        g.tap("act");
        g.step(delay);
        let e = g.plant_at([0, 0]).unwrap();
        let before = g.plant(e);
        let old = before.planted + before.grow;
        let at = g.now();
        g.tap("water");
        let p = g.plant(e);
        assert!(p.watered && p.stage >= before.stage);
        let expected = at + (old - at) * 3 / 4;
        assert!(
            (p.planted + p.grow).abs_diff(expected) <= 1,
            "{} against {expected}",
            p.planted + p.grow
        );
        assert_eq!(g.farm().water, 2);
        g.tap("water");
        assert_eq!(g.farm().water, 2, "no repeat dose");
        assert_eq!(hud(&mut g).care.plot, Some(([0, 0], Tended::Watered)));
        let mut back = g.reloaded();
        g.step(s(80));
        back.step(s(80));
        assert_eq!(g.sim.save(), back.sim.save());
        assert_eq!(g.plant(e).stage, garden::MATURE);
        let c = g.census();
        assert_eq!(
            (c.plants, c.fruit, c.ripe),
            (1, 1, 1),
            "the obsolete deadline bore nothing"
        );
    }
}

#[test]
fn watering_once_preserves_progress_and_old_events_cannot_regrow_the_plant() {
    watering_once(Seeded::None);
}

#[test]
#[should_panic(expected = "no repeat dose")]
fn seeded_watering_twice_is_refused() {
    watering_once(Seeded::WaterTwice);
}

#[test]
#[should_panic]
fn seeded_obsolete_stage_events_are_refused() {
    watering_once(Seeded::ObsoleteGrows);
}

fn follow_barrel(g: &mut Garden) {
    for _ in 0..20 {
        let care = hud(g).care;
        if care.at_barrel {
            return;
        }
        walk_ms(g, care.barrel.dir, 200);
    }
    panic!("the barrel's way did not reach it");
}

#[test]
fn watering_fruit_resets_after_harvest_and_refilling_requires_the_barrel() {
    let mut g = Garden::new(7);
    held(&mut g, 1, 1);
    g.tap("act");
    g.tap("water");
    g.step(s(30) + 3);
    let plant = g.plant_at([0, 0]).unwrap();
    assert_eq!(g.plant(plant).stage, garden::MATURE);
    assert_eq!(g.census().ripe, 0);
    let old = g.fruits()[0].1.ripe_at;
    g.tap("water");
    assert_eq!(g.farm().water, 1);
    assert!(g
        .fruits()
        .iter()
        .all(|(_, f)| !f.ripe && f.ripe_at < old && f.watered));
    g.tap("water");
    assert_eq!(g.farm().water, 1);
    g.step(s(22) + 15);
    assert_eq!(
        g.census().ripe,
        4,
        "watered fruit ripens before its first deadline"
    );
    g.tap("act");
    g.tap("water");
    assert_eq!(g.farm().water, 0, "new regrowth takes a dose");
    g.tap("water");
    assert_eq!(g.last(), What::CanEmpty);
    walk_ms(&mut g, Dir::East, 1000);
    g.tap("refill");
    assert_eq!(g.farm().water, 0, "no refill away from the barrel");
    assert_eq!(g.notes.last().unwrap().way.map(|w| w.dir), Some(Dir::West));
    follow_barrel(&mut g);
    g.tap("refill");
    assert_eq!(g.farm().water, 3);
    g.step(s(60));
    let c = g.census();
    assert_eq!((c.plants, c.fruit, c.ripe), (1, 4, 4));
}

#[test]
fn refill_availability_updates_at_the_range_boundary_within_one_plot_and_second() {
    let mut g = Garden::new(7);
    g.tap("act");
    g.tap("water");
    g.set_position(Vec3::new(0.6, 0.0, 0.0));
    g.step(1);
    assert!(!hud(&mut g).care.refill_ready);
    let plot = hud(&mut g).care.plot;
    g.set_position(Vec3::new(0.4, 0.0, 0.0));
    g.step(1);
    let care = hud(&mut g).care;
    assert_eq!(care.plot, plot);
    assert!(g.now() < s(1));
    assert!(care.refill_ready);
}

#[test]
fn a_garden_closed_an_hour_grows_by_that_hour() {
    let mut g = Garden::new(9);
    g.tap("act");
    g.step(s(2));
    assert_eq!(g.census().ripe, 0);
    let mut later = g.reloaded();
    later.send(Command::Away(s(3600)));
    assert_eq!(later.r().resource::<GardenClock>().away, s(3600));
    assert_eq!(later.census().ripe, 1);
    let note = *later.notes.last().unwrap();
    assert_eq!(
        (note.what, note.count, note.bonus),
        (What::Away, s(3600), 1)
    );
    later.step(s(1));
    assert_eq!(
        later.r().resource::<GardenClock>().away,
        s(3600),
        "told once, brought forward once"
    );
}

#[exact_game_core::development_only]
#[test]
fn save_restore_a_big_garden() {
    let mut g = Garden::new(1);
    g.develop(Development::DevFill(2000));
    g.step(s(5 * 60));
    let mut back = g.reloaded();
    assert_eq!(back.hash(), g.hash());
    g.step(s(60));
    back.step(s(60));
    assert_eq!(back.hash(), g.hash());
    assert_eq!(back.sim.save(), g.sim.save());
}

#[exact_game_core::development_only]
#[test]
fn harvest_all_and_sell_all_at_scale() {
    let mut g = Garden::new(2);
    g.develop(Development::DevFill(1000));
    g.step(s(16 * 60));
    let ripe = g.census().ripe;
    assert!(ripe > 1000, "{ripe}");
    g.send(Command::HarvestAll);
    let bag = g.bag().len() as u32;
    assert!(bag >= ripe, "{bag} at least {ripe}");
    assert_eq!(status(&mut g).bag, bag);
    let before = g.farm().coins;
    g.send(Command::SellAll);
    assert!(g.farm().coins > before + 10_000);
    let mut plants = 0;
    g.r().query::<&Plant>().for_each(|_| plants += 1);
    assert_eq!(plants, g.census().plants);
    assert_eq!(g.fruits().len() as u32, g.census().fruit);
}

#[test]
fn expand_costs_and_grows() {
    let mut g = Garden::new(7);
    g.send(Command::Expand);
    assert_eq!(g.r().resource::<Plots>().size, 6);
    assert_eq!(g.last(), What::ExpandCosts);
    coins(&mut g, 1_000_000);
    g.send(Command::Expand);
    assert_eq!(g.r().resource::<Plots>().size, 8);
    assert_eq!(g.farm().coins, 1_000_000 - 6 * 6 * 6 * 25);
}

#[test]
fn two_commands_in_one_tick_both_apply() {
    let mut g = Garden::new(7);
    g.sim.send(COMMAND, Command::Buy(0)).unwrap();
    g.sim.send(COMMAND, Command::Buy(0)).unwrap();
    g.step(1);
    assert_eq!(g.farm().seeds[0], 3);
}

#[exact_game_core::development_only]
#[test]
fn schedule_stays_bounded() {
    let mut g = Garden::new(4);
    g.develop(Development::DevFill(500));
    g.step(s(60 * 60));
    // Ripe fruit waits on the vine, so nothing is due for it: the queue holds
    // unripe fruit, growing plants, the shop and the weather.
    let queued = g.r().resource::<Schedule>().queue.len() as u32;
    let c = g.census();
    assert!(queued <= c.fruit - c.ripe + c.plants + 2, "{queued}");
    assert_eq!(CROPS.len(), 14);
}

fn market(seeded: Seeded) {
    let mut g = Garden::with(
        Args {
            seeded,
            ..Args::default()
        },
        7,
    );
    g.send(Command::Deliver);
    assert_eq!(
        (g.farm().coins, g.farm().orders, g.last()),
        (20, 0, What::Bring)
    );
    stash(&mut g, &[(2, 0.18, 0, false), (0, 0.5, 0, true)]);
    let worth = value(0, 0.5, 0);
    g.edit(|w| w.resource_mut::<Shop>().stock[1] = 0);
    let mut back = g.reloaded();
    g.send(Command::Deliver);
    assert_eq!(g.farm().coins, 20 + worth + 30);
    assert_eq!(g.farm().orders, 1);
    assert_eq!(
        g.r().resource::<Shop>().stock[1],
        1,
        "the next request's seed is offered"
    );
    let bag = g.bag();
    assert_eq!((bag.len(), bag[0].1.kind), (1, 2), "unrelated fruit stays");
    assert_eq!(status(&mut g).order, Some((1, 4, 400)));
    g.send(Command::Deliver);
    assert_eq!(g.farm().coins, 20 + worth + 30);
    back.send(Command::Deliver);
    back.send(Command::Deliver);
    assert_eq!(back.sim.save(), g.sim.save());
    send_raw(&mut g, vec![0xff, 0xff]);
    assert_eq!(
        g.bag().len(),
        1,
        "a command that does not read sells nothing"
    );
    assert_eq!(g.last(), What::Unreadable);
    assert_eq!(g.farm().coins, 20 + worth + 30);
}

#[test]
fn market_delivers_the_requested_fruit_once_and_preserves_its_full_value() {
    market(Seeded::None);
}

#[test]
#[should_panic(expected = "sells nothing")]
fn seeded_unreadable_command_that_sells_all_is_refused() {
    market(Seeded::SellAllOnUnreadable);
}

#[test]
fn active_market_crop_is_available_after_every_restock() {
    let mut g = Garden::new(7);
    g.edit(|w| w.resource_mut::<Farm>().orders = 3);
    for _ in 0..12 {
        g.step(s(300) + 3);
        assert!(g.r().resource::<Shop>().stock[3] > 0);
    }
    assert_eq!(g.farm().coins, 20);
    assert_eq!(g.farm().seeds[3], 0, "no seed is given");
}

#[test]
fn order_guidance_tracks_equipped_seed_and_movement_between_empty_tiles() {
    let mut g = Garden::new(7);
    g.edit(|w| {
        let mut farm = w.resource_mut::<Farm>();
        farm.orders = 2;
        farm.seeds[0] = 2;
        farm.seeds[2] = 1;
    });
    g.tap("act");
    assert_eq!(hud(&mut g).hint, Hint::HoldSeed { kind: 2 });
    g.send(Command::Hold(2));
    assert_eq!(hud(&mut g).hint, Hint::Move { kind: 2, other: 0 });
    walk_ms(&mut g, Dir::East, 500);
    assert_eq!(hud(&mut g).care.plot, Some(([1, 0], Tended::Empty)));
    assert_eq!(hud(&mut g).hint, Hint::PlantHere { kind: 2 });
    let mut back = g.reloaded();
    for sim in [&mut g, &mut back] {
        walk_ms(sim, Dir::East, 400);
        assert_eq!(hud(sim).care.plot, Some(([2, 0], Tended::Empty)));
        sim.tap("act");
        let shown = hud(sim);
        assert_eq!(
            (shown.care.plot.unwrap().0, shown.care.crop),
            ([2, 0], Some(2))
        );
        assert_eq!(shown.hint, Hint::WaitHere { kind: 2 });
    }
    assert_eq!(
        g.sim.save(),
        back.sim.save(),
        "guided planting goes on alike after a load"
    );
}

fn walk_off_north(g: &mut Garden) {
    walk_ms(g, Dir::East, 500);
    walk_ms(g, Dir::North, 4000);
}

#[test]
fn a_lost_player_can_follow_the_public_prompt_after_restore() {
    let mut g = Garden::new(7);
    walk_off_north(&mut g);
    assert_eq!(g.position().z, -12.0);
    assert_eq!(hud(&mut g).care.plot, None);
    assert!(matches!(hud(&mut g).prompt, Prompt::Return { way } if way.dir == Dir::South));
    g.tap("act");
    assert_eq!((g.farm().seeds[0], g.census().plants), (1, 0));
    let mut back = g.reloaded();
    for sim in [&mut g, &mut back] {
        walk_ms(sim, Dir::South, 500);
        assert_eq!(hud(sim).care.plot, Some(([1, 5], Tended::Empty)));
        assert_eq!(hud(sim).prompt, Prompt::Plant { kind: 0, count: 1 });
        sim.tap("act");
        assert_eq!(sim.census().plants, 1);
    }
    assert_eq!(g.sim.save(), back.sim.save());
}

#[test]
fn return_guidance_reaches_the_garden_from_every_edge_and_corner() {
    for size in [balance::START_SIZE, 16] {
        for (x, z) in [
            (-1., 0.),
            (1., 0.),
            (0., -1.),
            (0., 1.),
            (-1., -1.),
            (-1., 1.),
            (1., -1.),
            (1., 1.),
        ] {
            let mut g = Garden::new(7);
            g.edit(|w| farm::resize(w, size));
            let edge = f32::from(size) * 2.0;
            g.set_position(Vec3::new(x * edge, 0.0, z * edge));
            g.step(1);
            for _ in 0..40 {
                match hud(&mut g).prompt {
                    Prompt::Return { way } => walk_ms(&mut g, way.dir, 500),
                    _ => break,
                }
            }
            assert!(
                hud(&mut g).care.plot.is_some(),
                "lost at {:?}, size {size}",
                g.position()
            );
            assert_eq!((g.farm().coins, g.farm().seeds[0]), (20, 1));
        }
    }
}

fn follow_empty_plot(g: &mut Garden) {
    for _ in 0..80 {
        let shown = hud(g);
        if matches!(shown.prompt, Prompt::Plant { .. }) {
            return;
        }
        let Planting::Empty { way, .. } = shown.planting else {
            panic!("no way to an empty plot: {shown:?}");
        };
        walk_ms(g, way.dir, 500);
    }
    panic!("the way to an empty plot did not reach one");
}

#[test]
fn an_occupied_north_row_guides_planting_after_restore() {
    let mut g = Garden::new(7);
    walk_off_north(&mut g);
    walk_ms(&mut g, Dir::South, 500);
    g.tap("act");
    g.send(Command::Buy(0));
    assert!(
        matches!(hud(&mut g).planting, Planting::Empty { .. }),
        "an occupied plot shows where to plant"
    );
    assert!(matches!(hud(&mut g).prompt, Prompt::Growing { .. }));
    let mut back = g.reloaded();
    for sim in [&mut g, &mut back] {
        follow_empty_plot(sim);
        assert_eq!(hud(sim).planting, Planting::Quiet);
        sim.tap("act");
        assert_eq!((sim.census().plants, sim.farm().seeds[0]), (2, 0));
        assert_eq!(hud(sim).planting, Planting::Quiet);
    }
    assert_eq!(g.sim.save(), back.sim.save());
}

#[exact_game_core::development_only]
#[test]
fn planting_guidance_updates_when_harvesting_or_expanding_a_full_garden() {
    let mut g = Garden::new(7);
    g.develop(Development::DevFill(36));
    assert_eq!(hud(&mut g).planting, Planting::Full);
    g.step(s(20) + 3);
    g.tap("act");
    assert_eq!(hud(&mut g).planting, Planting::Quiet);
    g.set_position(Vec3::new(10.0, 0.0, -10.0));
    g.step(s(1));
    follow_empty_plot(&mut g);
    g.tap("act");
    g.send(Command::Buy(0));
    assert_eq!(hud(&mut g).planting, Planting::Full);
    g.edit(|w| farm::resize(w, 8));
    g.step(s(1));
    follow_empty_plot(&mut g);
    g.tap("act");
    assert_eq!(g.census().plants, 37);
}

#[test]
fn plot_outline_tracks_growth_harvest_movement_and_restore() {
    let mut g = Garden::new(7);
    let tended = |g: &mut Garden| hud(g).care.plot.map(|(_, t)| t);
    assert_eq!(tended(&mut g), Some(Tended::Empty));
    g.tap("act");
    assert_eq!(tended(&mut g), Some(Tended::Growing));
    g.step(s(20) + 3);
    assert_eq!(tended(&mut g), Some(Tended::Ripe));
    let mut back = g.reloaded();
    assert_eq!(tended(&mut back), Some(Tended::Ripe));
    for sim in [&mut g, &mut back] {
        sim.tap("act");
        assert_eq!(
            tended(sim),
            Some(Tended::Empty),
            "a single harvest frees the plot"
        );
        walk_ms(sim, Dir::East, 500);
        assert_eq!(hud(sim).care.plot.map(|(tile, _)| tile), Some([1, 0]));
        walk_ms(sim, Dir::South, 500);
        assert_eq!(tended(sim), None, "off the plots");
        walk_ms(sim, Dir::North, 500);
        assert_eq!(tended(sim), Some(Tended::Empty));
    }
    assert_eq!(g.sim.save(), back.sim.save());
}

#[exact_game_core::development_only]
#[test]
fn stems_and_fruit_keep_the_same_offset_through_growth_and_regrowth() {
    for placement in [Placement::World, Placement::Child] {
        let mut g = Garden::with(
            Args {
                placement,
                ..Args::default()
            },
            7,
        );
        g.develop(Development::DevFill(14));
        let pose = |g: &Garden, e| g.r().require::<WorldPose>(e).0.translation;
        let mut anchors = Vec::new();
        g.r()
            .query::<&Plant>()
            .for_each_entity(|e, p| anchors.push((e, p.tile)));
        let anchors: Vec<_> = anchors
            .into_iter()
            .map(|(e, tile)| (e, tile, pose(&g, e)))
            .collect();
        for &(_, tile, at) in &anchors {
            assert!(
                at.x > garden::tile_center(tile).x + 0.6,
                "a stem stands beside its plot's centre"
            );
        }
        for span in [s(10), s(900)] {
            g.step(span);
            for &(e, _, at) in &anchors {
                assert_eq!(pose(&g, e), at, "growth moves no plant");
            }
        }
        for _ in 0..2 {
            assert!(g.census().ripe > 0);
            for (e, f) in g.fruits() {
                let (stem, at) = (pose(&g, f.plant), pose(&g, e));
                let (dx, dz) = (at.x - stem.x, at.z - stem.z);
                assert!(
                    dx * dx + dz * dz <= 0.43 * 0.43,
                    "a fruit shares its stem's anchor ({placement:?})"
                );
            }
            g.send(Command::HarvestAll);
            g.step(s(900));
        }
    }
}

#[test]
fn market_bonus_stops_after_the_last_request() {
    let mut g = Garden::new(7);
    for (kind, count, bonus) in balance::ORDERS {
        let before = g.farm().coins;
        let weight = balance::crop(kind).weight;
        let items = vec![(kind, weight, 0, false); count as usize];
        stash(&mut g, &items);
        g.send(Command::Deliver);
        assert_eq!(
            g.farm().coins,
            before + value(kind, weight, 0) * u64::from(count) + bonus
        );
        assert!(g.bag().is_empty());
    }
    let before = g.farm().coins;
    g.send(Command::Deliver);
    assert_eq!((g.farm().coins, g.last()), (before, What::OrdersDone));
    assert_eq!(g.farm().orders, 5);
    assert_eq!(status(&mut g).order, None);
}

#[test]
fn compost_spends_only_the_chosen_fruit_and_refuses_stale_ids_or_a_full_pouch() {
    let mut g = Garden::new(7);
    let ids = stash(&mut g, &[(0, 0.25, 0, false); 4]);
    g.send(Command::Compost(ids[1]));
    assert_eq!(g.farm().food, 1);
    assert_eq!(
        g.bag().iter().map(|b| b.0).collect::<Vec<_>>(),
        [ids[0], ids[2], ids[3]]
    );
    g.send(Command::Compost(ids[1]));
    send_raw(&mut g, vec![9]);
    let stale = exact_game_core::Entity {
        index: 9_999,
        generation: 0,
    };
    g.send(Command::Compost(stale));
    assert_eq!((g.farm().food, g.bag().len()), (1, 3));
    g.send(Command::Compost(ids[0]));
    g.send(Command::Compost(ids[2]));
    g.send(Command::Compost(ids[3]));
    assert_eq!(g.last(), What::PouchFull);
    assert_eq!(g.farm().food, 3);
    assert_eq!(g.bag()[0].0, ids[3]);
    assert_eq!(g.farm().coins, 20, "composting pays nothing");
    g.tap("feed");
    assert_eq!(
        (g.farm().food, g.last()),
        (3, What::StandToFeed),
        "an empty plot spends nothing"
    );
    assert_eq!((status(&mut g).bag, status(&mut g).food), (1, 3));
    let back = g.reloaded();
    assert_eq!((back.farm().food, back.bag()[0].0), (3, ids[3]));
}

#[test]
fn a_changed_balance_is_another_identity() {
    let mut g = Garden::new(1);
    g.tap("act");
    assert_eq!(Sim::identity_of(&g.sim.save()).unwrap(), IDENTITY);
    assert_eq!(IDENTITY.content, balance::digest());
    let mut edited = CROPS;
    edited[0].price = 17;
    assert_ne!(
        balance::digest_of(&edited),
        balance::digest(),
        "a save names the balance it grew under"
    );
}

fn feeding(seeded: Seeded) {
    for (kind, late) in [(0u8, false), (1, false), (1, true), (2, false), (2, true)] {
        let c = balance::crop(kind);
        let args = Args {
            seeded,
            ..Args::default()
        };
        let mut fed = Garden::with(args, 7);
        let mut plain = Garden::with(args, 7);
        for g in [&mut fed, &mut plain] {
            held(g, kind, 1);
            g.edit(|w| w.resource_mut::<Farm>().food = 3);
            g.tap("act");
            g.step(if late { s(u64::from(c.grow_s)) } else { s(3) });
        }
        fed.tap("feed");
        plain.step(1);
        assert_eq!(fed.farm().food, 2);
        fed.tap("feed");
        plain.step(1);
        assert_eq!(fed.farm().food, 2, "a repeat feeding spends nothing");
        let mut back = fed.reloaded();
        let span = s(u64::from(c.grow_s + c.fruit_s) + 1);
        for g in [&mut fed, &mut plain, &mut back] {
            g.step(span);
        }
        let fruit = |g: &Garden| {
            g.fruits()
                .iter()
                .map(|(_, f)| (f.weight, f.muts, f.fed, f.ripe))
                .collect::<Vec<_>>()
        };
        let (boosted, normal) = (fruit(&fed), fruit(&plain));
        assert_eq!(boosted.len(), usize::from(c.slots));
        for (f, p) in boosted.iter().zip(&normal) {
            assert_eq!(
                f.0.to_bits(),
                (p.0 * balance::FED_WEIGHT).to_bits(),
                "exactly one quarter heavier"
            );
            assert_eq!(f.1, p.1, "mutations do not reroll");
            assert!(f.2 && f.3 && !p.2 && p.3);
        }
        assert_eq!(fruit(&back), boosted);
        for g in [&mut fed, &mut back] {
            g.tap("feed");
        }
        plain.step(1);
        assert_eq!(fed.farm().food, 2, "ripe fruit takes no food");
        for g in [&mut fed, &mut plain, &mut back] {
            g.tap("act");
        }
        assert!(fed.bag().iter().all(|(_, b)| b.fed));
        assert_eq!(fed.sim.save(), back.sim.save());
        if c.regrows() {
            let plant = fed.plant_at([0, 0]).unwrap();
            let p = fed.plant(plant);
            assert!(
                garden::needs_feed(&p, fed.fruits().into_iter().map(|(_, f)| f)),
                "new growth can be fed again"
            );
            for g in [&mut fed, &mut plain, &mut back] {
                g.step(s(u64::from(c.fruit_s) + 1));
            }
            assert_eq!(fruit(&fed), fruit(&plain), "regrowth has no second boost");
            assert_eq!(fed.sim.save(), back.sim.save());
        }
    }
}

#[test]
fn feeding_improves_one_harvest_without_rerolling_it_and_survives_restore() {
    feeding(Seeded::None);
}

#[test]
#[should_panic(expected = "exactly one quarter heavier")]
fn seeded_feeding_that_rerolls_is_refused() {
    feeding(Seeded::FeedRerolls);
}

#[test]
fn values_follow_weight_and_mutations() {
    assert_eq!(value(0, 0.25, 0), 18);
    assert_eq!(value(0, 0.5, 0), 72);
    assert_eq!(value(0, 0.25, GOLD), 360);
    assert_eq!(value(0, 0.25, GOLD | WET), 720);
    assert_eq!(value(0, 0.25, RAINBOW | WET | CHILLED), 2700);
    // A gold carrot that ripens at 201 g and was fed weighs 251.25 g, and pays
    // 18 × (251.25 / 250)² × 20 = 363.6, which rounds to 364. Its weight is kept
    // unrounded: at a whole 251 g it would pay 362.9, a coin less.
    let ripened = balance::crop(0).weight * (804_000_f32 / balance::MILLION as f32);
    assert_eq!(hud::grams(ripened), 201);
    assert_eq!(value(0, ripened * balance::FED_WEIGHT, GOLD), 364);
    assert_eq!(value(0, 0.251, GOLD), 363);
    // A giant fed carrot multiplies the weight it ripened at twice, unrounded, to
    // 753.75 g and 164 coins; truncated after each, 753 g would pay 163.
    let giant = ripened * balance::GIANT_WEIGHT * balance::FED_WEIGHT;
    assert_eq!(value(0, giant, 0), 164);
    assert_eq!(
        balance::mutation_names(GOLD | WET).collect::<Vec<_>>(),
        ["Gold", "Wet"]
    );
}

#[test]
fn catalogue_is_sorted_and_whole() {
    assert!(CROPS.windows(2).all(|w| w[0].price <= w[1].price));
    assert!(CROPS
        .iter()
        .all(|c| c.slots >= 1 && usize::from(c.slots) <= balance::MAX_SLOTS));
    assert!(CROPS.iter().all(|c| c.regrows() || c.slots == 1));
    assert_eq!(balance::MUTATIONS.len(), 6);
    assert!(balance::ORDERS
        .iter()
        .all(|o| usize::from(o.0) < CROPS.len()));
}

#[exact_game_core::development_only]
#[test]
fn presenting_plays_the_same_garden() {
    let run = |presented: bool, placement: Placement| {
        let mut g = Garden::with(
            Args {
                placement,
                ..Args::default()
            },
            3,
        );
        g.develop(Development::DevFill(100));
        coins(&mut g, 10_000);
        g.send(Command::Expand);
        for _ in 0..60 {
            g.step(s(3));
            if presented {
                #[cfg(debug_assertions)]
                let settings = Settings {
                    prove_present: true,
                    ..Settings::default()
                };
                #[cfg(not(debug_assertions))]
                let settings = Settings::default();
                g.sim.present(&settings);
            }
        }
        (garden_digest(&g), g.hash(), g.sim.save())
    };
    let plain = run(false, Placement::World);
    assert_eq!(
        run(true, Placement::World),
        plain,
        "a picture and a HUD change nothing a tick reads"
    );
    let child = run(false, Placement::Child);
    assert!(
        child.0 == plain.0,
        "fruit as a child plays the same economy, row for row"
    );
}

#[exact_game_core::development_only]
#[test]
fn fruit_hangs_on_its_plant_and_presents_its_mutations() {
    let mut g = Garden::new(5);
    g.develop(Development::DevFill(28));
    g.step(s(900));
    g.sim.present(&Settings::default());
    let mut mutated = 0;
    for (e, f) in g.fruits() {
        let look = *g.sim.looks().get::<FruitLook>(e).unwrap();
        assert_eq!((look.kind, look.ripe, look.muts), (f.kind, f.ripe, f.muts));
        let tile = g.plant(f.plant).tile;
        let at = g.r().require::<WorldPose>(e).0.translation;
        let center = garden::tile_center(tile);
        assert!(
            (at.x - center.x).abs() < 1.6 && (at.z - center.z).abs() < 1.6,
            "a fruit hangs over its plot"
        );
        mutated += u32::from(f.ripe && f.muts != 0);
    }
    assert!(mutated > 0, "the weather mutated some fruit");
    let looks = |g: &mut Garden| {
        g.sim.present(&Settings::default());
        g.fruits()
            .into_iter()
            .map(|(e, _)| *g.sim.looks().get::<FruitLook>(e).unwrap())
            .collect::<Vec<_>>()
    };
    let mut back = g.reloaded();
    assert_eq!(
        looks(&mut back),
        looks(&mut g),
        "a loaded garden presents the same"
    );
}

#[test]
fn the_clock_turns_day_to_night() {
    let mut g = Garden::new(5);
    let noon = instance::<Clock>(&mut g).day;
    g.step(s(300));
    let later = instance::<Clock>(&mut g);
    assert!(
        (later.day - noon - 0.5).abs() < 0.01,
        "five minutes is half a garden day"
    );
    g.send(Command::Away(s(150)));
    assert!(
        (instance::<Clock>(&mut g).day - noon - 0.75).abs() < 0.01,
        "time away turns the day too"
    );
}

#[exact_game_core::development_only]
#[test]
fn each_kind_of_entity_carries_only_its_own_look() {
    let mut g = Garden::new(1);
    g.develop(Development::DevFill(30));
    g.step(s(900));
    g.send(Command::HarvestAll);
    g.sim.present(&Settings::default());
    let looks = g.sim.looks();
    let mut seen = [0; 3];
    g.r().query::<&Plant>().for_each_entity(|e, _| {
        assert!(looks.get::<PlantLook>(e).is_some() && looks.get::<FruitLook>(e).is_none());
        seen[0] += 1;
    });
    for (e, _) in g.fruits() {
        assert!(looks.get::<FruitLook>(e).is_some() && looks.get::<PlantLook>(e).is_none());
        seen[1] += 1;
    }
    for (e, _) in g.bag() {
        assert!(looks.get::<BagRow>(e).is_some() && looks.get::<FruitLook>(e).is_none());
        seen[2] += 1;
    }
    assert!(seen.iter().all(|&n| n > 0), "{seen:?}");
}

#[exact_game_core::development_only]
#[cfg(debug_assertions)]
#[test]
fn a_loaded_garden_presents_what_an_incremental_one_does() {
    let mut g = Garden::new(9);
    g.develop(Development::DevFill(20));
    for _ in 0..8 {
        g.step(s(30));
        g.sim
            .present_all(&Settings::default())
            .expect("incremental looks equal a full present");
        let mut back = g.reloaded();
        back.sim
            .present_all(&Settings::default())
            .expect("a loaded garden's looks equal a full present");
        assert_eq!(back.hash(), g.hash());
    }
}
