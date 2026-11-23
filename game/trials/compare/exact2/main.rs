//! The exact2 side of the comparison: exact2's own `cubes` and `forest` simulations,
//! hostless, driven as forest's `scale.rs` drives them, printing the lines the
//! report reads. `../run` builds this against an exact2 checkout by path.
//!
//! One invocation reads one cell and prints `name value…` lines:
//!
//! - `cubes <n>`, `forest <trees> <day|night|fell>`: `tick` (each measured
//!   tick's nanoseconds, a whole `Sim::advance` on the live clock), `phase`
//!   (medians from exact2's own spans, armed on a second run of the same cell)
//!   and `count transform_marked` (rows of `Transform` its change tracking
//!   reports for each tick).
//! - `checkpoint <entities>`: `save` and `restore` nanoseconds of a cubes world
//!   holding that many entities, with one tick between them.
//! - `agree-cubes <n>`, `agree-forest <trees>`: `pos` lines after the fixed script.

use cubes_logic::{Cubes, CubesArgs, Spin};
use exact_game::{
    Actions, Clock, Game, Input, Present, Quat, Sim, Transform, Value, Vec3, World,
};
use forest_logic::camp::{Cycle, Fire, DAY};
use forest_logic::creatures::{Deer, Wolf};
use forest_logic::forest::Grove;
use forest_logic::player::{Child, Item, Player};
use forest_logic::{Forest, Options};
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::time::Instant;

const TICK: f64 = 1000.0 / 60.0;
const WARM: usize = 100;
const MEASURED: usize = 300;

/// A game run as `G` is, with its `tick` inside a span of exact2's own instrument,
/// so the spans separate the game's logic from what the engine does around it.
struct Timed<G>(PhantomData<G>);

impl<G: Game> Game for Timed<G> {
    const ID: &'static str = G::ID;
    const HZ: u32 = G::HZ;
    type Args = G::Args;
    fn actions() -> Actions {
        G::actions()
    }
    fn register(w: &mut World, args: &BTreeMap<&str, Value>) {
        G::register(w, args)
    }
    fn setup(w: &mut World, args: &Self::Args) {
        G::setup(w, args)
    }
    fn paused(args: &Self::Args) -> bool {
        G::paused(args)
    }
    fn tick(w: &mut World, input: &Input, args: &Self::Args) {
        let _span = w.span("game::tick");
        G::tick(w, input, args)
    }
    fn present(p: &mut Present<'_>, args: &Self::Args) {
        G::present(p, args)
    }
}

/// Milliseconds since boot on the clock `Instant` reads on macOS, which needs no
/// state for the spans' `fn() -> f64` to hold.
#[cfg(target_os = "macos")]
fn clock() -> f64 {
    extern "C" {
        fn clock_gettime_nsec_np(clock: u32) -> u64;
    }
    const CLOCK_UPTIME_RAW: u32 = 8;
    // SAFETY: a libSystem function that takes a clock id by value and returns a
    // count of nanoseconds; it reads and writes no memory of this program's.
    let ns = unsafe { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) };
    ns as f64 / 1e6
}

/// Elsewhere, the wall clock's nanoseconds modulo 2^40 (about 18 minutes), which
/// an `f64` keeps exact; its resolution is the platform's.
#[cfg(not(target_os = "macos"))]
fn clock() -> f64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after 1970");
    (now.as_nanos() % (1u128 << 40)) as f64 / 1e6
}

/// The world's tick clock and the host time it has reached.
struct Driver<G: Game> {
    sim: Sim<G>,
    now: f64,
}

impl<G: Game> Driver<G> {
    fn new(args: G::Args) -> Self {
        let mut sim = Sim::<G>::new(args).expect("the game starts");
        sim.advance(0.0, Clock::Live);
        Driver { sim, now: 0.0 }
    }

    /// One tick on the live clock, as `scale.rs` runs one; its nanoseconds.
    fn tick(&mut self) -> u128 {
        self.now += TICK;
        let start = Instant::now();
        let ran = self.sim.advance(self.now, Clock::Live);
        let ns = start.elapsed().as_nanos();
        assert_eq!(ran, 1, "a live advance by one period runs one tick");
        ns
    }

    /// `n` ticks, each after `edit`, timed together with it.
    fn ticks(&mut self, n: usize, edit: &mut dyn FnMut(&mut Sim<G>)) -> Vec<u128> {
        (0..n)
            .map(|_| {
                let start = Instant::now();
                edit(&mut self.sim);
                start.elapsed().as_nanos() + self.tick()
            })
            .collect()
    }
}

