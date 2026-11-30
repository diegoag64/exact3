//! The tables: each cell as both engines read it, three runs interleaved, with the
//! margins fixed before the run, each met or missed. Agreement is checked first: a
//! cell whose ports disagree prints no timing.

use crate::agree;
use crate::cubes::CubesArgs;
use crate::forest::Options;
use crate::garden::{self, State as GardenState};
use crate::stats::{median, parse, quartiles, Lines};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

/// The sizes `run` reads.
pub const CUBES: [u32; 4] = [1_000, 8_000, 64_000, 128_000];
pub const TREES: [u32; 4] = [1_000, 5_000, 20_000, 100_000];
pub const KINDS: [&str; 3] = ["day", "night", "fell"];
pub const CHECKPOINTS: [u32; 2] = [8_572, 64_000];

/// exact3's tick at most this share of exact2's, at these cube counts.
pub const CUBES_MARGIN: (f64, [u32; 2]) = (2.0 / 3.0, [64_000, 128_000]);
/// exact3's steady tick (day and night) at most exact2's, at every size.
pub const STEADY_MARGIN: f64 = 1.0;
/// A few edits in a large world: exact3's day, night and fell ticks at most this
/// share of exact2's, at these tree counts.
pub const FEED_MARGIN: (f64, [u32; 2]) = (0.5, [20_000, 100_000]);
/// The forest's count law: each kind of tick writes and propagates the same rows
/// at every size (the edits do not grow with the trees: at most 19 transforms
/// move a tick, and a fell despawns one tree), and at most these.
pub const FEED_WRITTEN: f64 = 64.0;
pub const FEED_PROPAGATED: f64 = 24.0;
/// exact3's checkpoint and restore at most this share of exact2's save and restore.
pub const CHECKPOINT_MARGIN: f64 = 0.1;

fn read(dir: &Path, name: &str) -> Option<Lines> {
    std::fs::read_to_string(dir.join(name))
        .ok()
        .map(|t| parse(&t))
}

/// Every run of one engine's cell, pooled by line name.
struct Runs {
    runs: Vec<Lines>,
}

impl Runs {
    fn read(dir: &Path, engine: &str, cell: &str) -> Option<Runs> {
        let runs: Vec<Lines> = (1..=3)
            .filter_map(|k| read(dir, &format!("{engine}-{cell}-run{k}.txt")))
            .collect();
        (!runs.is_empty()).then_some(Runs { runs })
    }

    fn pooled(&self, name: &str) -> Vec<f64> {
        let lines = self.runs.iter().filter_map(|r| r.get(name));
        lines.flatten().copied().collect()
    }

    fn quartiles(&self, name: &str) -> Option<[f64; 3]> {
        let v = self.pooled(name);
        (!v.is_empty()).then(|| quartiles(&v))
    }

    /// The median over runs of a line read once a run.
    fn one(&self, name: &str) -> Option<f64> {
        let v: Vec<f64> = self
            .runs
            .iter()
            .filter_map(|r| r.get(name)?.first().copied())
            .collect();
        (!v.is_empty()).then(|| median(&v))
    }

    fn constant(&self, name: &str) -> Result<u64, String> {
        let values = self.pooled(name);
        let Some(&first) = values.first() else {
            return Err(format!("{name} was not counted"));
        };
        if first < 0.0 || first.fract() != 0.0 || values.iter().any(|value| *value != first) {
            return Err(format!("{name} was not one repeatable integer: {values:?}"));
        }
        Ok(first as u64)
    }

    fn run_medians(&self, name: &str) -> String {
        let each: Vec<String> = self
            .runs
            .iter()
            .filter_map(|r| r.get(name).filter(|v| !v.is_empty()))
            .map(|v| us(median(v)))
            .collect();
        each.join(" / ")
    }

    /// The phases a run printed, by name, as medians over runs.
    fn phases(&self) -> Vec<(String, f64)> {
        let names = self.runs[0].keys().filter(|k| k.starts_with("phase:"));
        names
            .filter_map(|k| Some((k["phase:".len()..].to_string(), self.one(k)?)))
            .collect()
    }
}

fn load_runs(dir: &Path, cell: &str) -> Option<Runs> {
    let runs: Vec<Lines> = (1..=5)
        .filter_map(|run| read(dir, &format!("load-{cell}-run{run}.txt")))
        .collect();
    (!runs.is_empty()).then_some(Runs { runs })
}

fn loads(dir: &Path, cell: &str) -> String {
    let Some(loads) = load_runs(dir, cell) else {
        return "load not recorded".into();
    };
    let before = loads.one("before_load").unwrap_or(f64::NAN);
    let after = loads.one("after_load").unwrap_or(f64::NAN);
    let attempts = loads.pooled("attempt").into_iter().fold(0.0, f64::max);
    let quiet = loads.pooled("quiet").into_iter().all(|value| value == 1.0);
    let mark = if quiet {
        if attempts > 1.0 {
            format!("quiet after {attempts:.0}")
        } else {
            "quiet".into()
        }
    } else {
        format!("**not quiet after {attempts:.0}**")
    };
    format!("{before:.2}→{after:.2} ({mark})")
}

fn us(ns: f64) -> String {
    match ns {
        n if n >= 100_000.0 => format!("{:.0}", n / 1e3),
        n if n >= 10_000.0 => format!("{:.1}", n / 1e3),
        n => format!("{:.2}", n / 1e3),
    }
}

fn spread(q: [f64; 3]) -> String {
    format!("{} ({}–{})", us(q[1]), us(q[0]), us(q[2]))
}

fn spread_ms(q: [f64; 3]) -> String {
    format!("{:.2} ({:.2}–{:.2})", q[1] / 1e6, q[0] / 1e6, q[2] / 1e6)
}

/// One margin's outcome.
pub struct Verdict {
    pub margin: String,
    pub met: bool,
    pub reading: String,
}

