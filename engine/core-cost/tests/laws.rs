//! LLP 1190 C9's cost laws on the core as its product links it, at 10, 100, 1,000 and
//! 10,000 rows in retired instructions, through `engine/cost`'s law: a flat operation costs
//! at most 1.25 times as much at each larger size as at 10 (a reply after the per-byte
//! decoder allowance `engine/cost` declares), and a bulk one at most 12 times per tenfold
//! over each interval. The operations are Rows', a scroll's, a one-row reply into a keyed
//! list, and Notes' seven turns. Every law is read and every failure reported. The current
//! engine's press is the control leg: the same reading of it must hold the flat law, or the
//! instrument is refused.
//!
//! The counter these readings take exists only on macOS, so the file compiles only there.
#![cfg(target_os = "macos")]
#[path = "../../cost/src/resident.rs"]
mod resident;

use exact_core_cost::drive::{by_kind, cheapest as lowest, rows_op_with, total, Op, Options};
use exact_core_cost::*;
use exact_engine_cost::{law, Sample};

/// `engine/cost`'s declared decoder allowances, instructions per body byte.
const DECODE: f64 = 123.;
const NOTES_DECODE: f64 = 122.;
const FLAT: f64 = 1.25;
const SIZES: [usize; 4] = [10, 100, 1_000, 10_000];

#[derive(Clone, Copy, PartialEq)]
enum Law {
    Flat,
    /// A reply: its work after the decoder allowance, floored at one instruction.
    Residual,
    Bulk,
}

fn none<E>(_: &E) {}

/// The cheapest of five readings after two warm ones: the work, the action (every input
/// bracket) and the bytes of the body the reading names.
fn cheapest(mut reading: impl FnMut() -> Sample) -> (f64, f64, usize) {
    let v: Vec<Sample> = (0..7).map(|_| reading()).skip(2).collect();
    let phases = lowest(&v);
    let action = by_kind(&phases)["input"].as_u64().unwrap_or(0) as f64;
    (total(&phases) as f64, action, v[0].body_bytes)
}

/// Each growth `law` judges over `reads`, one a size, with its bound: a flat operation or a
/// residual from the first size to every larger one, against the flat bound; a bulk one
/// over every interval, against twelve times per tenfold of it.
fn growths(law: Law, reads: &[f64]) -> Vec<(usize, usize, f64, f64)> {
    let pairs: Vec<(usize, usize)> = match law {
        Law::Bulk => (1..SIZES.len()).map(|i| (i - 1, i)).collect(),
        _ => (1..SIZES.len()).map(|i| (0, i)).collect(),
    };
    let bound = |a: usize, b: usize| match law {
        Law::Bulk => 12f64.powf((SIZES[b] as f64 / SIZES[a] as f64).log10()),
        _ => FLAT,
    };
    (pairs.into_iter())
        .map(|(a, b)| (SIZES[a], SIZES[b], reads[b] / reads[a], bound(a, b)))
        .collect()
}

/// Print `name`'s growths and return each that breaks its bound.
fn judge(name: &str, law_: Law, reads: &[f64]) -> Vec<String> {
    let judged = growths(law_, reads);
    let whole = reads[SIZES.len() - 1] / reads[0];
    println!("LAW core {name} {whole} judged {judged:?}");
    (judged.into_iter())
        .filter_map(|(a, b, growth, bound)| {
            let why = law(growth, bound, None).err()?;
            Some(format!("{name} from {a} to {b}: {why}"))
        })
        .collect()
}

