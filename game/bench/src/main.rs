//! Prints the two tables of LLP 1183 §8, with each bar beside its reading, and the
//! hierarchy's.

use exact_game_bench::copies::{self, Cadence, Cell, Moving};
use exact_game_bench::hier::{self, Grove};
use exact_game_bench::joins::{self, Shape};
use exact_game_bench::SIZES;
use exact_game_core::Counters;

fn verdict(reading: f64, bar: f64) -> String {
    format!(
        "{reading:.2} against {bar} {}",
        if reading <= bar { "(met)" } else { "(MISSED)" }
    )
}

fn joins() -> Vec<joins::Row> {
    let source = if Counters::COUNTED {
        "the engine's counters"
    } else {
        "the law (this build does not count)"
    };
    println!("## Joins: three inline components of 16, 24 and 40 bytes\n");
    println!("Rows inspected, words read, rows marked and pages prepared are from {source}. `layout` is the hand-written loop against packed arrays; `query` is `for_each` against the hand-written loop.\n");
    println!("| entities | rows a page | matches | writes | rows matched | rows inspected | words read | rows marked | pages prepared | iter ns/row | for_each ns/row | by hand ns/row | packed ns/row | iter / packed | for_each / packed | layout | query | bar |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    let mut rows = Vec::new();
    for entities in SIZES {
        for page in [512, 64] {
            for (one_in, write) in [
                (1, false),
                (4, false),
                (20, false),
                (100, false),
                (1, true),
                (100, true),
            ] {
                let row = joins::measure(Shape { entities, one_in }, page, write);
                let (law, c) = (row.law, row.counts);
                let written = if write { law.matched } else { 0 };
                let (inspected, words, marked, prepared) = match Counters::COUNTED {
                    true => (c.inspected, c.words, c.marked, c.prepared),
                    false => (law.matched, law.words, written, law.pages * write as u64),
                };
                let bar = match (one_in, write) {
                    (1, false) if page == 512 => verdict(row.each / row.packed, 1.5),
                    (4, false) if page == 512 => verdict(row.each / row.packed, 2.5),
                    _ => "none".to_string(),
                };
                println!(
                    "| {entities} | {page} | 1 in {one_in} | {} | {} | {inspected} | {words} | {marked} | {prepared} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {bar} |",
                    if write { "every match" } else { "none" },
                    law.matched,
                    row.iter,
                    row.each,
                    row.hand,
                    row.packed,
                    row.iter / row.packed,
                    row.each / row.packed,
                    row.hand / row.packed,
                    row.each / row.hand,
                );
                rows.push(row);
            }
        }
    }
    rows
}

fn label(cell: &Cell) -> String {
    let layout = if cell.moving.clustered {
        "clustered"
    } else {
        "scattered"
    };
    format!(
        "| {} | {} % {layout} | {} | {:?} |",
        cell.moving.entities, cell.moving.percent, cell.rows, cell.cadence
    )
}

fn copies() -> Vec<(Cell, copies::Times)> {
    let source = if Counters::COUNTED {
        "the engine's counters"
    } else {
        "the law (this build does not count)"
    };
    println!("\n## Copies: five saved inline columns of 200 bytes an entity; a tick writes 48\n");
    println!("Bytes copied and hashed are from {source}.\n");
    println!("| entities | moving | rows a page | capture | bytes copied a tick | bytes hashed | tick ms | added ms | hash ms | restore of 8 ticks ms | journal bytes a tick | journal tick ms | journal added ms |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    let mut all: Vec<(Cell, copies::Times)> = Vec::new();
    for cell in copies::cells() {
        let law = cell.law();
        let (copied, hashed) = match Counters::COUNTED {
            true => copies::Run::new(cell).counted(),
            false => (law.copied, law.hashed),
        };
        let times = copies::measure(cell);
        let same =
            |c: &Cell| c.moving == cell.moving && c.rows == cell.rows && c.cadence == Cadence::None;
        let base = all
            .iter()
            .find(|(c, _)| same(c))
            .map_or(times.tick, |(_, t)| t.tick);
        let ms = |nanos: f64| nanos / 1e6;
        let journal = match cell.cadence {
            Cadence::None => "| | | |".to_string(),
            _ => format!(
                "| {} | {:.4} | {:.4} |",
                times.journal_bytes,
                ms(times.journal),
                ms(times.journal - base)
            ),
        };
        println!(
            "{} {copied} | {hashed} | {:.4} | {:.4} | {:.4} | {:.4} {journal}",
            label(&cell),
            ms(times.tick),
            ms(times.tick - base),
            ms(times.hash),
            ms(times.restore)
        );
        all.push((cell, times));
    }
    all
}

fn hierarchy() {
    println!("\n## The hierarchy: a tick that moves 1 % of 64,000 entities\n");
    println!("| parents | movers | rows recomputed | tick ms | idle tick µs |");
    println!("|---|---|---|---|---|");
    for (trees, leaves) in [(false, false), (true, false), (true, true)] {
        let grove = Grove {
            entities: 64_000,
            trees,
            leaves,
        };
        let row = hier::measure(grove);
        let (parents, movers) = match (trees, leaves) {
            (false, _) => ("none", "640 entities"),
            (true, false) => ("trees of ten", "640 roots"),
            (true, true) => ("trees of ten", "640 leaves"),
        };
        let ms = |nanos: f64| nanos / 1e6;
        println!(
            "| {parents} | {movers} | {} | {:.4} | {:.2} |",
            row.rows,
            ms(row.tick),
            row.idle / 1e3
        );
    }
}

fn main() {
    println!(
        "# The slice's two measurements ({}, {})\n",
        std::env::consts::ARCH,
        std::env::consts::OS
    );
    let joined = joins();
    let copied = copies();
    hierarchy();
    let big = SIZES[1];
    // One cell's times at the larger size; a cell that was not run reads as NaN.
    let times = |percent, clustered, rows, cadence| {
        let moving = Moving {
            entities: big,
            percent,
            clustered,
        };
        let cell = Cell {
            moving,
            rows,
            cadence,
        };
        copied
            .iter()
            .find(|(c, _)| *c == cell)
            .map(|(_, times)| times)
    };
    let tick = |percent, clustered, rows, cadence| {
        times(percent, clustered, rows, cadence).map_or(f64::NAN, |t| t.tick)
    };
    let none = |percent, clustered, rows| tick(percent, clustered, rows, Cadence::None);
    let added = |percent, clustered, rows| {
        (tick(percent, clustered, rows, Cadence::EveryTick) - none(percent, clustered, rows)) / 1e6
    };
    let journal = |percent, clustered, rows| {
        let found = times(percent, clustered, rows, Cadence::EveryTick);
        (found.map_or(f64::NAN, |t| t.journal) - none(percent, clustered, rows)) / 1e6
    };
    println!("\n## Bars, with a checkpoint every tick at {big} entities (added ms a tick)\n");
    println!(
        "- 1 % clustered, 512-row pages: {}",
        verdict(added(1, true, 512), 0.1)
    );
    let (wide, narrow) = (added(1, false, 512), added(1, false, 64));
    println!(
        "- 1 % scattered, at the better page size: {}",
        verdict(wide.min(narrow), 1.0)
    );
    println!("- 1 % scattered: 512-row pages add {wide:.4}, 64-row pages add {narrow:.4}, the journal adds {:.4} and {:.4}", journal(1, false, 512), journal(1, false, 64));
    let full = (added(100, true, 512), added(100, true, 64));
    println!("- 100 %: 512-row pages add {:.4}, 64-row pages add {:.4}, the journal adds {:.4} and {:.4}", full.0, full.1, journal(100, true, 512), journal(100, true, 64));
    let join = |rows: usize, one_in: u32| {
        let found = joined.iter().find(|r| {
            (r.shape.entities, r.rows, r.shape.one_in, r.write) == (big, rows, one_in, false)
        });
        found.map_or(f64::NAN, |r| r.each)
    };
    let dearer = |narrow: f64, wide: f64| (narrow / wide - 1.0) * 100.0;
    println!(
        "- 64-row pages against 512: {:.2} times as cheap at 1 % scattered; {:+.1} % at 100 %; joins {:+.1} % (every row) and {:+.1} % (1 in 4)",
        wide / narrow,
        dearer(tick(100, true, 64, Cadence::EveryTick), tick(100, true, 512, Cadence::EveryTick)),
        dearer(join(64, 1), join(512, 1)),
        dearer(join(64, 4), join(512, 4))
    );
}
