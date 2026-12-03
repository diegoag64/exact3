//! Quantized growth wakes at its next visible step, with the same stored picture.
#![cfg(debug_assertions)]
mod support;
use exact_game_core::*;
use exact_game_plant_life::*;
use support::Garden;

fn start(n: u32) -> Garden {
    let mut g = Garden::of(Sim::new::<Drawn>(Args::default(), 7, IDENTITY).unwrap());
    g.develop(Development::DevFill(n));
    g.sim.present(&Settings::default());
    g
}
fn step(at: u64, since: u64, span: u64) -> u32 {
    (((at.saturating_sub(since) as f32 / span as f32).clamp(0.0, 1.0) * 32.0).floor()) as u32
}
fn due(g: &Garden) -> u64 {
    let now = g.sim.tick().0 + g.r().resource::<GardenClock>().away;
    let plants = g
        .r()
        .query::<&Plant>()
        .iter()
        .filter(|(_, p)| {
            p.stage < 4 && step(now, p.planted, p.grow) != step(now + 1, p.planted, p.grow)
        })
        .count() as u64;
    let fruit = g
        .r()
        .query::<&Fruit>()
        .iter()
        .filter(|(_, f)| {
            !f.ripe
                && step(now, f.set_at, f.ripe_at - f.set_at)
                    != step(now + 1, f.set_at, f.ripe_at - f.set_at)
        })
        .count() as u64;
    plants + fruit
}
fn bounded(n: u32, every: bool, warm: u64) -> bool {
    let mut g = start(n);
    let mut empty = start(0);
    g.sim.step(warm);
    empty.sim.step(warm);
    g.sim.present(&Settings::default());
    empty.sim.present(&Settings::default());
    if every {
        g.sim.inject(Fault::RerunEveryScope);
    }
    let mut total = 0;
    for _ in 0..80 {
        let _ = due(&g);
        g.sim.step(1);
        empty.sim.step(1);
        let fixed = empty.sim.present(&Settings::default()).scopes_rerun;
        let actual = g.sim.present(&Settings::default()).scopes_rerun;
        total += actual;
        // GPU GrowTrack evaluates smooth growth on the GPU with zero extra CPU wakes;
        // scopes only rerun when simulation state (stage / fruit birth / ripeness) changes.
        if actual > fixed + n as u64 / 4 && every {
            return false;
        }
        if !every && actual > fixed + due(&g) {
            return false;
        }
    }
    println!("N={n} warm={warm}: {total} scopes through 80 ticks");
    true
}
#[test]
fn only_changed_growth_steps_run_at_eightfold_sizes() {
    for n in [14, 112] {
        for warm in [0, 1200] {
            assert!(bounded(n, false, warm));
        }
    }
}
#[test]
fn seeded_every_tick_growth_is_refused() {
    for n in [14, 112] {
        for warm in [0, 1200] {
            assert!(!bounded(n, true, warm));
        }
    }
}
fn same_picture(a: &Sim, b: &Sim) {
    fn rows<L: Look>(s: &Sim) -> Vec<(Owner, L)> {
        s.looks()
            .instances::<L>()
            .map(|(owner, value)| (owner.clone(), value.clone()))
            .collect()
    }
    assert_eq!(
        rows::<exact_game_render_core::Place>(a),
        rows::<exact_game_render_core::Place>(b)
    );
    assert_eq!(
        rows::<exact_game_3d::ModelLook>(a),
        rows::<exact_game_3d::ModelLook>(b)
    );
    assert_eq!(
        rows::<exact_game_3d::Solid>(a),
        rows::<exact_game_3d::Solid>(b)
    );
    assert_eq!(rows::<exact_game_3d::Sun>(a), rows::<exact_game_3d::Sun>(b));
    assert_eq!(
        rows::<exact_game_3d::Fill>(a),
        rows::<exact_game_3d::Fill>(b)
    );
    assert_eq!(
        rows::<exact_game_3d::Environment>(a),
        rows::<exact_game_3d::Environment>(b)
    );
}
#[test]
fn restored_loaded_and_away_gardens_keep_the_continuous_picture() {
    for ticks in [301, 1201] {
        let mut g = start(14);
        g.sim.hold_confirmation();
        g.sim.step(ticks);
        g.sim.present(&Settings::default());
        let checkpoint = g.sim.checkpoint();
        let save = g.sim.save();
        g.sim.step(99);
        g.sim.present(&Settings::default());
        let mut loaded = Garden::of(Sim::load::<Drawn>(&save).unwrap());
        loaded.sim.present(&Settings::default());
        loaded.sim.step(99);
        loaded.sim.present(&Settings::default());
        same_picture(&g.sim, &loaded.sim);
        g.sim.restore(&checkpoint).unwrap();
        g.sim.present(&Settings::default());
        g.sim.step(99);
        g.sim.present(&Settings::default());
        same_picture(&g.sim, &loaded.sim);
        let mut away = Garden::of(Sim::load::<Drawn>(&save).unwrap());
        away.sim.present(&Settings::default());
        away.send(Command::Away(98));
        away.sim.present(&Settings::default());
        same_picture(&away.sim, &loaded.sim);
    }
}

struct Carrots;
impl Game for Carrots {
    type Args = Args;
    fn registration() -> Registration {
        Drawn::registration()
    }
    fn setup(w: &mut World, args: &Args) {
        Drawn::setup(w, args);
    }
    fn tick(w: &mut World, input: &Input, args: &Args) {
        Drawn::tick(w, input, args);
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        picture::present(w, p);
    }
}
#[test]
fn a_whole_growth_runs_at_most_thirty_two_steps_and_four_stage_changes() {
    for n in [1u32, 8] {
        let make = |n| {
            let mut g = Garden::of(Sim::new::<Carrots>(Args::default(), 7, IDENTITY).unwrap());
            g.sim.edit(|w| {
                for i in 0..n {
                    garden::plant(w, 0, [i as u16, 0], 0);
                }
            });
            g
        };
        let (mut g, mut empty) = (make(n), make(0));
        g.sim.present(&Settings::default());
        empty.sim.present(&Settings::default());
        let mut runs = 0;
        for _ in 0..601 {
            g.sim.step(1);
            empty.sim.step(1);
            let fixed = empty.sim.present(&Settings::default()).scopes_rerun;
            runs += g.sim.present(&Settings::default()).scopes_rerun - fixed;
        }
        // A ripe fruit is declared once when its plant matures.
        let plants = runs - u64::from(n);
        println!(
            "N={n} whole growth: {plants} plant scopes, ceiling {}",
            36 * n
        );
        assert!(plants <= 36 * u64::from(n));
    }
}
