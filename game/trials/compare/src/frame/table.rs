//! The frame comparison's readings: that both engines draw the same thing (the
//! coverage check, first: a reading whose pictures disagree prints no timing),
//! then each cell as both engines read it, five runs interleaved, with the
//! margin fixed before the run, met or missed.

use super::Turning;
use crate::stats::{median, parse, quartiles, Lines};
use std::fmt::Write;
use std::path::Path;

/// The sizes and cells `frame` reads.
pub const SIZES: [u32; 3] = [8_000, 64_000, 128_000];
pub const CELLS: [Turning; 3] = [Turning::All, Turning::OneInHundred, Turning::Still];
/// The size whose pictures are compared.
pub const COVERED_AT: u32 = 8_000;

/// For every cube turning at these sizes, exact3's CPU time a frame is at most
/// this share of exact2's (LLP 1183 §8).
pub const MARGIN: (f64, [u32; 2]) = (0.5, [64_000, 128_000]);

/// A pixel is covered when a channel differs from the background's by more.
pub const DIFFERS: u8 = 8;
/// The two engines' counts of covered pixels differ by at most this share of
/// exact2's.
pub const COUNT_TOLERANCE: f64 = 0.01;
/// The pixels one engine covers and the other does not are at most this share of
/// exact2's covered pixels.
pub const APART_TOLERANCE: f64 = 0.02;

/// Which pixels of a picture a cube covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    pub size: [u32; 2],
    pub covered: Vec<bool>,
}

impl Mask {
    /// The covered pixels of an RGBA picture whose four corners show the
    /// background, which no cube reaches.
    pub fn of(rgba: &[u8], size: [u32; 2]) -> Result<Mask, String> {
        let [width, height] = size;
        let pixels = (width * height) as usize;
        if rgba.len() != pixels * 4 {
            return Err(format!(
                "a picture of {} bytes is not {width}×{height} RGBA",
                rgba.len()
            ));
        }
        let at = |x: u32, y: u32| {
            let i = ((y * width + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        let background = at(0, 0);
        let corners = [(width - 1, 0), (0, height - 1), (width - 1, height - 1)];
        if let Some((x, y)) = corners.into_iter().find(|&(x, y)| at(x, y) != background) {
            return Err(format!(
                "the corner at ({x}, {y}) is {:?} and the one at (0, 0) {background:?}: a \
                 cube reaches the edge, so the background is not known",
                at(x, y)
            ));
        }
        let covered = rgba
            .chunks_exact(4)
            .map(|p| (0..3).any(|c| p[c].abs_diff(background[c]) > DIFFERS));
        Ok(Mask {
            size,
            covered: covered.collect(),
        })
    }

    pub fn count(&self) -> usize {
        self.covered.iter().filter(|c| **c).count()
    }

    /// The mask as text: `mask <width> <height>`, then the lengths of its runs in
    /// row order, alternately uncovered and covered, starting uncovered.
    pub fn text(&self) -> String {
        let [width, height] = self.size;
        let mut out = format!("mask {width} {height}");
        let (mut state, mut run) = (false, 0u32);
        for &c in &self.covered {
            if c != state {
                write!(out, " {run}").unwrap();
                (state, run) = (c, 0);
            }
            run += 1;
        }
        writeln!(out, " {run}").unwrap();
        out
    }

    pub fn parse(text: &str) -> Result<Mask, String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let number = |s: &str| s.parse::<u32>().map_err(|e| format!("`{s}`: {e}"));
        let ["mask", width, height, runs @ ..] = words.as_slice() else {
            return Err("a mask starts `mask <width> <height>`".into());
        };
        let size = [number(width)?, number(height)?];
        let mut covered = Vec::new();
        for (k, run) in runs.iter().enumerate() {
            covered.extend(std::iter::repeat_n(k % 2 == 1, number(run)? as usize));
        }
        if covered.len() != (size[0] * size[1]) as usize {
            return Err(format!(
                "a mask of {} pixels is not {}×{}",
                covered.len(),
                size[0],
                size[1]
            ));
        }
        Ok(Mask { size, covered })
    }
}

/// What the coverage check found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coverage {
    pub exact2: usize,
    pub exact3: usize,
    /// Pixels one engine covers and the other does not.
    pub apart: usize,
}

/// Compares two pictures' coverage within the tolerances above.
pub fn compare(exact2: &Mask, exact3: &Mask) -> Result<Coverage, String> {
    if exact2.size != exact3.size {
        return Err(format!(
            "the pictures are {:?} and {:?}",
            exact2.size, exact3.size
        ));
    }
    let both = exact2.covered.iter().zip(&exact3.covered);
    let found = Coverage {
        exact2: exact2.count(),
        exact3: exact3.count(),
        apart: both.filter(|(a, b)| a != b).count(),
    };
    let of = found.exact2 as f64;
    if found.exact2 == 0 {
        return Err("exact2's picture covers nothing".into());
    }
    let counts = (found.exact3 as f64 - of).abs() / of;
    if counts > COUNT_TOLERANCE {
        return Err(format!(
            "exact2 covers {} pixels and exact3 {}: {:.2} % apart, over {} %",
            found.exact2,
            found.exact3,
            counts * 100.0,
            COUNT_TOLERANCE * 100.0
        ));
    }
    let apart = found.apart as f64 / of;
    if apart > APART_TOLERANCE {
        return Err(format!(
            "{} pixels are covered by one engine alone, {:.2} % of exact2's {}, over {} %",
            found.apart,
            apart * 100.0,
            found.exact2,
            APART_TOLERANCE * 100.0
        ));
    }
    Ok(found)
}

fn read(dir: &Path, name: &str) -> Option<Lines> {
    let text = std::fs::read_to_string(dir.join(name)).ok()?;
    Some(parse(&text))
}

/// Every run of one engine's cell, pooled by line name.
struct Runs(Vec<Lines>);

impl Runs {
    fn read(dir: &Path, engine: &str, n: u32, cell: Turning) -> Option<Runs> {
        let name = |k: u32| format!("frame-{engine}-{n}-{}-run{k}.txt", cell.name());
        let runs: Vec<Lines> = (1..=5).filter_map(|k| read(dir, &name(k))).collect();
        (!runs.is_empty()).then_some(Runs(runs))
    }