#[test]
#[ignore = "release arm64 macOS instruction readings; run alone"]
fn the_core_meets_the_cost_laws() {
    assert!(
        !cfg!(debug_assertions),
        "cost requires cargo test --release"
    );
    let rows = decode(product::rows::BYTES);
    let scroll = decode(product::scroll::BYTES);
    let (list, window) = (decode(product::list::BYTES), decode(product::window::BYTES));
    // A Rows reading as its law reads it: a reply's work after its decoder allowance.
    let read = |op: Op, (work, _, bytes): (f64, f64, usize)| match op {
        Op::One(_) | Op::Equal => (work - DECODE * bytes as f64).max(1.),
        _ => work,
    };
    let press = Op::Press(0);
    let control: Vec<f64> = (SIZES.iter())
        .map(|&n| {
            let plan = product::rows::BYTES;
            let o = Options::default();
            read(
                press,
                cheapest(|| rows_op_with(interim(plan), n, press, none, &o)),
            )
        })
        .collect();
    for (a, b, growth, bound) in growths(Law::Flat, &control) {
        law(growth, bound, None)
            .unwrap_or_else(|why| panic!("the control leg fails from {a} to {b}: {why}"));
    }
    println!(
        "LAW current press {}",
        control[SIZES.len() - 1] / control[0]
    );
    let mut failures = vec![];
    for (op, law_) in [
        (Op::Press(0), Law::Flat),
        (Op::One(0), Law::Residual),
        (Op::Equal, Law::Residual),
        (Op::Scroll, Law::Flat),
        (Op::All, Law::Bulk),
        (Op::Insert(0), Law::Bulk),
        (Op::Move, Law::Bulk),
    ] {
        let reads: Vec<f64> = (SIZES.iter())
            .map(|&n| {
                let o = Options::default();
                let reading = cheapest(|| match op {
                    Op::Scroll => rows_op_with(product::scroll::core(&scroll), n, op, none, &o),
                    _ => rows_op_with(product::rows::core(&rows), n, op, none, &o),
                });
                read(op, reading)
            })
            .collect();
        failures.extend(judge(&op.name(10), law_, &reads));
    }
    // The one-row reply into the rows as a keyed list, mounted whole and windowed.
    let op = Op::One(0);
    for name in ["list", "window"] {
        let reads: Vec<f64> = (SIZES.iter())
            .map(|&n| {
                let reading = cheapest(|| match name {
                    "list" => {
                        let e = product::list::core(&list);
                        rows_op_with(e, n, op, none, &Options::default())
                    }
                    _ => {
                        let e = product::window::core(&window);
                        rows_op_with(e, n, op, none, &Options::default())
                    }
                });
                read(op, reading)
            })
            .collect();
        failures.extend(judge(
            &format!("{name}-{}", op.name(10)),
            Law::Residual,
            &reads,
        ));
    }
    // Notes' seven turns by `engine/cost`'s number, each by the law C9 states for it: a
    // reply's action after its decoder allowance, floored at one instruction and read
    // against a base of at least four.
    let notes = decode(product::notes::BYTES);
    for (turn, name, law_) in [
        (1, "notes-open", Law::Bulk),
        (2, "notes-list-reply", Law::Residual),
        (3, "notes-equal-reply", Law::Residual),
        (4, "notes-press-to-detail", Law::Flat),
        (5, "notes-type", Law::Flat),
        (6, "notes-back", Law::Flat),
        (7, "notes-save-and-refresh", Law::Residual),
    ] {
        let mut reads: Vec<f64> = (SIZES.iter())
            .map(|&n| {
                let run = || exact_engine_cost::run(product::notes::core(&notes), n, turn);
                let (work, action, _) = cheapest(run);
                // The bodies the turn decodes: the list, or the mutation's and the list's.
                let list = |changed| exact_core_cost::notes::list(n, changed).len();
                let bytes = match turn {
                    1 | 3 => list(false),
                    2 => list(true),
                    4 => br#"{"id":1,"title":"Note 1"}"#.len(),
                    7 => br#"{"id":1,"title":"Note 1x"}"#.len() + list(true),
                    _ => 0,
                };
                match law_ {
                    Law::Residual => (action - NOTES_DECODE * bytes as f64).max(1.),
                    _ => work,
                }
            })
            .collect();
        if law_ == Law::Residual {
            reads[0] = reads[0].max(4.);
        }
        failures.extend(judge(name, law_, &reads));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