fn verdict(margin: &str, met: bool, reading: String) -> Verdict {
    Verdict {
        margin: margin.into(),
        met,
        reading,
    }
}

/// Checks every cell's agreement; the first disagreement is the error.
fn agreement(dir: &Path, out: &mut String) -> Result<(), String> {
    writeln!(out, "## Agreement after the fixed 600-tick script\n").unwrap();
    writeln!(out, "Tolerances, fixed before the run: a unit quaternion's components within {:e} (either sign), coordinates within {:e} m, scalars within {:e} of their size.\n", agree::ROTATION, agree::POSITION, agree::SCALAR).unwrap();
    writeln!(out, "| cell | values compared | largest rotation difference | largest position difference (m) | largest scalar difference |").unwrap();
    writeln!(out, "|---|---|---|---|---|").unwrap();
    let mut cells = 0;
    for (cell, exact3) in CUBES
        .iter()
        .map(|&n| {
            (
                format!("cubes-{n}"),
                Box::new(move || {
                    agree::cubes(CubesArgs {
                        n,
                        ..CubesArgs::default()
                    })
                }) as Box<dyn Fn() -> String>,
            )
        })
        .chain(TREES.iter().map(|&trees| {
            let options = Options {
                trees,
                ..Options::default()
            };
            (
                format!("forest-{trees}"),
                Box::new(move || agree::forest(options)) as Box<dyn Fn() -> String>,
            )
        }))
    {
        let Ok(exact2) = std::fs::read_to_string(dir.join(format!("agree-exact2-{cell}.txt")))
        else {
            continue;
        };
        let a = agree::compare(&exact2, &exact3()).map_err(|e| format!("{cell}: {e}"))?;
        cells += 1;
        writeln!(
            out,
            "| {cell} | {} | {:.1e} | {:.1e} | {:.1e} |",
            a.compared, a.rotation, a.position, a.scalar
        )
        .unwrap();
    }
    if cells == 0 {
        return Err("no agreement was read: run the `agree` step".into());
    }
    writeln!(out).unwrap();
    Ok(())
}

fn ratio_line(e2: f64, e3: f64) -> String {
    format!("{:.2}", e3 / e2)
}

fn phases(runs: &Runs) -> String {
    let p = runs.phases();
    let shown: Vec<String> = p
        .iter()
        .filter(|(name, _)| name != "whole" && name != "spanned")
        .map(|(name, v)| format!("{} {}", name.trim_start_matches("span:"), us(*v)))
        .collect();
    shown.join("; ")
}