fn line(name: &str, values: impl IntoIterator<Item = impl std::fmt::Display>) {
    let values: Vec<String> = values.into_iter().map(|v| v.to_string()).collect();
    println!("{name} {}", values.join(" "));
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Reads one number field after `"key":` in a span record.
fn field(record: &str, key: &str) -> f64 {
    let at = record.find(&format!("\"{key}\":")).expect("the span record has the field");
    let rest = &record[at + key.len() + 3..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    rest[..end].trim().parse().unwrap_or(0.0)
}

/// Which forest tick a cell measures.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Day,
    Night,
    Fell,
}

fn kind(s: &str) -> Kind {
    match s {
        "day" => Kind::Day,
        "night" => Kind::Night,
        "fell" => Kind::Fell,
        other => panic!("no forest tick `{other}`: day, night or fell"),
    }
}

/// The forest as `scale.rs` drives it: the player walks east, and a night is
/// reached by moving the cycle past the day after 300 ticks of it.
fn forest_start<G: Game>(d: &mut Driver<G>, kind: Kind) {
    d.sim.key_down("KeyD");
    if kind == Kind::Night {
        d.ticks(300, &mut |_| {});
        d.sim.world_mut().resource_mut::<Cycle>().t = DAY + 1.0;
    }
}

/// Fells the first standing tree, as `scale.rs` fells one.
fn fell_one<G: Game>(sim: &mut Sim<G>) {
    let cell = {
        let g = sim.world().resource::<Grove>();
        (0..g.hp.len()).find(|&c| g.hp[c] > 0).expect("a tree stands") as u32
    };
    sim.world_mut().resource_mut::<Grove>().hp[cell as usize] = 1;
    forest_logic::forest::fell(sim.world_mut(), cell);
}

fn forest_options(trees: u32) -> Options {
    Options {
        trees,
        lite: true,
        ..Options::default()
    }
}

/// One cell: the timed ticks, the spans of a second run, and the counted rows.
fn cell<G: Game, T: Game<Args = G::Args>>(
    args: impl Fn() -> G::Args,
    begin: impl Fn(&mut Driver<G>),
    begin_timed: impl Fn(&mut Driver<T>),
    edit: fn(&mut Sim<G>),
    edit_timed: fn(&mut Sim<T>),
) {
    let mut d = Driver::<G>::new(args());
    begin(&mut d);
    d.ticks(WARM, &mut |s| edit(s));
    let ticks = d.ticks(MEASURED, &mut |s| edit(s));
    line("tick", ticks);
    // exact2's own measure of how many `Transform` rows each tick changed.
    let marked: Vec<f64> = (0..MEASURED)
        .map(|_| {
            let since = d.sim.world().revision::<Transform>();
            edit(&mut d.sim);
            d.tick();
            d.sim.world().changed::<Transform>(since).count() as f64
        })
        .collect();
    line("count:transform_marked", [median(marked)]);
    line("entities", [d.sim.world().len()]);
    // The same cell again with the game's tick in a span, the spans armed.
    let mut t = Driver::<T>::new(args());
    begin_timed(&mut t);
    t.ticks(WARM, &mut |s| edit_timed(s));
    t.sim.measure_spans(clock, true);
    let whole = t.ticks(MEASURED, &mut |s| edit_timed(s));
    let json = t.sim.spans_json(None);
    let total = &json[json.find("\"tickMs\":").expect("spans report a tick")..];
    let tick_ms = field(&total[..total.find('}').unwrap()], "p50");
    let whole = median(whole.iter().map(|&n| n as f64).collect());
    line("phase:whole", [whole]);
    line("phase:spanned", [tick_ms * 1e6]);
    // What a live advance does outside the tick's span: `present`, the clock and
    // the input queue (a difference of medians).
    line("phase:outside_tick", [whole - tick_ms * 1e6]);
    let spans = &json[json.find("\"spans\":[").unwrap()..];
    for record in spans.split("{\"name\":").skip(1) {
        let name = record[1..record[1..].find('"').unwrap() + 1].to_string();
        line(&format!("phase:span:{name}"), [field(record, "p50") * 1e6]);
    }
}

fn cubes(n: u32) {
    cell::<Cubes, Timed<Cubes>>(
        || CubesArgs { n, scene: 0 },
        |_| {},
        |_| {},
        |_| {},
        |_| {},
    );
}

fn forest(trees: u32, k: Kind) {
    let edit: fn(&mut Sim<Forest>) = if k == Kind::Fell { fell_one } else { |_| {} };
    let edit_timed: fn(&mut Sim<Timed<Forest>>) = if k == Kind::Fell {
        fell_one
    } else {
        |_| {}
    };
    cell::<Forest, Timed<Forest>>(
        || forest_options(trees),
        |d| forest_start(d, k),
        |d| forest_start(d, k),
        edit,
        edit_timed,
    );
}

/// The time to save a cubes world of `entities` entities and to restore that save
/// after one more tick.
fn checkpoint(entities: u32) {
    let mut d = Driver::<Cubes>::new(CubesArgs {
        n: entities - 2,
        scene: 0,
    });
    assert_eq!(d.sim.world().len() as u32, entities);
    d.ticks(10, &mut |_| {});
    let (mut save, mut restore, mut bytes) = (Vec::new(), Vec::new(), 0);
    for i in 0..WARM + MEASURED {
        let start = Instant::now();
        let saved = d.sim.save().expect("the cubes world saves");
        let saving = start.elapsed().as_nanos();
        d.tick();
        let start = Instant::now();
        d.sim.restore(&saved).expect("the save restores");
        let restoring = start.elapsed().as_nanos();
        // A restore starts a new host epoch: this advance sets it and runs nothing.
        assert_eq!(d.sim.advance(d.now, Clock::Live), 0);
        if i >= WARM {
            save.push(saving);
            restore.push(restoring);
        }
        bytes = saved.len();
    }
    line("save", save);
    line("restore", restore);
    line("bytes", [bytes]);
}

fn pos(label: &str, v: Vec3) {
    println!("pos {label} {} {} {}", v.x, v.y, v.z);
}

fn quat(label: &str, q: Quat) {
    println!("quat {label} {} {} {} {}", q.x, q.y, q.z, q.w);
}

/// The fixed script: 600 ticks. Cubes turn; the forest walks east for 300 day
/// ticks and 300 night ticks.
fn agree_cubes(n: u32) {
    let mut d = Driver::<Cubes>::new(CubesArgs { n, scene: 0 });
    d.ticks(600, &mut |_| {});
    let w = d.sim.world();
    for (i, (_, (_, t))) in w.query::<(&Spin, &Transform)>().iter().enumerate() {
        quat(&format!("cube{i}"), t.rotation);
    }
    let camera = w.resolve("camera").unwrap();
    pos("camera", w.require::<Transform>(camera).position);
    quat("camera", w.require::<Transform>(camera).rotation);
}

fn agree_forest(trees: u32) {
    let mut d = Driver::<Forest>::new(forest_options(trees));
    d.sim.key_down("KeyD");
    d.ticks(300, &mut |_| {});
    d.sim.world_mut().resource_mut::<Cycle>().t = DAY + 1.0;
    d.ticks(300, &mut |_| {});
    let w = d.sim.world();
    let at = |name: &str| w.require::<Transform>(w.resolve(name).unwrap()).position;
    for name in ["player", "camera", "flashlight", "sun", "deer", "flame"] {
        pos(name, at(name));
    }
    for (i, (_, (t, _))) in w.query::<(&Transform, &Wolf)>().iter().enumerate() {
        pos(&format!("wolf{i}"), t.position);
    }
    for (i, (_, (t, _))) in w.query::<(&Transform, &Child)>().iter().enumerate() {
        pos(&format!("child{i}"), t.position);
    }
    let p = w.require::<Player>(w.resolve("player").unwrap());
    let deer = w.require::<Deer>(w.resolve("deer").unwrap());
    let c = *w.resource::<Cycle>();
    let f = *w.resource::<Fire>();
    println!(
        "scalar health {} hunger {} battery {} cycle {} fuel {} deer_heading {} items {} trees {}",
        p.health,
        p.hunger,
        p.battery,
        c.t,
        f.fuel,
        deer.heading,
        w.count::<Item>(|_| true),
        w.resource::<Grove>().standing,
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize| -> u32 { args[i].parse().expect("a count") };
    match args.first().map(String::as_str) {
        Some("cubes") => cubes(number(1)),
        Some("forest") => forest(number(1), kind(&args[2])),
        Some("checkpoint") => checkpoint(number(1)),
        Some("agree-cubes") => agree_cubes(number(1)),
        Some("agree-forest") => agree_forest(number(1)),
        _ => panic!(
            "usage: cubes <n> | forest <trees> <day|night|fell> | checkpoint <entities> | \
             agree-cubes <n> | agree-forest <trees>"
        ),
    }
}
