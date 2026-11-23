//! The tables: each cell as both engines read it, three runs interleaved, with the
//! margins fixed before the run, each met or missed. Agreement is checked first: a
//! cell whose ports disagree prints no timing.

use crate::agree;
use crate::cubes::CubesArgs;
use crate::forest::Options;
use crate::stats::{median, parse, quartiles, Lines};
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

fn counts(dir: &Path, cell: &str) -> Option<Lines> {
    read(dir, &format!("count-{cell}.txt"))
}

fn count(c: &Lines, name: &str) -> f64 {
    c.get(&format!("count:{name}"))
        .and_then(|v| v.first().copied())
        .unwrap_or(f64::NAN)
}

/// The report, and every margin's verdict.
pub fn report(dir: &Path) -> Result<(String, Vec<Verdict>), String> {
    let mut out = String::new();
    let mut verdicts = Vec::new();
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
        let reading = format!(
            "rows written / propagated a tick, median by size: {}; largest {} / {} (bound {FEED_WRITTEN} / {FEED_PROPAGATED})",
            rows.iter().map(|r| format!("{} / {}", r.1, r.2)).collect::<Vec<_>>().join(", "),
            rows.iter().map(|r| r.3).fold(0.0, f64::max),
            rows.iter().map(|r| r.4).fold(0.0, f64::max),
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