    fn pooled(&self, name: &str) -> Vec<f64> {
        let lines = self.0.iter().filter_map(|r| r.get(name));
        lines.flatten().copied().collect()
    }

    fn median(&self, name: &str) -> f64 {
        let v = self.pooled(name);
        if v.is_empty() {
            return f64::NAN;
        }
        median(&v)
    }

    fn quartiles(&self, name: &str) -> [f64; 3] {
        let v = self.pooled(name);
        if v.is_empty() {
            return [f64::NAN; 3];
        }
        quartiles(&v)
    }

    fn run_medians(&self, name: &str) -> String {
        let each = self
            .0
            .iter()
            .filter_map(|r| r.get(name).filter(|v| !v.is_empty()));
        let each: Vec<String> = each.map(|v| us(median(v))).collect();
        each.join(" / ")
    }
}

/// Nanoseconds as microseconds.
fn us(ns: f64) -> String {
    format!("{:.1}", ns / 1000.0)
}

fn spread(q: [f64; 3]) -> String {
    format!("{} ({}–{})", us(q[1]), us(q[0]), us(q[2]))
}

/// A margin's verdict.
pub struct Verdict {
    pub margin: String,
    pub met: bool,
    pub reading: String,
}

/// The margin: exact3's whole frame against exact2's, every cube turning.
pub fn verdicts(medians: &[(u32, Turning, f64, f64)]) -> Vec<Verdict> {
    let (share, sizes) = MARGIN;
    let at = |n: u32| {
        let found = medians.iter().find(|m| m.0 == n && m.1 == Turning::All);
        found.map(|m| (m.2, m.3))
    };
    let mut met = true;
    let mut reading = Vec::new();
    for n in sizes {
        match at(n) {
            Some((two, three)) if two.is_finite() && three.is_finite() => {
                met &= three <= share * two;
                reading.push(format!(
                    "{n}: {} µs against {} ({:.3})",
                    us(three),
                    us(two),
                    three / two
                ));
            }
            _ => {
                met = false;
                reading.push(format!("{n}: not read"));
            }
        }
    }
    vec![Verdict {
        margin: format!(
            "every cube turning at {} and {}, exact3's frame at most {share} of exact2's",
            sizes[0], sizes[1]
        ),
        met,
        reading: reading.join("; "),
    }]
}

/// The coverage check, the table and the margin, or why no timing is reported.
pub fn report(dir: &Path) -> Result<(String, Vec<Verdict>), String> {
    let mask = |engine: &str| -> Result<Mask, String> {
        let file = dir.join(format!("coverage-{engine}-{COVERED_AT}.rgba"));
        let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        Mask::of(&bytes, super::gpu::SIZE)
    };
    let found = compare(&mask("exact2")?, &mask("exact3")?)?;
    let mut out = String::new();
    writeln!(
        out,
        "Coverage at {COVERED_AT} cubes after 600 ticks, {}×{}: exact2 covers {} pixels, \
         exact3 {} ({:+.2} %); {} pixels ({:.2} % of exact2's) are covered by one alone. \
         Tolerances: {} % and {} %.\n",
        super::gpu::SIZE[0],
        super::gpu::SIZE[1],
        found.exact2,
        found.exact3,
        (found.exact3 as f64 / found.exact2 as f64 - 1.0) * 100.0,
        found.apart,
        found.apart as f64 / found.exact2 as f64 * 100.0,
        COUNT_TOLERANCE * 100.0,
        APART_TOLERANCE * 100.0
    )
    .unwrap();
    writeln!(
        out,
        "| N | cell | exact2 µs, median (quartiles) | exact3 µs, median (quartiles) | ratio | \
         exact2 tick / feed / encode | exact3 tick / sync / frame / submit | bytes a frame, \
         exact2 / exact3 | draws, exact2 / exact3 |"
    )
    .unwrap();
    writeln!(out, "|---|---|---|---|---|---|---|---|---|").unwrap();
    let mut medians = Vec::new();
    let mut runs = String::new();
    for n in SIZES {
        for cell in CELLS {
            let (Some(two), Some(three)) = (
                Runs::read(dir, "exact2", n, cell),
                Runs::read(dir, "exact3", n, cell),
            ) else {
                writeln!(out, "| {n} | {} | not read | | | | | | |", cell.name()).unwrap();
                continue;
            };
            let (a, b) = (two.median("whole"), three.median("whole"));
            medians.push((n, cell, a, b));
            let phases = |r: &Runs, names: &[&str]| {
                let each: Vec<String> = names.iter().map(|k| us(r.median(k))).collect();
                each.join(" / ")
            };
            writeln!(
                out,
                "| {n} | {} | {} | {} | {:.3} | {} | {} | {:.0} / {:.0} | {:.0} / {:.0} |",
                cell.name(),
                spread(two.quartiles("whole")),
                spread(three.quartiles("whole")),
                b / a,
                phases(&two, &["tick", "feed", "encode"]),
                phases(&three, &["tick", "sync", "frame", "submit"]),
                two.median("bytes"),
                three.median("bytes"),
                two.median("draws"),
                three.median("draws"),
            )
            .unwrap();
            writeln!(
                runs,
                "| {n} | {} | {} | {} | {:.2} / {:.2} | {} | {} / {} | {:.0} |",
                cell.name(),
                two.run_medians("whole"),
                three.run_medians("whole"),
                two.median("cpu") / a,
                three.median("cpu") / b,
                us(three.median("advance")),
                us(three.median("tick")),
                us(three.median("sync")),
                three.median("poses"),
            )
            .unwrap();
        }
    }
    writeln!(
        out,
        "\nSpin-dependent looks, with every spin changing; no timing bar:\n"
    )
    .unwrap();
    writeln!(out, "| N | exact3 frame µs (quartiles) | run medians µs | tick / sync / frame / submit µs |\n|---|---|---|---|").unwrap();
    for n in SIZES {
        if let Some(reads) = Runs::read(dir, "exact3", n, Turning::SpinReads) {
            writeln!(
                out,
                "| {n} | {} | {} | {} / {} / {} / {} |",
                spread(reads.quartiles("whole")),
                reads.run_medians("whole"),
                us(reads.median("tick")),
                us(reads.median("sync")),
                us(reads.median("frame")),
                us(reads.median("submit"))
            )
            .unwrap();
        }
    }
    writeln!(
        out,
        "\nEach run's median frame, µs; the median thread CPU time over a frame's phases \
         against its median wall time; exact3's `Renderer::advance` beside its tick and \
         sync timed apart; pose slots exact3 wrote a frame:\n"
    )
    .unwrap();
    writeln!(
        out,
        "| N | cell | exact2 runs | exact3 runs | CPU / wall, exact2 / exact3 | exact3 advance | \
         exact3 tick / sync | poses |"
    )
    .unwrap();
    writeln!(out, "|---|---|---|---|---|---|---|---|").unwrap();
    out.push_str(&runs);
    Ok((out, verdicts(&medians)))
}