fn named_phases(runs: &Runs, prefix: &str) -> String {
    let start = format!("{prefix}_phase:");
    runs.runs[0]
        .keys()
        .filter(|name| name.starts_with(&start))
        .filter_map(|name| {
            let value = runs.one(name)?;
            Some(format!("{} {}", &name[start.len()..], us(value)))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn counts(dir: &Path, cell: &str) -> Option<Lines> {
    read(dir, &format!("count-{cell}.txt"))
}

fn count(c: &Lines, name: &str) -> f64 {
    c.get(&format!("count:{name}"))
        .and_then(|v| v.first().copied())
        .unwrap_or(f64::NAN)
}

fn garden_sections(dir: &Path) -> (String, BTreeMap<u32, String>) {
    let mut out = String::new();
    let mut refused = BTreeMap::new();
    writeln!(out, "## Garden agreement (checked before timing)\n").unwrap();
    writeln!(out, "Compared exactly: plants by kind and stage, fruit by kind and ripeness, coins, day and tick within the day, market restocks, and garden size. Weather and its change count, per-fruit weight, and mutations are omitted because the predecessor consumes one sequential random stream while Plant Life addresses each chance by purpose, entity and garden tick. None of the compared quantities follows from the weather in this fixed script.\n").unwrap();
    writeln!(
        out,
        "| plants | state | quantities | verdict | differences |"
    )
    .unwrap();
    writeln!(out, "|---|---|---|---|---|").unwrap();
    for plants in garden::SIZES {
        for state in [GardenState::Growing, GardenState::Settled] {
            let cell = format!("garden-{plants}-{}", state.name());
            let exact2 = std::fs::read_to_string(dir.join(format!("agree-exact2-{cell}.txt")));
            let exact3 = std::fs::read_to_string(dir.join(format!("agree-exact3-{cell}.txt")));
            let (quantities, verdict, difference) = match (exact2, exact3) {
                (Ok(exact2), Ok(exact3)) => match garden::compare(&exact2, &exact3) {
                    Ok(agreement) => (agreement.compared.to_string(), "agrees", String::new()),
                    Err(difference) => {
                        refused.entry(plants).or_insert_with(|| difference.clone());
                        ("105".into(), "**differs**", difference)
                    }
                },
                _ => {
                    let difference = "agreement step not run".to_string();
                    refused.entry(plants).or_insert_with(|| difference.clone());
                    ("—".into(), "not run", difference)
                }
            };
            writeln!(
                out,
                "| {plants} | {} | {quantities} | {verdict} | {difference} |",
                state.name()
            )
            .unwrap();
        }
    }
    writeln!(out).unwrap();
    if let Some((plants, difference)) = refused.iter().next() {
        out = format!(
            "## First finding\n\nThe {plants}-plant garden differs after the fixed script: {difference}. No timing was taken for either state at that size.\n\n{out}"
        );
    }
    (out, refused)
}

fn garden_table(dir: &Path, refused: &BTreeMap<u32, String>) -> String {
    let mut out = String::new();
    writeln!(out, "## garden steady step (µs; each independent presented world runs 64 ordinary host steps, then all of the next 64 are pooled; 10 measured worlds after 2 warm-up through 10,000 plants and 3 after 1 warm-up at 65,536; three process runs pooled)\n").unwrap();
    writeln!(out, "Every retained steady step is asserted to hold no scheduled stage change, ripening, restock or weather event. Stepped turns smooth growth off through the player's `smooth` action on the fill tick; as played leaves Drawn's default smooth growth on. Its median is a quiet tick; plants sharing a drawn-step threshold wake together. The mean, largest sample and count over 100 µs include those wakes.\n").unwrap();
    writeln!(out, "| plants | state | predecessor, stepped | this engine, stepped | stepped ratio | this engine, as played | played mean | played largest | played over 100 µs / samples | predecessor phases | this engine stepped phases | this engine played phases | one-minute load | status |").unwrap();
    writeln!(
        out,
        "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    )
    .unwrap();
    for plants in garden::SIZES {
        for state in [GardenState::Growing, GardenState::Settled] {
            let name = state.name();
            if let Some(status) = refused.get(&plants) {
                writeln!(
                    out,
                    "| {plants} | {name} | — | — | — | — | — | — | — | — | — | — | — | {status} |"
                )
                .unwrap();
                continue;
            }
            let cell = format!("garden-{plants}-{name}");
            match (
                Runs::read(dir, "exact2", &cell),
                Runs::read(dir, "exact3", &cell),
            ) {
                (Some(e2), Some(e3)) => {
                    let q2 = e2.quartiles("steady").unwrap();
                    let q3 = e3.quartiles("steady_stepped").unwrap();
                    let played = e3.pooled("steady_played");
                    writeln!(
                        out,
                        "| {plants} | {name} | {} | {} | {} | {} | {} | {} | {} / {} | {} | {} | {} | {} | measured |",
                        spread(q2),
                        spread(q3),
                        ratio_line(q2[1], q3[1]),
                        spread(quartiles(&played)),
                        us(played.iter().sum::<f64>() / played.len() as f64),
                        us(played.iter().copied().fold(0.0, f64::max)),
                        played.iter().filter(|ns| **ns > 100_000.0).count(),
                        played.len(),
                        named_phases(&e2, "steady"),
                        named_phases(&e3, "steady_stepped"),
                        named_phases(&e3, "steady_played"),
                        loads(dir, &cell)
                    )
                    .unwrap();
                }
                _ => writeln!(
                    out,
                    "| {plants} | {name} | — | — | — | — | — | — | — | — | — | — | — | not measured |"
                )
                .unwrap(),
            }
        }
    }
    writeln!(out).unwrap();
    writeln!(out, "## garden first step after bulk preparation and presentation (µs; one per independent world)\n").unwrap();
    writeln!(out, "| plants | state | predecessor, stepped | this engine, stepped | this engine, as played | predecessor phases | this engine stepped phases | this engine played phases | status |").unwrap();
    writeln!(out, "|---|---|---|---|---|---|---|---|---|").unwrap();
    for plants in garden::SIZES {
        for state in [GardenState::Growing, GardenState::Settled] {
            let name = state.name();
            if let Some(status) = refused.get(&plants) {
                writeln!(
                    out,
                    "| {plants} | {name} | — | — | — | — | — | — | {status} |"
                )
                .unwrap();
                continue;
            }
            let cell = format!("garden-{plants}-{name}");
            match (
                Runs::read(dir, "exact2", &cell),
                Runs::read(dir, "exact3", &cell),
            ) {
                (Some(e2), Some(e3)) => {
                    let q2 = e2.quartiles("first").unwrap();
                    let q3 = e3.quartiles("first_stepped").unwrap();
                    writeln!(
                        out,
                        "| {plants} | {name} | {} | {} | {} | {} | {} | {} | measured |",
                        spread(q2),
                        spread(q3),
                        spread(e3.quartiles("first_played").unwrap()),
                        named_phases(&e2, "first"),
                        named_phases(&e3, "first_stepped"),
                        named_phases(&e3, "first_played")
                    )
                    .unwrap();
                }
                _ => writeln!(
                    out,
                    "| {plants} | {name} | — | — | — | — | — | — | not measured |"
                )
                .unwrap(),
            }
        }
    }
    writeln!(out).unwrap();

    writeln!(out, "## garden durable save, load, checkpoint and restore (µs; 30 after 10 warm-up, three process runs pooled)\n").unwrap();
    writeln!(out, "The predecessor's native save omits presentation-flagged components, includes ordinary components such as meshes and materials written by `art::update`, and encodes row columns with run-length or dictionary choices. This engine's native save contains canonical packed saved components and resources and no looks.\n").unwrap();
    writeln!(out, "| plants | state | predecessor save | predecessor restore | predecessor bytes | this engine save | this engine load | this engine bytes | this engine checkpoint | this engine checkpoint restore | one-minute load | status |").unwrap();
    writeln!(out, "|---|---|---|---|---|---|---|---|---|---|---|---|").unwrap();
    for plants in garden::SIZES {
        for state in [GardenState::Growing, GardenState::Settled] {
            let name = state.name();
            if let Some(status) = refused.get(&plants) {
                writeln!(
                    out,
                    "| {plants} | {name} | — | — | — | — | — | — | — | — | — | {status} |"
                )
                .unwrap();
                continue;
            }
            let io = format!("garden-checkpoint-{plants}-{name}");
            match (
                Runs::read(dir, "exact2", &io),
                Runs::read(dir, "exact3", &io),
            ) {
                (Some(e2), Some(e3)) => writeln!(
                    out,
                    "| {plants} | {name} | {} | {} | {} | {} | {} | {} | {} | {} | {} | measured |",
                    spread(e2.quartiles("save").unwrap()),
                    spread(e2.quartiles("restore").unwrap()),
                    e2.one("bytes").unwrap_or(f64::NAN),
                    spread(e3.quartiles("save").unwrap()),
                    spread(e3.quartiles("load").unwrap()),
                    e3.one("bytes").unwrap_or(f64::NAN),
                    spread(e3.quartiles("checkpoint").unwrap()),
                    spread(e3.quartiles("checkpoint_restore").unwrap()),
                    loads(dir, &io)
                )
                .unwrap(),
                _ => writeln!(
                    out,
                    "| {plants} | {name} | — | — | — | — | — | — | — | — | — | not measured |"
                )
                .unwrap(),
            }
        }
    }
    writeln!(out).unwrap();
    out
}

fn garden_work_table(dir: &Path, refused: &BTreeMap<u32, String>) -> String {
    fn event_counts(runs: &Runs, event: &str) -> Result<[u64; 4], String> {
        Ok([
            runs.constant(&format!("{event}_plants"))?,
            runs.constant(&format!("{event}_fruit"))?,
            runs.constant(&format!("{event}_weather"))?,
            runs.constant(&format!("{event}_restocks"))?,
        ])
    }

    struct Checked {
        growth: [u64; 4],
    }

    fn checked_counts(exact2: &Runs, exact3: &Runs) -> Result<Checked, String> {
        let growth2 = event_counts(exact2, "growth")?;
        let growth3 = event_counts(exact3, "growth_stepped")?;
        let growth_played = event_counts(exact3, "growth_played")?;
        if growth2[0] == 0 {
            return Err("exact2 growth tick: zero plants advanced".into());
        }
        if growth3[0] == 0 {
            return Err("exact3 growth tick: zero plants advanced".into());
        }
        let weather2 = event_counts(exact2, "weather")?;
        let weather3 = event_counts(exact3, "weather_stepped")?;
        let weather_played = event_counts(exact3, "weather_played")?;
        if growth2 != growth3
            || growth2 != growth_played
            || weather2 != weather3
            || weather2 != weather_played
        {
            return Err(format!(
                "event counts differ: growth {growth2:?} / {growth3:?} / {growth_played:?}; weather {weather2:?} / {weather3:?} / {weather_played:?}"
            ));
        }
        Ok(Checked { growth: growth2 })
    }

    fn counts(counts: [u64; 4]) -> String {
        format!(
            "{} / {} / {} / {}",
            counts[0], counts[1], counts[2], counts[3]
        )
    }

    fn day_counts(runs: &Runs, name: &str) -> Result<[u64; 5], String> {
        Ok([
            runs.constant(&format!("{name}_growth_ticks"))?,
            runs.constant(&format!("{name}_plants"))?,
            runs.constant(&format!("{name}_fruit"))?,
            runs.constant(&format!("{name}_restocks"))?,
            runs.constant(&format!("{name}_weather"))?,
        ])
    }

    let mut out = String::new();
    writeln!(out, "## garden scheduled events, stepped (µs; every timed event follows 64 ordinary host steps on its independent presented world; 30 measured after 10 warm-up through 10,000 plants and 6 after 2 warm-up at 65,536; three process runs pooled)\n").unwrap();
    writeln!(out, "On this engine, `Timed<Drawn>` splits the game's tick, propagation after the game, and `Drawn::present`; the untimed delivery follows them. On the predecessor, `Timed<Garden>` names the game's tick, which contains `art::update`, apart from the engine work around it. Both whole steps contain the game tick, propagation and preparation of picture state for what changed; neither contains renderer sync or a draw. Counts are plants advanced / fruit ripened / weather changes / market restocks, read outside the timer.\n").unwrap();
    writeln!(out, "| plants | growth tick | counts | predecessor growth | predecessor phases | this engine growth | this engine phases | predecessor weather tick | predecessor weather | predecessor phases | this engine weather tick | this engine weather | this engine phases | one-minute load | status |").unwrap();
    writeln!(
        out,
        "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    )
    .unwrap();
    for plants in garden::SIZES {
        if let Some(status) = refused.get(&plants) {
            writeln!(
                out,
                "| {plants} | — | — | — | — | — | — | — | — | — | — | — | — | — | {status} |"
            )
            .unwrap();
            continue;
        }
        let cell = format!("garden-work-{plants}");
        let (Some(e2), Some(e3)) = (
            Runs::read(dir, "exact2", &cell),
            Runs::read(dir, "exact3", &cell),
        ) else {
            writeln!(
                out,
                "| {plants} | — | — | — | — | — | — | — | — | — | — | — | — | — | not measured |"
            )
            .unwrap();
            continue;
        };
        let checked = match checked_counts(&e2, &e3) {
            Ok(counts) => counts,
            Err(refusal) => {
                writeln!(
                    out,
                    "| {plants} | — | — | — | — | — | — | — | — | — | — | — | — | {} | {refusal} |",
                    loads(dir, &cell)
                )
                .unwrap();
                continue;
            }
        };
        writeln!(
            out,
            "| {plants} | {:.0} | {} | {} | {} | {} | {} | {:.0} | {} | {} | {:.0} | {} | {} | {} | measured |",
            e2.one("growth_tick").unwrap_or(f64::NAN),
            counts(checked.growth),
            spread(e2.quartiles("growth").unwrap()),
            named_phases(&e2, "growth"),
            spread(e3.quartiles("growth_stepped").unwrap()),
            named_phases(&e3, "growth_stepped"),
            e2.one("weather_tick").unwrap_or(f64::NAN),
            spread(e2.quartiles("weather").unwrap()),
            named_phases(&e2, "weather"),
            e3.one("weather_tick").unwrap_or(f64::NAN),
            spread(e3.quartiles("weather_stepped").unwrap()),
            named_phases(&e3, "weather_stepped"),
            loads(dir, &cell)
        )
        .unwrap();
    }
    writeln!(out).unwrap();

    writeln!(
        out,
        "## garden scheduled events, this engine as played (µs; smooth growth on)\n"
    )
    .unwrap();
    writeln!(out, "| plants | growth tick | counts | growth | phases | weather tick | counts | weather | phases | status |").unwrap();
    writeln!(out, "|---|---|---|---|---|---|---|---|---|---|").unwrap();
    for plants in garden::SIZES {
        let cell = format!("garden-work-{plants}");
        if let Some(status) = refused.get(&plants) {
            writeln!(
                out,
                "| {plants} | — | — | — | — | — | — | — | — | {status} |"
            )
            .unwrap();
            continue;
        }
        match (
            Runs::read(dir, "exact2", &cell),
            Runs::read(dir, "exact3", &cell),
        ) {
            (Some(e2), Some(e3)) => {
                if let Err(refusal) = checked_counts(&e2, &e3) {
                    writeln!(
                        out,
                        "| {plants} | — | — | — | — | — | — | — | — | {refusal} |"
                    )
                    .unwrap();
                    continue;
                }
                writeln!(
                    out,
                    "| {plants} | {:.0} | {} | {} | {} | {:.0} | {} | {} | {} | measured |",
                    e3.one("growth_tick").unwrap_or(f64::NAN),
                    counts(event_counts(&e3, "growth_played").unwrap()),
                    spread(e3.quartiles("growth_played").unwrap()),
                    named_phases(&e3, "growth_played"),
                    e3.one("weather_tick").unwrap_or(f64::NAN),
                    counts(event_counts(&e3, "weather_played").unwrap()),
                    spread(e3.quartiles("weather_played").unwrap()),
                    named_phases(&e3, "weather_played")
                )
                .unwrap();
            }
            _ => writeln!(
                out,
                "| {plants} | — | — | — | — | — | — | — | — | not measured |"
            )
            .unwrap(),
        }
    }
    writeln!(out).unwrap();

    writeln!(out, "## garden day (ms; all 18,000 host steps summed; counts and weather-tick time read outside each timer; median and quartiles over three process runs, except the largest played day read once)\n").unwrap();
    writeln!(out, "Counts are growth-bearing ticks / plants advanced / fruit ripened / restocks / weather changes. The time without weather removes each whole tick on which weather changed; the removed ticks' sum is beside it.\n").unwrap();
    writeln!(out, "| plants | predecessor total | without weather | weather ticks | counts | this engine stepped total | without weather | weather ticks | counts | this engine played total | without weather | weather ticks | counts | status |").unwrap();
    writeln!(
        out,
        "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    )
    .unwrap();
    for plants in garden::SIZES {
        let cell = format!("garden-work-{plants}");
        if let Some(status) = refused.get(&plants) {
            writeln!(
                out,
                "| {plants} | — | — | — | — | — | — | — | — | — | — | — | — | {status} |"
            )
            .unwrap();
            continue;
        }
        let (Some(e2), Some(e3)) = (
            Runs::read(dir, "exact2", &cell),
            Runs::read(dir, "exact3", &cell),
        ) else {
            writeln!(
                out,
                "| {plants} | — | — | — | — | — | — | — | — | — | — | — | — | not measured |"
            )
            .unwrap();
            continue;
        };
        let (c2, c3, cp) = (
            day_counts(&e2, "day"),
            day_counts(&e3, "day_stepped"),
            day_counts(&e3, "day_played"),
        );
        let (Ok(c2), Ok(c3), Ok(cp)) = (c2, c3, cp) else {
            writeln!(
                out,
                "| {plants} | — | — | — | — | — | — | — | — | — | — | — | — | day counts missing |"
            )
            .unwrap();
            continue;
        };
        if c2[..4] != c3[..4] || c2[..4] != cp[..4] || c3[4] != cp[4] {
            writeln!(out, "| {plants} | — | — | — | — | — | — | — | — | — | — | — | — | day counts differ: {c2:?} / {c3:?} / {cp:?} |").unwrap();
            continue;
        }
        let day_counts_text =
            |c: [u64; 5]| format!("{} / {} / {} / {} / {}", c[0], c[1], c[2], c[3], c[4]);
        writeln!(
            out,
            "| {plants} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | measured |",
            spread_ms(e2.quartiles("day").unwrap()),
            spread_ms(e2.quartiles("day_without_weather").unwrap()),
            spread_ms(e2.quartiles("day_weather_time").unwrap()),
            day_counts_text(c2),
            spread_ms(e3.quartiles("day_stepped").unwrap()),
            spread_ms(e3.quartiles("day_stepped_without_weather").unwrap()),
            spread_ms(e3.quartiles("day_stepped_weather_time").unwrap()),
            day_counts_text(c3),
            spread_ms(e3.quartiles("day_played").unwrap()),
            spread_ms(e3.quartiles("day_played_without_weather").unwrap()),
            spread_ms(e3.quartiles("day_played_weather_time").unwrap()),
            day_counts_text(cp)
        )
        .unwrap();
    }
    writeln!(out).unwrap();
    out
}

/// The report, and every margin's verdict.
pub fn report(dir: &Path) -> Result<(String, Vec<Verdict>), String> {
    let (mut out, garden_refused) = garden_sections(dir);
    let mut verdicts = Vec::new();
    out.push_str(&garden_table(dir, &garden_refused));
    out.push_str(&garden_work_table(dir, &garden_refused));
    agreement(dir, &mut out)?;
    writeln!(out, "## cubes (µs a tick: median, quartiles of 300 ticks after 100 warm-up, three runs pooled)\n").unwrap();
    writeln!(out, "| N | exact2 | exact3 | exact3 / exact2 | exact3, checkpoint held | run medians, exact2 | run medians, exact3 | exact2 phases | exact3 phases | exact3 rows written / propagated a tick | pages copied a tick, checkpoint held | exact2 Transform rows marked a tick |").unwrap();
    writeln!(out, "|---|---|---|---|---|---|---|---|---|---|---|---|").unwrap();
    for n in CUBES {
        let cell = format!("cubes-{n}");
        let (Some(e2), Some(e3)) = (
            Runs::read(dir, "exact2", &cell),
            Runs::read(dir, "exact3", &cell),
        ) else {
            continue;
        };
        let (q2, q3) = (e2.quartiles("tick").unwrap(), e3.quartiles("tick").unwrap());
        let c = counts(dir, &cell).unwrap_or_default();
        writeln!(
            out,
            "| {n} | {} | {} | {} | {} | {} | {} | {} | {} | {} / {} | {} | {} |",
            spread(q2),
            spread(q3),
            ratio_line(q2[1], q3[1]),
            spread(e3.quartiles("held").unwrap()),
            e2.run_medians("tick"),
            e3.run_medians("tick"),
            phases(&e2),
            phases(&e3),
            count(&c, "rows_written"),
            count(&c, "rows_propagated"),
            count(&c, "pages_copied"),
            e2.one("count:transform_marked").unwrap_or(f64::NAN),
        )
        .unwrap();
        if CUBES_MARGIN.1.contains(&n) {
            let (bar, met) = (CUBES_MARGIN.0, q3[1] <= CUBES_MARGIN.0 * q2[1]);
            let reading = format!(
                "{} µs against {} µs: {:.2} (bar {bar:.2})",
                us(q3[1]),
                us(q2[1]),
                q3[1] / q2[1]
            );
            verdicts.push(verdict(&format!("cubes at {n}"), met, reading));
        }
    }
    writeln!(out).unwrap();
    writeln!(out, "## forest (µs a tick, as above)\n").unwrap();
    writeln!(out, "| trees | tick | exact2 | exact3 | exact3 / exact2 | exact3, checkpoint held | run medians, exact2 | run medians, exact3 | exact2 phases | exact3 phases | exact3 rows written / propagated a tick (median, largest) | pages copied a tick, checkpoint held | exact2 Transform rows marked a tick | entities |").unwrap();
    writeln!(
        out,
        "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    )
    .unwrap();
    let mut law: Vec<(String, f64, f64, f64, f64)> = Vec::new();
    for trees in TREES {
        for kind in KINDS {
            let cell = format!("forest-{trees}-{kind}");
            let c = counts(dir, &cell);
            if let Some(c) = &c {
                let max = |name: &str| {
                    c.get(&format!("count:{name}"))
                        .and_then(|v| v.get(1).copied())
                        .unwrap_or(f64::NAN)
                };
                law.push((
                    kind.into(),
                    count(c, "rows_written"),
                    count(c, "rows_propagated"),
                    max("rows_written"),
                    max("rows_propagated"),
                ));
            }
            let (Some(e2), Some(e3)) = (
                Runs::read(dir, "exact2", &cell),
                Runs::read(dir, "exact3", &cell),
            ) else {
                continue;
            };
            let (q2, q3) = (e2.quartiles("tick").unwrap(), e3.quartiles("tick").unwrap());
            let c = c.unwrap_or_default();
            let max = |name: &str| {
                c.get(&format!("count:{name}"))
                    .and_then(|v| v.get(1).copied())
                    .unwrap_or(f64::NAN)
            };
            writeln!(
                out,
                "| {trees} | {kind} | {} | {} | {} | {} | {} | {} | {} | {} | {} / {} ({} / {}) | {} | {} | {} / {} |",
                spread(q2),
                spread(q3),
                ratio_line(q2[1], q3[1]),
                spread(e3.quartiles("held").unwrap()),
                e2.run_medians("tick"),
                e3.run_medians("tick"),
                phases(&e2),
                phases(&e3),
                count(&c, "rows_written"),
                count(&c, "rows_propagated"),
                max("rows_written"),
                max("rows_propagated"),
                count(&c, "pages_copied"),
                e2.one("count:transform_marked").unwrap_or(f64::NAN),
                e2.one("entities").unwrap_or(f64::NAN),
                e3.one("entities").unwrap_or(f64::NAN),
            )
            .unwrap();
            let reading = |bar: f64| {
                format!(
                    "{} µs against {} µs: {:.2} (bar {bar:.2})",
                    us(q3[1]),
                    us(q2[1]),
                    q3[1] / q2[1]
                )
            };
            if kind != "fell" {
                verdicts.push(verdict(
                    &format!("forest steady, {kind}, {trees} trees"),
                    q3[1] <= STEADY_MARGIN * q2[1],
                    reading(STEADY_MARGIN),
                ));
            }
            if FEED_MARGIN.1.contains(&trees) {
                verdicts.push(verdict(
                    &format!("forest, a few edits, {kind}, {trees} trees"),
                    q3[1] <= FEED_MARGIN.0 * q2[1],
                    reading(FEED_MARGIN.0),
                ));
            }
        }
    }
    writeln!(out).unwrap();
    for kind in KINDS {
        let rows: Vec<_> = law.iter().filter(|r| r.0 == kind).collect();
        if rows.len() < 2 {
            continue;
        }
        let same = rows.iter().all(|r| r.1 == rows[0].1 && r.2 == rows[0].2);
        let bounded = rows
            .iter()
            .all(|r| r.3 <= FEED_WRITTEN && r.4 <= FEED_PROPAGATED);
        let max_nan = |a: f64, b: f64| {
            if a.is_nan() || b.is_nan() {
                f64::NAN
            } else {
                a.max(b)
            }
        };
        let reading = format!(
            "rows written / propagated a tick, median by size: {}; largest {} / {} (bound {FEED_WRITTEN} / {FEED_PROPAGATED})",
            rows.iter().map(|r| format!("{} / {}", r.1, r.2)).collect::<Vec<_>>().join(", "),
            rows.iter().map(|r| r.3).fold(0.0, max_nan),
            rows.iter().map(|r| r.4).fold(0.0, max_nan),
        );
        verdicts.push(verdict(
            &format!("forest count law, {kind}, {} sizes", rows.len()),
            same && bounded,
            reading,
        ));
    }
    writeln!(
        out,
        "## checkpoint and restore (µs: median, quartiles), a cubes world\n"
    )
    .unwrap();
    writeln!(out, "| entities | exact2 save | exact2 restore | exact3 checkpoint | exact3 restore | exact3 / exact2 (taken and restored) | exact2 save bytes | exact3 tick with the checkpoint held |").unwrap();
    writeln!(out, "|---|---|---|---|---|---|---|---|").unwrap();
    for entities in CHECKPOINTS {
        let cell = format!("checkpoint-{entities}");
        let (Some(e2), Some(e3)) = (
            Runs::read(dir, "exact2", &cell),
            Runs::read(dir, "exact3", &cell),
        ) else {
            continue;
        };
        let q = |r: &Runs, name: &str| r.quartiles(name).unwrap();
        let (s2, r2, s3, r3) = (
            q(&e2, "save"),
            q(&e2, "restore"),
            q(&e3, "save"),
            q(&e3, "restore"),
        );
        let (both2, both3) = (s2[1] + r2[1], s3[1] + r3[1]);
        writeln!(
            out,
            "| {entities} | {} | {} | {} | {} | {:.4} | {} | {} |",
            spread(s2),
            spread(r2),
            spread(s3),
            spread(r3),
            both3 / both2,
            e2.one("bytes").unwrap_or(f64::NAN),
            spread(q(&e3, "tick_after")),
        )
        .unwrap();
        let reading = format!(
            "{} µs against {} µs: {:.4} (bar {CHECKPOINT_MARGIN})",
            us(both3),
            us(both2),
            both3 / both2
        );
        verdicts.push(verdict(
            &format!("checkpoint and restore at {entities} entities"),
            both3 <= CHECKPOINT_MARGIN * both2,
            reading,
        ));
    }
    Ok((out, verdicts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(name: &str) -> Fixture {
            let path = std::env::temp_dir()
                .join(format!("exact-game-compare-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir(&path).unwrap();
            Fixture(path)
        }

        fn write(&self, name: &str, text: &str) {
            fs::write(self.0.join(name), text).unwrap();
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn work_text(engine: &str, growth_tick: u64, advanced: u32, weather_restocks: u32) -> String {
        let event = |name: &str, plants: u32, weather: u32, restocks: u32, time: u32| {
            format!("{name}_plants {plants}\n{name}_fruit 0\n{name}_weather {weather}\n{name}_restocks {restocks}\n{name} {time}\n")
        };
        let day = |name: &str, weather: u32| {
            format!("{name} 2000000\n{name}_without_weather 1900000\n{name}_weather_time 100000\n{name}_growth_ticks 31\n{name}_plants 400\n{name}_fruit 300\n{name}_restocks 2\n{name}_weather {weather}\n")
        };
        let mut text = format!("growth_tick {growth_tick}\nweather_tick 8500\n");
        if engine == "exact2" {
            text.push_str(&event("growth", advanced, 0, 0, 20000));
            text.push_str(&event("weather", 0, 1, weather_restocks, 30000));
            text.push_str(&day("day", 2));
        } else {
            for mode in ["stepped", "played"] {
                text.push_str(&event(&format!("growth_{mode}"), advanced, 0, 0, 10000));
                text.push_str(&event(
                    &format!("weather_{mode}"),
                    0,
                    1,
                    weather_restocks,
                    15000,
                ));
                text.push_str(&day(&format!("day_{mode}"), 3));
            }
        }
        text
    }

    #[cfg(debug_assertions)]
    #[test]
    fn played_steady_reports_every_sample_above_one_hundred_microseconds() {
        let fixture = Fixture::new("played-steady-tail");
        fixture.write("exact2-garden-100-growing-run1.txt", "first 10\nsteady 9\n");
        let readings =
            "first_stepped 5\nsteady_stepped 4\nfirst_played 7\nsteady_played 1000 100000\n";
        let check = |expected: &str| {
            let table = garden_table(&fixture.0, &BTreeMap::new());
            assert!(table.contains(expected), "{table}");
        };
        fixture.write("exact3-garden-100-growing-run1.txt", readings);
        check("| 50.5 | 100 | 0 / 2 |");
        fixture.write(
            "exact3-garden-100-growing-run1.txt",
            &readings.replace("1000 100000", "1000 100000 200000"),
        );
        check("| 100 | 200 | 1 / 3 |");
    }

    #[test]
    fn garden_save_load_and_checkpoint_are_separate_columns() {
        let fixture = Fixture::new("garden-io");
        fixture.write("exact2-garden-100-growing-run1.txt", "first 10\nsteady 9\n");
        fixture.write(
            "exact3-garden-100-growing-run1.txt",
            "first_stepped 5\nsteady_stepped 4\nfirst_played 7\nsteady_played 6\n",
        );
        fixture.write(
            "exact2-garden-checkpoint-100-growing-run1.txt",
            "save 20\nrestore 30\nbytes 40\n",
        );
        fixture.write(
            "exact3-garden-checkpoint-100-growing-run1.txt",
            "save 11\nload 12\nbytes 41\ncheckpoint 2\ncheckpoint_restore 3\n",
        );
        fixture.write(
            "load-garden-100-growing-run1.txt",
            "attempt 1\nbefore_load 4\nafter_load 5\nquiet 1\n",
        );
        fixture.write(
            "load-garden-checkpoint-100-growing-run1.txt",
            "attempt 2\nbefore_load 6\nafter_load 7\nquiet 1\n",
        );
        fixture.write(
            "exact2-garden-work-100-run1.txt",
            &work_text("exact2", 2700, 28, 0),
        );
        fixture.write(
            "exact3-garden-work-100-run1.txt",
            &work_text("exact3", 2700, 28, 0),
        );
        fixture.write(
            "load-garden-work-100-run1.txt",
            "attempt 1\nbefore_load 8\nafter_load 9\nquiet 1\n",
        );

        let table = garden_table(&fixture.0, &BTreeMap::new());
        assert!(table.contains("garden steady step"), "{table}");
        assert!(table.contains("predecessor save | predecessor restore | predecessor bytes"));
        assert!(table.contains("this engine save | this engine load | this engine bytes"));
        assert!(table.contains("this engine checkpoint | this engine checkpoint restore"));
        assert!(table.contains("0.02") && table.contains("0.01"), "{table}");
        assert!(
            table.contains("4.00→5.00") && table.contains("6.00→7.00"),
            "{table}"
        );
        let work = garden_work_table(&fixture.0, &BTreeMap::new());
        assert!(work.contains("2700 | 28 / 0 / 0 / 0"), "{work}");
        assert!(work.contains("garden day"), "{work}");
        assert!(work.contains("8500"), "{work}");
        assert!(work.contains("8.00→9.00"), "{work}");
        fixture.write(
            "exact3-garden-work-100-run1.txt",
            &work_text("exact3", 2701, 28, 0),
        );
        let seeded = garden_work_table(&fixture.0, &BTreeMap::new());
        assert!(seeded.contains("| 2701 |"), "{seeded}");
        fixture.write(
            "load-garden-work-100-run1.txt",
            "attempt 3\nbefore_load 9\nafter_load 11\nquiet 0\n",
        );
        let busy = garden_work_table(&fixture.0, &BTreeMap::new());
        assert!(busy.contains("**not quiet after 3**"), "{busy}");
    }

    #[test]
    #[cfg(debug_assertions)]
    fn sampler_output_refuses_every_affected_event_row() {
        let fixture = Fixture::new("garden-sampler");
        fixture.write(
            "exact2-garden-work-100-run1.txt",
            &work_text("exact2", 2700, 28, 0),
        );
        let text = work_text("exact3", 2700, 28, 0);
        let text = text
            .lines()
            .filter(|line| !line.starts_with("growth_"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
            + &garden::tests::sampled_events(true);
        fixture.write("exact3-garden-work-100-run1.txt", &text);
        let table = garden_work_table(&fixture.0, &BTreeMap::new());
        let rows: Vec<_> = table
            .split("## garden day")
            .next()
            .unwrap()
            .lines()
            .filter(|line| line.starts_with("| 100 |"))
            .collect();
        assert_eq!(rows.len(), 2);
        for row in rows {
            assert!(row.contains("zero plants advanced"), "{row}");
            assert!(!row.contains("measured"), "{row}");
        }
    }

    #[test]
    fn first_step_has_no_ratio() {
        let table = garden_table(&Fixture::new("first-ratio").0, &BTreeMap::new());
        let first = table
            .split("## garden first step")
            .nth(1)
            .unwrap()
            .split("## ")
            .next()
            .unwrap();
        assert!(!first.contains("| stepped ratio |"), "{first}");
        assert!(
            first.contains("after bulk preparation and presentation"),
            "{first}"
        );
    }

    #[test]
    fn fixture_zero_growth_output_on_either_side_is_refused() {
        for early in ["exact2", "exact3"] {
            let fixture = Fixture::new(&format!("garden-early-{early}"));
            for engine in ["exact2", "exact3"] {
                let advanced = if engine == early { 0 } else { 28 };
                fixture.write(
                    &format!("{engine}-garden-work-100-run1.txt"),
                    &work_text(engine, 2700, advanced, 0),
                );
            }
            let table = garden_work_table(&fixture.0, &BTreeMap::new());
            let row = table
                .lines()
                .find(|line| line.starts_with("| 100 |"))
                .expect("the seeded cell has a row");
            assert!(row.contains("zero plants advanced"), "{row}");
            assert!(!row.contains("measured"), "{row}");
        }
    }

    #[test]
    fn fixture_event_count_mismatch_is_refused() {
        let fixture = Fixture::new("garden-count-mismatch");
        for (engine, restocks) in [("exact2", 0), ("exact3", 1)] {
            fixture.write(
                &format!("{engine}-garden-work-100-run1.txt"),
                &work_text(engine, 2700, 28, restocks),
            );
        }
        let table = garden_work_table(&fixture.0, &BTreeMap::new());
        let row = table
            .lines()
            .find(|line| line.starts_with("| 100 |"))
            .expect("the seeded cell has a row");
        assert!(row.contains("event counts differ"), "{row}");
        assert!(!row.contains("measured"), "{row}");
    }

    #[test]
    fn seeded_failed_garden_agreement_hides_complete_timings() {
        let fixture = Fixture::new("garden-refused");
        fixture.write("exact2-garden-100-growing-run1.txt", "tick 10000\n");
        fixture.write("exact3-garden-100-growing-run1.txt", "tick 5000\n");
        fixture.write(
            "exact2-garden-checkpoint-100-growing-run1.txt",
            "save 20000\nrestore 30000\nbytes 40\n",
        );
        fixture.write(
            "exact3-garden-checkpoint-100-growing-run1.txt",
            "save 11000\nload 12000\nbytes 41\ncheckpoint 2000\ncheckpoint_restore 3000\n",
        );
        let refused = BTreeMap::from([(100, "garden:coins differs".to_string())]);

        let table = garden_table(&fixture.0, &refused);
        let row = table
            .lines()
            .find(|line| line.starts_with("| 100 | growing"));
        let row = row.expect("the refused cell has a row");
        assert!(row.contains("garden:coins differs"), "{row}");
        assert!(!row.contains("measured"), "{row}");
        assert!(!row.contains("10.0") && !row.contains("5.00"), "{row}");
    }
}
