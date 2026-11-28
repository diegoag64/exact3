//! Containers that size to their content: rows, columns, wrapping rows and blocks inside
//! every parent that does not stretch them, through both engines.
use super::generated::{outcome, Outcome, Tally};

/// Parents whose alignment leaves a child's width to its content, and one that stretches.
const PARENTS: [&str; 11] = [
    "column width=200 height=120 align-items=\"center\"",
    "column width=200 height=120 align-items=\"start\"",
    "column width=200 height=120 align-items=\"end\"",
    "column width=200 height=120 align-items=\"flex-start\"",
    "column width=200 height=120 align-items=\"flex-end\"",
    "column align-items=\"center\"",
    "row width=200 height=120 align-items=\"center\"",
    "row width=200 height=120",
    "row align-items=\"end\"",
    "column width=200 height=120 direction=\"rtl\" align-items=\"start\"",
    "view width=200",
];
const TARGETS: [&str; 4] = ["row", "column", "row flex-wrap=\"wrap\"", "view"];
const SIZES: [&str; 4] = ["", " width=90", " height=30", " width=90 height=30"];
const JUSTIFY: [&str; 4] = [
    "",
    " justify-content=\"center\"",
    " justify-content=\"end\"",
    " justify-content=\"space-between\"",
];
const SELF: [&str; 2] = ["", " align-self=\"end\""];
const DIRECTION: [&str; 2] = ["", " direction=\"rtl\""];
/// The wrapper between the parent and the target in the nested half.
const WRAPPER: &str = "column align-items=\"center\"";

/// Every generated case: its name and source.
pub fn cases() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for nested in [false, true] {
        for parent in PARENTS {
            for (t, target) in TARGETS.iter().enumerate() {
                let justify: &[&str] = if t == 3 { &JUSTIFY[..1] } else { &JUSTIFY };
                for size in SIZES {
                    for j in justify {
                        for item in SELF {
                            for direction in DIRECTION {
                                let mut s = format!("component App\n  view\n    {parent}\n");
                                let mut pad = 6;
                                if nested {
                                    s += &format!("      {WRAPPER}\n");
                                    pad = 8;
                                }
                                let p = " ".repeat(pad);
                                s += &format!("{p}{target}{size}{j}{direction}\n");
                                s += &format!("{p}  view width=40 height=10{item}\n");
                                s += &format!("{p}  view width=40 height=10\n");
                                let name = format!(
                                    "{}\t{parent}\t{target}{size}{j}{item}{direction}",
                                    if nested { "nested" } else { "direct" }
                                );
                                out.push((name, s));
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// Run named sources through both engines on every core, in input order.
pub fn run(cases: &[(String, String)], edits: usize) -> Vec<Outcome> {
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(12);
    let mut results: Vec<(usize, Outcome)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|t| {
                std::thread::Builder::new()
                    .stack_size(16 << 20)
                    .spawn_scoped(scope, move || {
                        (t..cases.len())
                            .step_by(threads)
                            .map(|i| (i, outcome(&cases[i].1, edits)))
                            .collect::<Vec<_>>()
                    })
                    .unwrap()
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect()
    });
    results.sort_by_key(|r| r.0);
    results.into_iter().map(|r| r.1).collect()
}

#[test]
fn containers_that_size_to_their_content_lay_out_alike_in_both_engines() {
    let all = cases();
    let mut tally = Tally::default();
    for ((name, _), outcome) in all.iter().zip(run(&all, 0)) {
        tally.note(name, outcome);
    }
    let failures = tally.check("fit-content", 1000);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "prints both engines' frames for the source in EXACT_FIT_PROBE"]
fn probe() {
    use super::super::*;
    let source = std::env::var("EXACT_FIT_PROBE").unwrap().replace('|', "\n");
    let plan = contract::compile(&source).unwrap();
    let (mut core, mut interim) = hosts(&plan, false).unwrap();
    let mut run = Run::default();
    open(&mut run, &mut core, &mut interim);
    for (name, o) in [
        ("core", observe(&mut core, true)),
        ("interim", observe(&mut interim, true)),
    ] {
        println!("{name}: {:?}", o.scene.geometry);
    }
}
