//! The exact3 side of each cell, printing the lines the report reads, under the
//! names `exact2/main.rs` prints for exact2.

use crate::cubes::{Cubes, CubesArgs};
use crate::forest::camp::{Cycle, DAY};
use crate::forest::{fell_first, Forest, Options};
use crate::garden::{Picture as GardenPicture, State as GardenState};
use crate::stats::median;
use crate::{Stopwatch, Timed};
use exact_game_core::{
    Counters, Delivery, Game, Identity, InputEvent, InputKind, Player, Policy, Settings, Sim, Tick,
    World,
};
use std::time::Instant;

pub const WARM: usize = 100;
pub const MEASURED: usize = 300;
/// The seed every simulation starts from: both games draw from their own
/// generators, so it changes nothing they do.
pub const SEED: u64 = 7;

/// Which forest tick a cell reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The player walks east by day.
    Day,
    /// The same at night, the Deer and every wolf awake, after 300 day ticks.
    Night,
    /// A day tick after one tree is felled from outside, as `scale.rs` fells one.
    Fell,
}

impl Kind {
    pub fn parse(s: &str) -> Kind {
        match s {
            "day" => Kind::Day,
            "night" => Kind::Night,
            "fell" => Kind::Fell,
            other => panic!("no forest tick `{other}`: day, night or fell"),
        }
    }
}

/// A cell: one workload at one size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    Cubes(CubesArgs),
    Forest(Options, Kind),
    Garden(u32, GardenState),
}

impl Cell {
    pub fn cubes(n: u32) -> Cell {
        Cell::Cubes(CubesArgs {
            n,
            ..CubesArgs::default()
        })
    }

    pub fn forest(trees: u32, kind: Kind) -> Cell {
        let options = Options {
            trees,
            ..Options::default()
        };
        Cell::Forest(options, kind)
    }
}

/// A simulation, delivered to after every tick as a host would, untimed.
pub struct Driver {
    pub sim: Sim,
    delivery: Delivery,
    /// What the cell does from outside before each tick.
    edit: Option<fn(&mut World)>,
}

/// One drawn host step split at the game, propagation, and presentation boundaries.
#[derive(Clone, Copy, Debug, Default)]
pub struct TickPhases {
    pub whole: u64,
    pub game: u64,
    pub after_game: u64,
    pub present: u64,
}

impl Driver {
    fn new<G: Game>(args: G::Args, edit: Option<fn(&mut World)>) -> Driver {
        let sim = Sim::new::<G>(args, SEED, Identity::default()).expect("the game registers");
        let delivery = Delivery::new(sim.lifetime());
        Driver {
            sim,
            delivery,
            edit,
        }
    }

    /// The cell's simulation after its script's start, as `G` or as `Timed<G>`.
    pub fn start(cell: Cell, timed: bool) -> Driver {
        fn made<G: Game>(args: G::Args, timed: bool, edit: Option<fn(&mut World)>) -> Driver {
            match timed {
                true => Driver::new::<Timed<G>>(args, edit),
                false => Driver::new::<G>(args, edit),
            }
        }
        match cell {
            Cell::Cubes(args) => made::<Cubes>(args, timed, None),
            Cell::Forest(options, kind) => {
                let edit = (kind == Kind::Fell).then_some(fell_first as fn(&mut World));
                let mut d = made::<Forest>(options, timed, edit);
                d.walk_east();
                if kind == Kind::Night {
                    d.ticks(300);
                    d.sim.edit(|w| w.resource_mut::<Cycle>().t = DAY + 1.0);
                }
                d
            }
            Cell::Garden(plants, state) => {
                Driver::garden(plants, state, GardenPicture::Stepped, timed)
            }
        }
    }

    pub fn garden(plants: u32, state: GardenState, picture: GardenPicture, timed: bool) -> Driver {
        Driver::garden_ticks(plants, state.ticks(), picture, timed)
    }

