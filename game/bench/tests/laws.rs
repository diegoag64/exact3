//! The laws of the two measurements (LLP 1177.010 W10), at both sizes: the counted
//! work equals what the workload states, and a seeded piece that does more is
//! refused.

#[cfg(debug_assertions)]
use exact_game_bench::copies::{cells, Cadence, Cell, Run};
#[cfg(debug_assertions)]
use exact_game_bench::joins::count;
use exact_game_bench::joins::{read, read_by_hand, read_each, read_packed, world, Shape};
use exact_game_bench::SIZES;
#[cfg(debug_assertions)]
use exact_game_core::Fault;

#[cfg(debug_assertions)]
type Check = Result<(), String>;

/// The query considers the rows that match and no other, reads the presence words
/// the law names, and a writing join marks each row it writes and prepares each
/// page it writes once: as an iterator and as a loop over pages, at both sizes.
// Fault injection and work counters are development-only and compile out of release builds.
#[cfg(debug_assertions)]
fn joins_law(fault: Option<Fault>) -> Check {
    for entities in SIZES {
        for rows in [512, 64] {
            for (one_in, write) in [
                (1, false),
                (4, false),
                (20, false),
                (100, false),
                (1, true),
                (100, true),
            ] {
                let shape = Shape { entities, one_in };
                let (law, mut sim) = (shape.law(rows), world(shape, rows as usize));
                #[cfg(debug_assertions)]
                fault.into_iter().for_each(|fault| sim.inject(fault));
                for each in [false, true] {
                    let c = count(&mut sim, write, each);
                    if c.inspected != law.matched {
                        return Err(format!(
                            "{shape:?}: the join inspected {} rows and matched {}",
                            c.inspected, law.matched
                        ));
                    }
                    if c.words != law.words {
                        return Err(format!(
                            "{shape:?}: the join read {} presence words; the law is {}",
                            c.words, law.words
                        ));
                    }
                    let written = if write { law.matched } else { 0 };
                    if (c.written, c.marked) != (written, written) {
                        return Err(format!(
                            "{shape:?}: wrote {} rows and marked {}",
                            c.written, c.marked
                        ));
                    }
                    if c.prepared != law.pages * write as u64 {
                        return Err(format!(
                            "{shape:?}: writing {} pages prepared {}",
                            law.pages, c.prepared
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn every_form_of_the_reading_join_sums_the_same_rows() {
    for rows in [512, 64] {
        for one_in in [1, 4, 100] {
            let shape = Shape {
                entities: SIZES[0],
                one_in,
            };
            let sim = world(shape, rows);
            let matches: Vec<u32> = (0..shape.entities).filter(|i| shape.matches(*i)).collect();
            let (mut a, mut b, mut c) = (Vec::new(), Vec::new(), Vec::new());
            for (x, y, z) in matches.iter().map(|i| shape.rows(*i)) {
                a.push(x);
                b.push(y);
                c.push(z);
            }
            let w = sim.world();
            // SAFETY: `matches` holds, in order, the indexes `setup` gave all three
            // components.
            let by_hand = unsafe { read_by_hand(&w, &matches) };
            let sums = [read(&w), read_each(&w), by_hand, read_packed(&a, &b, &c)];
            assert!(
                sums.iter().all(|sum| sum.to_bits() == sums[0].to_bits()) && sums[0] > 0.0,
                "{shape:?} at {rows} rows a page: {sums:?}"
            );
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn a_join_inspects_the_rows_it_matches_and_prepares_the_pages_it_writes() {
    joins_law(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_join_that_inspects_every_row_is_refused() {
    let refused = joins_law(Some(Fault::InspectEveryRow)).unwrap_err();
    assert!(
        refused.contains("the join inspected 25088 rows and matched 25000"),
        "{refused}"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_writing_join_that_prepares_its_page_at_every_row_is_refused() {
    let refused = joins_law(Some(Fault::PrepareEveryWrite)).unwrap_err();
    assert!(
        refused.contains("writing 49 pages prepared 25000"),
        "{refused}"
    );
}

/// With no capture, zero bytes are copied; under one, bytes copied equal pages
/// written times a page's bytes; and the hash after a tick reads the written pages.
#[cfg(debug_assertions)]
fn copies_law(cell: Cell, fault: Option<Fault>) -> Check {
    let (law, mut run) = (cell.law(), Run::new(cell));
    #[cfg(debug_assertions)]
    if let Some(fault) = fault {
        run.sim.inject(fault);
    }
    let _ = fault;
    let (copied, hashed) = run.counted();
    if copied != law.copied {
        return Err(format!(
            "{cell:?}: a tick copied {copied} bytes; its pages written are {} bytes",
            law.copied
        ));
    }
    if hashed != law.hashed {
        return Err(format!(
            "{cell:?}: the hash read {hashed} bytes; the written pages hold {}",
            law.hashed
        ));
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_tick_copies_the_pages_it_writes_under_a_capture_and_nothing_without_one() {
    for cell in cells() {
        copies_law(cell, None).unwrap();
        if cell.cadence == Cadence::None {
            assert_eq!(cell.law().copied, 0);
        }
    }
    // The law itself, at one cell worked by hand: 250 movers fill one 512-row page.
    let cell = cells().into_iter().find(|c| {
        (
            c.moving.entities,
            c.moving.percent,
            c.moving.clustered,
            c.rows,
            c.cadence,
        ) == (25_000, 1, true, 512, Cadence::EveryTick)
    });
    let law = cell.unwrap().law();
    assert_eq!((law.pages, law.copied, law.hashed), (1, 512 * 48, 512 * 48));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_store_that_copies_a_page_nobody_wrote_is_refused() {
    let cell = cells()
        .into_iter()
        .find(|c| c.cadence == Cadence::EveryTick && c.moving.percent == 1);
    let refused = copies_law(cell.unwrap(), Some(Fault::CopyOnCapture)).unwrap_err();
    assert!(refused.contains("a tick copied"), "{refused}");
}
