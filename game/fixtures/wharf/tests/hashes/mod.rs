//! One scripted run of Wharf and what must equal it: rollbacks of several depths
//! that receive one input late, a save loaded mid-run, and a recording replayed.
//! Native tests and the wasm32 export both call these, so their numbers agree.
#![allow(dead_code)]
use exact_game_core::*;
use exact_game_replay::{Frame, Rollback, RollbackReport};
use exact_game_wharf::{Args, WharfGame, IDENTITY};

/// The last tick of the script.
pub const END: u64 = 900;
/// The tick whose input arrives late in a rollback, and the depths tried.
pub const LATE: u64 = 400;
pub const DEPTHS: [u64; 4] = [1, 4, 8, 15];
/// Where a save is taken and loaded.
pub const SAVED_AT: u64 = 450;

fn event(at: u64, kind: InputKind) -> InputEvent {
    InputEvent {
        at: Tick(at),
        player: Player(0),
        kind,
    }
}

/// The inputs of a tick: each crate dropped after the crane wanders, and every
/// crate set down near the pier's middle, so the stack grows and then rests.
pub fn inputs(tick: u64) -> Vec<InputEvent> {
    let press = |a: &str| InputKind::Pressed(a.into());
    let release = |a: &str| InputKind::Released(a.into());
    let kinds: Vec<InputKind> = match tick {
        10 | 130 | 290 | LATE | 560 | 700 => vec![press("drop"), release("drop")],
        60 => vec![press("right")],
        70 => vec![release("right")],
        200 => vec![press("left")],
        212 => vec![release("left")],
        340 => vec![press("right")],
        346 => vec![release("right")],
        _ => vec![],
    };
    kinds.into_iter().map(|k| event(tick, k)).collect()
}

pub fn start(args: Args) -> Sim {
    Sim::new::<WharfGame>(args, 1, IDENTITY).unwrap()
}

fn feed(sim: &mut Sim, tick: u64, skip: Option<u64>) {
    if skip != Some(tick) {
        for e in inputs(tick) {
            sim.input(e).unwrap();
        }
    }
}

/// The straight run's hash after each tick through `end`, with `skip`'s input left out.
pub fn straight(args: Args, end: u64, skip: Option<u64>) -> Vec<u64> {
    let mut sim = start(args);
    let mut hashes = Vec::new();
    while sim.tick().0 < end {
        let tick = sim.tick().0;
        feed(&mut sim, tick, skip);
        sim.step(1);
        hashes.push(sim.hash());
    }
    hashes
}

/// A rollback driver that receives tick `LATE`'s input `depth` ticks late, then runs
/// on to `END`. Returns the hash after every tick from the late arrival on, the
/// first once it is resimulated, and what the rollback cost.
pub fn rolled_back(args: Args, depth: u64) -> (Vec<u64>, RollbackReport) {
    let mut driver = Rollback::with_window(start(args), 16);
    let mut after = Vec::new();
    let mut cost = RollbackReport::default();
    for tick in 0..END {
        let events = inputs(tick);
        let frame = || Frame::Player {
            tick: Tick(tick),
            ordinal: 0,
            player: Player(0),
            events: events.clone(),
        };
        let on_time = tick != LATE && !events.is_empty();
        driver
            .advance(on_time.then(frame))
            .expect("the frame for this tick");
        if tick == LATE + depth - 1 {
            let late = Frame::Player {
                tick: Tick(LATE),
                ordinal: 0,
                player: Player(0),
                events: inputs(LATE),
            };
            let report = driver.receive(late).expect("the late frame");
            assert_eq!(report.resimulated_ticks, depth, "rollback depth");
            cost = report;
        }
        if tick >= LATE + depth - 1 {
            after.push(driver.sim().hash());
        }
    }
    (after, cost)
}

/// A save taken at `SAVED_AT`, loaded, and run on to `END`: the hash at the load
/// and after every tick from there.
pub fn saved_and_loaded(args: Args) -> Vec<u64> {
    let mut sim = start(args);
    while sim.tick().0 < SAVED_AT {
        let tick = sim.tick().0;
        feed(&mut sim, tick, None);
        sim.step(1);
    }
    let mut loaded = Sim::load::<WharfGame>(&sim.save()).expect("a save loads");
    let mut after = vec![loaded.hash()];
    while loaded.tick().0 < END {
        let tick = loaded.tick().0;
        feed(&mut loaded, tick, None);
        loaded.step(1);
        after.push(loaded.hash());
    }
    after
}

/// The straight run, each depth's rollback and the loaded save, every tick.
pub struct Runs {
    pub straight: Vec<u64>,
    pub rollbacks: Vec<(Vec<u64>, RollbackReport)>,
    pub loaded: Vec<u64>,
}

pub fn runs(args: Args) -> Runs {
    Runs {
        straight: straight(args, END, None),
        rollbacks: DEPTHS.map(|depth| rolled_back(args, depth)).to_vec(),
        loaded: saved_and_loaded(args),
    }
}

/// The numbers both architectures print: for each depth the straight run at the
/// late arrival, the rollback there and at the end; then the straight run at the
/// save, the load, and both at the end.
pub fn table_of(runs: &Runs) -> Vec<u64> {
    let run = &runs.straight;
    let mut out = Vec::new();
    for (depth, (after, cost)) in DEPTHS.iter().zip(&runs.rollbacks) {
        println!("rollback depth {depth}: {cost:?}");
        #[cfg(debug_assertions)]
        assert!(cost.pages_copied <= 64 * depth, "{cost:?}");
        out.extend([
            run[(LATE + depth - 1) as usize],
            after[0],
            after[after.len() - 1],
        ]);
    }
    let loaded = &runs.loaded;
    out.extend([
        run[(SAVED_AT - 1) as usize],
        loaded[0],
        run[(END - 1) as usize],
        loaded[loaded.len() - 1],
    ]);
    out
}

pub fn table() -> Vec<u64> {
    table_of(&runs(Args::default()))
}