    pub fn garden_ticks(plants: u32, ticks: u64, picture: GardenPicture, timed: bool) -> Driver {
        use exact_game_plant_life::drawn::Drawn;
        let sim = match timed {
            true => crate::garden::start_drawn_ticks::<Timed<Drawn>>(plants, ticks, picture),
            false => crate::garden::start_drawn_ticks::<Drawn>(plants, ticks, picture),
        };
        let delivery = Delivery::new(sim.lifetime());
        Driver {
            sim,
            delivery,
            edit: None,
        }
    }

    /// Holds the stick east from the next tick on, as `scale.rs` holds `D`.
    pub fn walk_east(&mut self) {
        let east = InputEvent {
            at: Tick(self.sim.tick().0),
            player: Player(0),
            kind: InputKind::Axis("move".into(), [1.0, 0.0]),
        };
        self.sim
            .input(east)
            .expect("the event is for the next tick");
    }

    /// One tick as a host runs one; its nanoseconds.
    pub fn tick(&mut self) -> u64 {
        let start = Instant::now();
        self.sim.advance(1, &Settings::default());
        let ns = start.elapsed().as_nanos() as u64;
        self.sim
            .deliver(&mut self.delivery, Policy::Live)
            .expect("this history's delivery");
        ns
    }

    /// One tick of a [`Timed`] game, with delivery after every timed phase.
    pub fn phased_tick(&mut self) -> TickPhases {
        let start = Instant::now();
        self.sim.step(1);
        let stepped = start.elapsed().as_nanos() as u64;
        let start = Instant::now();
        self.sim.present(&Settings::default());
        let present = start.elapsed().as_nanos() as u64;
        self.sim
            .deliver(&mut self.delivery, Policy::Live)
            .expect("this history's delivery");
        let game = self.sim.edit(|w| w.capability::<Stopwatch>().last);
        TickPhases {
            whole: stepped + present,
            game,
            after_game: stepped.saturating_sub(game),
            present,
        }
    }

    /// Runs the cell's edit, if it has one; its nanoseconds.
    fn edit(&mut self) -> u64 {
        let start = Instant::now();
        if let Some(edit) = self.edit {
            self.sim.edit(edit);
        }
        start.elapsed().as_nanos() as u64
    }

    /// `n` ticks, each after the cell's edit, timed with it.
    pub fn ticks(&mut self, n: usize) -> Vec<u64> {
        (0..n).map(|_| self.edit() + self.tick()).collect()
    }
}

pub fn line(name: &str, values: impl IntoIterator<Item = impl std::fmt::Display>) {
    let values: Vec<String> = values.into_iter().map(|v| v.to_string()).collect();
    println!("{name} {}", values.join(" "));
}

fn nanos(v: &[u64]) -> f64 {
    median(&v.iter().map(|&n| n as f64).collect::<Vec<_>>())
}

/// One cell: the timed ticks, the same with a checkpoint held every tick, and the
/// phases of a second run that times the game's `tick` apart.
pub fn cell(cell: Cell) {
    let mut d = Driver::start(cell, false);
    d.ticks(WARM);
    line("tick", d.ticks(MEASURED));
    let held: Vec<u64> = (0..MEASURED)
        .map(|_| {
            let checkpoint = d.sim.checkpoint();
            let ns = d.ticks(1)[0];
            drop(checkpoint);
            ns
        })
        .collect();
    line("held", held);
    line("entities", [d.sim.world().len()]);
    let mut t = Driver::start(cell, true);
    t.ticks(WARM);
    let (mut game, mut step, mut present, mut whole) = (vec![], vec![], vec![], vec![]);
    for _ in 0..MEASURED {
        let edited = t.edit();
        let start = Instant::now();
        t.sim.step(1);
        let stepped = start.elapsed().as_nanos() as u64;
        t.sim.present(&Settings::default());
        let presented = start.elapsed().as_nanos() as u64 + edited;
        t.sim
            .deliver(&mut t.delivery, Policy::Live)
            .expect("this history's delivery");
        game.push(t.sim.edit(|w| w.capability::<Stopwatch>().last));
        step.push(stepped);
        present.push(presented - edited - stepped);
        whole.push(presented);
    }
    let after: Vec<u64> = step.iter().zip(&game).map(|(s, g)| s - g).collect();
    line("phase:whole", [nanos(&whole)]);
    line("phase:game", [nanos(&game)]);
    line("phase:step_after_game", [nanos(&after)]);
    line("phase:present", [nanos(&present)]);
}

