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
use garden_logic::farm::Farm as GardenFarm;
use garden_logic::garden::{
    Census as GardenCensus, Due as GardenDue, Fruit as GardenFruit, GardenClock,
    Plant as GardenPlant, Schedule as GardenSchedule, Sky as GardenSky,
    Weather as GardenWeather,
};
use garden_logic::shop::Shop as GardenShop;
use garden_logic::{Garden, Options as GardenOptions};
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::time::Instant;

const WARM: usize = 100;
const MEASURED: usize = 300;

/// A game run as `G` is, with its `tick` inside a span of exact2's own instrument,
/// so the spans separate the game's logic from what the engine does around it.
struct Timed<G>(PhantomData<G>);

impl<G: Game> Game for Timed<G> {
    const ID: &'static str = G::ID;
    const HZ: u32 = G::HZ;
    const STREAMED: &'static [&'static str] = G::STREAMED;
    const LEVEL: Option<exact_game::asset::Level> = G::LEVEL;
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
        let sim = Sim::<G>::new(args).expect("the game starts");
        Self::from_sim(sim)
    }

    fn from_sim(mut sim: Sim<G>) -> Self {
        sim.advance(0.0, Clock::Live);
        Driver { sim, now: 0.0 }
    }

    /// One tick on the live clock, as `scale.rs` runs one; its nanoseconds.
    fn tick(&mut self) -> u128 {
        self.now += 1000.0 / f64::from(G::HZ);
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

fn garden_driver<G: Game<Args = GardenOptions>>() -> Driver<G> {
    let mut sim = Sim::<G>::new(GardenOptions {
        seed: 7,
        ..GardenOptions::default()
    })
    .expect("the garden starts loading");
    sim.asset(
        "garden.level.json",
        Some(include_bytes!(env!("GARDEN_LEVEL"))),
    )
    .expect("the garden balance loads");
    Driver::from_sim(sim)
}

#[derive(Clone, Copy)]
enum GardenState {
    Growing,
    Settled,
}

impl GardenState {
    fn parse(value: &str) -> GardenState {
        match value {
            "growing" => GardenState::Growing,
            "settled" => GardenState::Settled,
            other => panic!("no garden state `{other}`: growing or settled"),
        }
    }

    fn ticks(self) -> usize {
        match self {
            GardenState::Growing => 15 * 30,
            GardenState::Settled => 2 * 600 * 30,
        }
    }
}

fn begin_garden<G: Game<Args = GardenOptions>>(plants: u32, state: GardenState) -> Driver<G> {
    begin_garden_ticks::<G>(plants, state.ticks())
}

fn begin_garden_ticks<G: Game<Args = GardenOptions>>(plants: u32, ticks: usize) -> Driver<G> {
    let mut driver = garden_driver::<G>();
    driver.sim.post(&format!("fill {plants}"));
    driver.tick();
    let ran = driver.sim.run(ticks as f64 * 1000.0 / 30.0);
    assert_eq!(ran as usize, ticks);
    driver.now = driver.sim.world().tick() as f64 * 1000.0 / 30.0;
    driver
}

fn garden_tick(ms: u64) -> u64 {
    ms.saturating_mul(30).div_ceil(1000)
}

fn garden_growth_peak(driver: &Driver<Garden>) -> (u64, u32) {
    let mut by_tick = BTreeMap::<u64, u32>::new();
    for (_, plant) in driver.sim.world().query::<&GardenPlant>().iter() {
        for stage in 1..=4 {
            let at = plant.planted + plant.grow_ms * stage / 4;
            *by_tick.entry(garden_tick(at)).or_default() += 1;
        }
    }
    by_tick
        .into_iter()
        .fold((0, 0), |peak, next| if next.1 > peak.1 { next } else { peak })
}

fn garden_weather_tick(driver: &Driver<Garden>) -> u64 {
    driver
        .sim
        .world()
        .resource::<GardenSchedule>()
        .heap
        .iter()
        .filter_map(|entry| (entry.due == GardenDue::Weather).then_some(garden_tick(entry.at)))
        .min()
        .expect("the first weather change is scheduled")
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

#[derive(Clone, Copy)]
struct GardenEventTotals {
    processed: u64,
    ripe: u32,
    weather: u32,
    restocks: u32,
}

fn garden_event_totals<G: Game>(driver: &Driver<G>) -> GardenEventTotals {
    let world = driver.sim.world();
    GardenEventTotals {
        processed: world.resource::<GardenSchedule>().processed,
        ripe: world.resource::<GardenCensus>().ripe,
        weather: world.resource::<GardenWeather>().events,
        restocks: world.resource::<GardenShop>().restocks,
    }
}

fn garden_totals_between(
    before: GardenEventTotals,
    after: GardenEventTotals,
) -> GardenEventCounts {
    let fruit = after.ripe.checked_sub(before.ripe).expect("ripe fruit do not go backwards");
    let weather = after
        .weather
        .checked_sub(before.weather)
        .expect("weather changes do not go backwards");
    let restocks = after
        .restocks
        .checked_sub(before.restocks)
        .expect("market restocks do not go backwards");
    let classified = u64::from(fruit) + u64::from(weather) + u64::from(restocks);
    let processed = after
        .processed
        .checked_sub(before.processed)
        .expect("scheduled work does not go backwards");
    GardenEventCounts {
        plants: processed
            .checked_sub(classified)
            .and_then(|n| u32::try_from(n).ok())
            .expect("the day's growth count fits"),
        fruit,
        weather,
        restocks,
    }
}

fn checked_garden_tick<G: Game>(driver: &mut Driver<G>) -> (u128, GardenEventCounts) {
    let before = garden_event_totals(driver);
    let elapsed = driver.tick();
    (
        elapsed,
        garden_totals_between(before, garden_event_totals(driver)),
    )
}

fn timed_garden_tick(driver: &mut Driver<Timed<Garden>>) -> (f64, BTreeMap<String, f64>) {
    driver.sim.measure_spans(clock, true);
    let whole = driver.tick() as f64;
    let json = driver.sim.spans_json(None);
    let total = &json[json.find("\"tickMs\":").expect("spans report a tick")..];
    let mut phases = BTreeMap::new();
    phases.insert("whole".into(), whole);
    let spanned = field(&total[..total.find('}').unwrap()], "p50") * 1e6;
    phases.insert("spanned".into(), spanned);
    phases.insert("outside_tick".into(), whole - spanned);
    let spans = &json[json.find("\"spans\":[").unwrap()..];
    for record in spans.split("{\"name\":").skip(1) {
        let name = record[1..record[1..].find('"').unwrap() + 1].to_string();
        phases.insert(format!("span:{name}"), field(record, "p50") * 1e6);
    }
    (whole, phases)
}

fn garden(plants: u32, state: GardenState) {
    const IDLE_WARM: usize = 2;
    const IDLE_MEASURED: usize = 10;
    const LARGE_IDLE_WARM: usize = 1;
    const LARGE_IDLE_MEASURED: usize = 3;
    const HOST_WARM: usize = 64;
    const HOST_MEASURED: usize = 64;
    let (warm, measured) = if plants == 65_536 {
        (LARGE_IDLE_WARM, LARGE_IDLE_MEASURED)
    } else {
        (IDLE_WARM, IDLE_MEASURED)
    };
    let mut first = Vec::with_capacity(measured);
    let mut steady = Vec::with_capacity(measured * HOST_MEASURED);
    let mut entities = 0;
    for i in 0..warm + measured {
        let mut driver = begin_garden::<Garden>(plants, state);
        let (elapsed, counts) = checked_garden_tick(&mut driver);
        assert_eq!(counts, GardenEventCounts::default(), "first idle step held an event");
        for _ in 1..HOST_WARM {
            let (_, counts) = checked_garden_tick(&mut driver);
            assert_eq!(counts, GardenEventCounts::default(), "idle warm-up held an event");
        }
        entities = driver.sim.world().len();
        if i >= warm {
            first.push(elapsed);
            for _ in 0..HOST_MEASURED {
                let (elapsed, counts) = checked_garden_tick(&mut driver);
                assert_eq!(counts, GardenEventCounts::default(), "steady idle step held an event");
                steady.push(elapsed);
            }
        }
    }
    line("idle_worlds", [measured]);
    line("first", first);
    line("steady", steady);
    line("entities", [entities]);

    let mut first_phases = BTreeMap::<String, Vec<f64>>::new();
    let mut steady_phases = BTreeMap::<String, Vec<f64>>::new();
    for i in 0..warm + measured {
        let mut timed = begin_garden::<Timed<Garden>>(plants, state);
        let before = garden_event_totals(&timed);
        let (_, phases) = timed_garden_tick(&mut timed);
        assert_eq!(
            garden_totals_between(before, garden_event_totals(&timed)),
            GardenEventCounts::default(),
            "first idle phase held an event"
        );
        for _ in 1..HOST_WARM {
            let (_, counts) = checked_garden_tick(&mut timed);
            assert_eq!(counts, GardenEventCounts::default(), "idle phase warm-up held an event");
        }
        if i >= warm {
            for (name, value) in phases {
                first_phases.entry(name).or_default().push(value);
            }
            for _ in 0..HOST_MEASURED {
                let before = garden_event_totals(&timed);
                let (_, phases) = timed_garden_tick(&mut timed);
                assert_eq!(
                    garden_totals_between(before, garden_event_totals(&timed)),
                    GardenEventCounts::default(),
                    "steady idle phase held an event"
                );
                for (name, value) in phases {
                    steady_phases.entry(name).or_default().push(value);
                }
            }
        }
    }
    for (prefix, phases) in [("first", first_phases), ("steady", steady_phases)] {
        for (name, times) in phases {
            line(&format!("{prefix}_phase:{name}"), [median(times)]);
        }
    }
}

fn garden_checkpoint(plants: u32, state: GardenState) {
    const IO_WARM: usize = 10;
    const IO_MEASURED: usize = 30;
    let mut driver = begin_garden::<Garden>(plants, state);
    let (mut save, mut restore, mut bytes) = (Vec::new(), Vec::new(), 0);
    for i in 0..IO_WARM + IO_MEASURED {
        let start = Instant::now();
        let saved = driver.sim.save().expect("the garden saves");
        let saving = start.elapsed().as_nanos();
        driver.tick();
        let start = Instant::now();
        driver.sim.restore(&saved).expect("the garden restores");
        let restoring = start.elapsed().as_nanos();
        assert_eq!(driver.sim.advance(driver.now, Clock::Live), 0);
        if i >= IO_WARM {
            save.push(saving);
            restore.push(restoring);
        }
        bytes = saved.len();
    }
    line("save", save);
    line("restore", restore);
    line("bytes", [bytes]);
}

const GARDEN_EVENT_WARM: usize = 10;
const GARDEN_EVENT_MEASURED: usize = 30;
const LARGE_GARDEN_EVENT_WARM: usize = 2;
const LARGE_GARDEN_EVENT_MEASURED: usize = 6;
const GARDEN_DAY_TICKS: usize = 600 * 30;
const GARDEN_EVENT_HOST_WARM: usize = 64;

fn garden_event_samples(plants: u32) -> (usize, usize) {
    if plants == 65_536 {
        (LARGE_GARDEN_EVENT_WARM, LARGE_GARDEN_EVENT_MEASURED)
    } else {
        (GARDEN_EVENT_WARM, GARDEN_EVENT_MEASURED)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct GardenEventCounts {
    plants: u32,
    fruit: u32,
    weather: u32,
    restocks: u32,
}

struct BeforeGardenEvent {
    plants: BTreeMap<u32, u8>,
    ripe: u32,
    weather: u32,
    restocks: u32,
}

fn before_garden_event<G: Game>(driver: &Driver<G>) -> BeforeGardenEvent {
    let world = driver.sim.world();
    BeforeGardenEvent {
        plants: world
            .query::<&GardenPlant>()
            .iter()
            .map(|(entity, plant)| (entity.index(), plant.stage))
            .collect(),
        ripe: world.resource::<GardenCensus>().ripe,
        weather: world.resource::<GardenWeather>().events,
        restocks: world.resource::<GardenShop>().restocks,
    }
}

fn after_garden_event<G: Game>(driver: &Driver<G>, before: &BeforeGardenEvent) -> GardenEventCounts {
    let world = driver.sim.world();
    let mut counts = GardenEventCounts {
        weather: world
            .resource::<GardenWeather>()
            .events
            .checked_sub(before.weather)
            .expect("weather changes do not go backwards"),
        restocks: world
            .resource::<GardenShop>()
            .restocks
            .checked_sub(before.restocks)
            .expect("market restocks do not go backwards"),
        fruit: world
            .resource::<GardenCensus>()
            .ripe
            .checked_sub(before.ripe)
            .expect("ripe fruit do not go backwards"),
        ..GardenEventCounts::default()
    };
    counts.plants = world
        .query::<&GardenPlant>()
        .iter()
        .filter(|(entity, plant)| {
            before
                .plants
                .get(&entity.index())
                .is_some_and(|stage| *stage != plant.stage)
        })
        .count() as u32;
    counts
}

#[derive(Default)]
struct GardenPhaseSamples {
    whole: Vec<f64>,
    spanned: Vec<f64>,
    outside: Vec<f64>,
    spans: BTreeMap<String, Vec<f64>>,
}

struct GardenEventReading {
    samples: Vec<u128>,
    counts: GardenEventCounts,
    phases: GardenPhaseSamples,
}

fn garden_event_tick_with_samples(
    plants: u32,
    at: u64,
    preceding: bool,
    sample_counts: (usize, usize),
) -> GardenEventReading {
    let selected = at
        .checked_sub(u64::from(preceding))
        .expect("an event has a preceding tick");
    let ticks_before = selected
        .checked_sub(GARDEN_EVENT_HOST_WARM as u64 + 2)
        .expect("an event follows ordinary host steps");
    let (warm, measured) = sample_counts;
    let mut samples = Vec::with_capacity(measured);
    let mut phases = GardenPhaseSamples::default();
    let mut event = None;
    for i in 0..warm + measured {
        let mut driver = begin_garden_ticks::<Garden>(plants, ticks_before as usize);
        driver.ticks(GARDEN_EVENT_HOST_WARM, &mut |_| {});
        assert_eq!(driver.sim.world().tick() + 1, selected);
        let state = before_garden_event(&driver);
        let elapsed = driver.tick();
        let counts = after_garden_event(&driver, &state);
        assert!(event.is_none_or(|expected| expected == counts));
        event = Some(counts);
        if i >= warm {
            samples.push(elapsed);
        }

        let mut timed = begin_garden_ticks::<Timed<Garden>>(plants, ticks_before as usize);
        timed.ticks(GARDEN_EVENT_HOST_WARM, &mut |_| {});
        assert_eq!(timed.sim.world().tick() + 1, selected);
        let state = before_garden_event(&timed);
        timed.sim.measure_spans(clock, true);
        let whole = timed.tick() as f64;
        assert_eq!(after_garden_event(&timed, &state), counts);
        if i >= warm {
            let json = timed.sim.spans_json(None);
            let total = &json[json.find("\"tickMs\":").expect("spans report a tick")..];
            let tick_ns = field(&total[..total.find('}').unwrap()], "p50") * 1e6;
            phases.whole.push(whole);
            phases.spanned.push(tick_ns);
            phases.outside.push(whole - tick_ns);
            let spans = &json[json.find("\"spans\":[").unwrap()..];
            for record in spans.split("{\"name\":").skip(1) {
                let name = record[1..record[1..].find('"').unwrap() + 1].to_string();
                phases
                    .spans
                    .entry(name)
                    .or_default()
                    .push(field(record, "p50") * 1e6);
            }
        }
    }
    GardenEventReading {
        samples,
        counts: event.expect("an event sample ran"),
        phases,
    }
}

fn garden_event_tick(plants: u32, at: u64, preceding: bool) -> GardenEventReading {
    garden_event_tick_with_samples(plants, at, preceding, garden_event_samples(plants))
}

fn print_garden_event(name: &str, reading: GardenEventReading) {
    line(&format!("{name}_plants"), [reading.counts.plants]);
    line(&format!("{name}_fruit"), [reading.counts.fruit]);
    line(&format!("{name}_weather"), [reading.counts.weather]);
    line(&format!("{name}_restocks"), [reading.counts.restocks]);
    line(name, reading.samples);
    line(
        &format!("{name}_phase:whole"),
        [median(reading.phases.whole)],
    );
    line(
        &format!("{name}_phase:spanned"),
        [median(reading.phases.spanned)],
    );
    line(
        &format!("{name}_phase:outside_tick"),
        [median(reading.phases.outside)],
    );
    for (span, values) in reading.phases.spans {
        line(&format!("{name}_phase:span:{span}"), [median(values)]);
    }
}

#[derive(Default)]
struct GardenDayReading {
    total: u128,
    weather_time: u128,
    growth_ticks: u32,
    plants: u64,
    fruit: u64,
    restocks: u64,
    weather: u64,
}

fn garden_day(plants: u32) -> GardenDayReading {
    let mut driver = begin_garden_ticks::<Garden>(plants, 0);
    let mut reading = GardenDayReading::default();
    for _ in 0..GARDEN_DAY_TICKS {
        let (elapsed, counts) = checked_garden_tick(&mut driver);
        reading.total += elapsed;
        if counts.weather > 0 {
            reading.weather_time += elapsed;
        }
        reading.growth_ticks += u32::from(counts.plants > 0);
        reading.plants += u64::from(counts.plants);
        reading.fruit += u64::from(counts.fruit);
        reading.restocks += u64::from(counts.restocks);
        reading.weather += u64::from(counts.weather);
    }
    reading
}

fn print_garden_day(reading: GardenDayReading) {
    line("day", [reading.total]);
    line(
        "day_without_weather",
        [reading.total.saturating_sub(reading.weather_time)],
    );
    line("day_weather_time", [reading.weather_time]);
    line("day_growth_ticks", [reading.growth_ticks]);
    line("day_plants", [reading.plants]);
    line("day_fruit", [reading.fruit]);
    line("day_restocks", [reading.restocks]);
    line("day_weather", [reading.weather]);
}

fn garden_work(plants: u32, preceding: bool) {
    let initial = begin_garden_ticks::<Garden>(plants, 0);
    let (growth_tick, growth_plants) = garden_growth_peak(&initial);
    let weather_tick = garden_weather_tick(&initial);

    let growth = garden_event_tick(plants, growth_tick + 1, preceding);
    if !preceding {
        assert_eq!(growth.counts.plants, growth_plants);
    }
    let weather = garden_event_tick(plants, weather_tick + 1, preceding);

    line("event_samples", [garden_event_samples(plants).1]);
    line("growth_tick", [growth_tick]);
    line("weather_tick", [weather_tick]);
    print_garden_event("growth", growth);
    print_garden_event("weather", weather);

    print_garden_day(garden_day(plants));
}

fn garden_sky(sky: GardenSky) -> u64 {
    match sky {
        GardenSky::Clear => 0,
        GardenSky::Rain => 1,
        GardenSky::Snow => 2,
        GardenSky::Storm => 3,
    }
}

fn agree_garden(plants: u32, state: GardenState) {
    let driver = begin_garden::<Garden>(plants, state);
    let world = driver.sim.world();
    let mut plant_counts = BTreeMap::<(u8, u8), u64>::new();
    for (_, plant) in world.query::<&GardenPlant>().iter() {
        *plant_counts.entry((plant.kind, plant.stage)).or_default() += 1;
    }
    let mut fruit_counts = BTreeMap::<(u8, bool), u64>::new();
    for (_, fruit) in world.query::<&GardenFruit>().iter() {
        *fruit_counts.entry((fruit.kind, fruit.ripe)).or_default() += 1;
    }
    let farm = world.resource::<GardenFarm>();
    let weather = world.resource::<GardenWeather>();
    let shop = world.resource::<GardenShop>();
    let census = world.resource::<GardenCensus>();
    let now = world.tick() + world.resource::<GardenClock>().offline_ms * 30 / 1000;
    line("garden:size", [u64::from(farm.size)]);
    line("garden:day", [now / (600 * 30)]);
    line("garden:day_tick", [now % (600 * 30)]);
    line("garden:weather", [garden_sky(weather.sky)]);
    line("garden:weather_changes", [u64::from(weather.events)]);
    line("garden:market_restocks", [u64::from(shop.restocks)]);
    line("garden:coins", [farm.sheckles]);
    line("garden:plants", [u64::from(census.plants)]);
    line("garden:fruit", [u64::from(census.fruit)]);
    for kind in 0..farm.seeds.len() as u8 {
        for stage in 0..=4 {
            line(
                &format!("garden:plants:{kind}:{stage}"),
                [plant_counts.get(&(kind, stage)).copied().unwrap_or(0)],
            );
        }
        for ripe in [false, true] {
            line(
                &format!("garden:fruit:{kind}:{}", u8::from(ripe)),
                [fruit_counts.get(&(kind, ripe)).copied().unwrap_or(0)],
            );
        }
    }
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
        Some("garden") => garden(number(1), GardenState::parse(&args[2])),
        Some("garden-work") => garden_work(number(1), false),
        Some("garden-work-seeded") => garden_work(number(1), true),
        Some("garden-checkpoint") => {
            garden_checkpoint(number(1), GardenState::parse(&args[2]))
        }
        Some("agree-cubes") => agree_cubes(number(1)),
        Some("agree-forest") => agree_forest(number(1)),
        Some("agree-garden") => agree_garden(number(1), GardenState::parse(&args[2])),
        _ => panic!(
            "usage: cubes <n> | forest <trees> <day|night|fell> | garden <n> <state> | garden-work <n> | garden-work-seeded <n> | \
             checkpoint <entities> | garden-checkpoint <n> <state> | agree-cubes <n> | \
             agree-forest <trees> | agree-garden <n> <state>"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_preceding_growth_step_observes_zero_advanced_plants() {
        let initial = begin_garden_ticks::<Garden>(100, 0);
        let (growth_tick, _) = garden_growth_peak(&initial);
        let reading = garden_event_tick_with_samples(100, growth_tick + 1, true, (0, 1));
        assert_eq!(reading.counts.plants, 0);
    }
}