/// A checkpoint of a cubes world of `entities` entities, and its restore after
/// one more tick.
pub fn checkpoint(entities: u32) {
    let mut d = Driver::start(Cell::cubes(entities - 2), false);
    assert_eq!(d.sim.world().len() as u32, entities);
    d.ticks(10);
    // A host that may roll back holds confirmation: a confirmed tick is not restored.
    d.sim.hold_confirmation();
    let (mut take, mut restore, mut after) = (vec![], vec![], vec![]);
    for i in 0..WARM + MEASURED {
        let start = Instant::now();
        let checkpoint = d.sim.checkpoint();
        let taking = start.elapsed().as_nanos() as u64;
        let ticking = d.tick();
        let start = Instant::now();
        d.sim
            .restore(&checkpoint)
            .expect("a checkpoint of this history");
        let restoring = start.elapsed().as_nanos() as u64;
        if i >= WARM {
            take.push(taking);
            restore.push(restoring);
            after.push(ticking);
        }
    }
    line("save", take);
    line("restore", restore);
    line("tick_after", after);
}

/// The counts a reading reports, in this order.
pub const COUNTS: [&str; 7] = [
    "rows_written",
    "rows_propagated",
    "rows_marked",
    "pages_prepared",
    "compositions",
    "pages_copied",
    "bytes_copied",
];

/// The counted work of `measured` ticks of a cell after `warm`, each with its edit:
/// for each of [`COUNTS`], the median and the largest a tick. Pages and bytes
/// copied are read with a checkpoint taken before every tick and held through it.
pub fn counts(cell: Cell, warm: usize, measured: usize) -> [(f64, u64); 7] {
    if !Counters::COUNTED {
        panic!("counts come from a development build; run this without --release");
    }
    let mut d = Driver::start(cell, false);
    d.ticks(warm);
    let mut rows: Vec<[u64; 7]> = Vec::new();
    for held in [false, true] {
        for _ in 0..measured {
            let checkpoint = held.then(|| d.sim.checkpoint());
            d.sim.reset_counters();
            d.edit();
            d.tick();
            let (c, h) = (d.sim.counters(), d.sim.hier_work());
            drop(checkpoint);
            rows.push([
                c.rows_written(),
                c.rows_propagated(),
                c.rows_marked(),
                c.pages_prepared(),
                h.compositions,
                c.pages_copied(),
                c.bytes_copied(),
            ]);
        }
    }
    let (free, held) = rows.split_at(measured);
    std::array::from_fn(|k| {
        let of = if k >= 5 { held } else { free };
        let values: Vec<u64> = of.iter().map(|r| r[k]).collect();
        (nanos(&values), values.iter().copied().max().unwrap_or(0))
    })
}

/// Prints a cell's counts from a development build.
pub fn count(cell: Cell) {
    for (name, (median, max)) in COUNTS.iter().zip(counts(cell, WARM, MEASURED)) {
        line(&format!("count:{name}"), [median, max as f64]);
    }
}

/// One settled tick, with all work charged to the tick that caused it.
pub fn count_once(n: u32) {
    if !Counters::COUNTED {
        panic!("run count-once in a development build");
    }
    let mut d = Driver::start(Cell::cubes(n), false);
    d.ticks(WARM);
    d.sim.reset_counters();
    d.tick();
    let c = d.sim.counters();
    for (name, value) in [
        ("rows_written", c.rows_written()),
        ("rows_marked", c.rows_marked()),
        ("pages_prepared", c.pages_prepared()),
        ("derived_bytes_written", c.derived_bytes_written()),
        ("derived_presence_writes", c.derived_presence_writes()),
        ("row_layout_reads", c.row_layout_reads()),
        ("holds_taken", c.holds_taken()),
        ("row_marks_probed", c.row_marks_probed()),
        ("pages_copied", c.pages_copied()),
    ] {
        line(name, [value]);
    }
}

/// A long steady run for a function profiler, without the setup or held phases.
pub fn profile(n: u32, ticks: usize) {
    let mut d = Driver::start(Cell::cubes(n), false);
    d.ticks(WARM);
    line("tick", [nanos(&d.ticks(ticks))]);
}

/// One cube turn over two packed columns, with no storage work in the loop.
#[inline(never)]
pub fn packed_turn(
    steps: &[exact_game_core::math::Quat],
    poses: &mut [exact_game_core::math::Pose],
) {
    assert_eq!(steps.len(), poses.len());
    for (step, pose) in steps.iter().zip(poses) {
        pose.rotation = (*step * pose.rotation).normalize();
    }
}

/// Times packed turns, then checks every transform in a separate simulation pass.
pub fn arithmetic(n: u32) {
    use crate::cubes::Spin;
    use exact_game_core::Transform;

    let mut driver = Driver::start(Cell::cubes(n), false);
    let (mut steps, mut poses) = (Vec::new(), Vec::new());
    driver
        .sim
        .world()
        .query::<(&Spin, &Transform)>()
        .for_each(|(s, t)| {
            steps.push(s.step);
            poses.push(t.0);
        });
    let mut verified = poses.clone();
    let mut times = Vec::with_capacity(MEASURED);
    for tick in 0..WARM + MEASURED {
        let start = Instant::now();
        packed_turn(
            std::hint::black_box(&steps),
            std::hint::black_box(&mut poses),
        );
        let ns = start.elapsed().as_nanos() as u64;
        if tick >= WARM {
            times.push(ns);
        }
    }
    verify_packed_ticks(&mut driver, &mut verified, |_, poses| {
        packed_turn(&steps, poses);
    });
    verify_packed(&driver, &poses);
    line("arithmetic", times);
    line("verified", [n]);
}

fn verify_packed_ticks(
    driver: &mut Driver,
    poses: &mut [exact_game_core::math::Pose],
    mut turn: impl FnMut(usize, &mut [exact_game_core::math::Pose]),
) {
    for tick in 1..=WARM + MEASURED {
        turn(tick, poses);
        driver.tick();
        if tick % 100 == 0 || tick == WARM + MEASURED {
            verify_packed(driver, poses);
        }
    }
}

fn verify_packed(driver: &Driver, poses: &[exact_game_core::math::Pose]) {
    use crate::cubes::Spin;
    use exact_game_core::{data::encode, Transform};

    let mut rows = poses.iter();
    driver
        .sim
        .world()
        .query::<(&Spin, &Transform)>()
        .for_each(|(_, t)| {
            let packed = rows.next().expect("one packed pose per cube");
            assert_eq!(encode(packed), encode(&t.0), "packed transform differs");
        });
    assert!(rows.next().is_none(), "every packed pose was checked");
}

#[cfg(all(test, debug_assertions))]
#[test]
#[should_panic(expected = "packed transform differs")]
fn seeded_packed_transform_is_refused() {
    use crate::cubes::Spin;
    use exact_game_core::Transform;

    let driver = Driver::start(Cell::cubes(1), false);
    let mut poses = Vec::new();
    driver
        .sim
        .world()
        .query::<(&Spin, &Transform)>()
        .for_each(|(_, t)| poses.push(t.0));
    verify_packed(&driver, &poses);
    poses[0].translation.x = f32::from_bits(poses[0].translation.x.to_bits() ^ 1);
    verify_packed(&driver, &poses);
}

#[cfg(all(test, debug_assertions))]
#[test]
#[should_panic(expected = "packed transform differs")]
fn seeded_transient_packed_transform_is_refused() {
    use crate::cubes::Spin;
    use exact_game_core::Transform;

    let mut driver = Driver::start(Cell::cubes(1), false);
    let (step, pose) = driver
        .sim
        .world()
        .query::<(&Spin, &Transform)>()
        .iter()
        .map(|(_, (s, t))| (s.step, t.0))
        .next()
        .expect("one cube");
    verify_packed_ticks(&mut driver, &mut [pose], |tick, poses| {
        packed_turn(&[step], poses);
        if tick == 100 || tick == 101 {
            poses[0].translation.x = f32::from_bits(poses[0].translation.x.to_bits() ^ 1);
        }
    });
}
