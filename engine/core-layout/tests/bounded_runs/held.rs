//! `1190/bounded-turns` fails, and what fails it is held by name (LLP 1190 C4).
//!
//! A core turn polls its layout driver's checkpoints to completion before it returns, so
//! a host waits for the whole turn; and a release owner dropped with work queued frees
//! all of it in one call. While the awaited record holds the row named here, every such
//! reading past the bound is an entry of this file with the reading recorded for it, and
//! the check refuses a reading past the bound that no entry names, a reading more than
//! `NOISE` above its entry's, an entry that names no reading, and an entry whose reading
//! meets the bound: that entry is deleted, and with the last of them the row, which
//! turns the property over. Once the row is gone every reading is held to the bound.
use super::*;
use exact_layout::{
    Available, ConstraintSpace, DeterministicShaper, EnvRevision, LayoutReleases, LayoutUnit,
    LiveJob, Poll, Shaper, SimpleTree, SolverRegistry,
};

/// The row of `engine/core-plan/tests/awaited.tsv` these readings stand under.
pub(super) const ROW: &str = "cost.turn-checkpoints";
/// What a held reading may exceed its recorded reading by, as a run of
/// `layout/block/awaited.toml` may.
const NOISE: f64 = 0.05;

/// Whether the awaited record still holds the row.
pub(super) fn stands() -> bool {
    let table = include_str!("../../../core-plan/tests/awaited.tsv");
    table.lines().any(|l| l.split('\t').next() == Some(ROW))
}

/// Each whole turn past the bound, by tree and host call, with its recorded reading.
pub(super) const TURNS: &[(&str, u64)] = &[
    ("list layout", 954_598_692),
    ("list resize", 740_846_487),
    ("list revalidate", 37_413_139),
    ("list retirement", 85_832_721),
    ("grid layout", 912_157_067),
    ("grid resize", 625_062_984),
    ("grid revalidate", 29_398_309),
    ("grid retirement", 72_600_542),
    ("dense-grid layout", 192_931_426),
    ("dense-grid resize", 149_743_433),
    ("dense-grid revalidate", 6_491_230),
    ("dense-grid retirement", 10_379_100),
    ("removal layout", 471_929_198),
    ("removal resize", 280_168_376),
    ("removal revalidate", 137_614_729),
    ("removal retirement", 35_276_812),
    ("release layout", 938_057_503),
    ("release resize", 734_013_927),
    ("release revalidate", 36_969_644),
    ("release retirement", 85_973_180),
    ("styled-words layout", 469_034_185),
    ("styled-words resize", 249_287_153),
    ("styled-words revalidate", 35_451_813),
    ("styled-words retirement", 43_136_900),
];

/// Each ending of a release owner dropped with the list queued, with its recorded reading.
pub(super) const ENDINGS: &[(&str, u64)] = &[
    ("queued-owner", 43_226_925),
    ("unwind-owner", 43_614_256),
    ("owned-job-and-final-owner", 43_175_453),
];

/// The calls of a turn that unmounts a box whose children stay, summed, on the pass that
/// shows the most: the list's root and a box in the middle of a tree over 10,000 boxes.
pub(super) const UNMOUNTS: &[(&str, u64)] = &[
    ("unmount list-root", 3_134_607_491),
    ("unmount mid-tree", 3_403_604_178),
];

/// What the readings and their entries do not agree on.
pub(super) fn verdict(readings: &[(String, u64)], held: &[(&str, u64)], row: bool) -> Vec<String> {
    let mut failures = vec![];
    let entry = |name: &str| held.iter().find(|(n, _)| *n == name).map(|e| e.1);
    for (name, reading) in readings {
        let recorded = entry(name).filter(|_| row);
        match recorded {
            _ if *reading <= BOUND => (),
            None if row => failures.push(format!(
                "{name} reads {reading}, past the bound, and no entry names it"
            )),
            None => failures.push(format!("{name} reads {reading}, past the bound")),
            Some(was) if *reading as f64 > was as f64 * (1. + NOISE) => failures.push(format!(
                "{name} reads {reading}, more than {NOISE} above the {was} recorded"
            )),
            Some(_) => (),
        }
    }
    for (name, was) in held.iter().filter(|_| row) {
        match readings.iter().find(|(n, _)| n == name) {
            None => failures.push(format!("{name}, recorded at {was}, names no reading")),
            Some((_, reading)) if *reading <= BOUND => failures.push(format!(
                "{name} reads {reading} and meets the bound: delete its entry, and with the \
                 last entry the row {ROW}, which turns `1190/bounded-turns` over"
            )),
            Some(_) => (),
        }
    }
    failures
}

#[test]
fn a_held_reading_is_judged_by_its_entry_and_the_bound() {
    let read = |n: u64| vec![("list layout".to_string(), n)];
    let held: &[(&str, u64)] = &[("list layout", 2_000_000)];
    let refused = |readings: &[(String, u64)], held, row, why: &str| {
        let failures = verdict(readings, held, row);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(failures[0].contains(why), "{failures:?}");
    };
    assert!(verdict(&read(2_000_000), held, true).is_empty());
    assert!(verdict(&read(1_500_000), held, true).is_empty());
    assert!(verdict(&read(2_100_000), held, true).is_empty());
    refused(&read(2_100_001), held, true, "above the 2000000 recorded");
    refused(&read(1_000_000), held, true, "meets the bound");
    refused(&read(1_000_001), &[], true, "no entry names it");
    refused(&[], held, true, "names no reading");
    // Without the row an entry excuses nothing, and a reading under the bound owes none.
    refused(&read(2_000_000), held, false, "past the bound");
    assert!(verdict(&read(1_000_000), held, false).is_empty());
    assert!(verdict(&read(1_000_000), &[], true).is_empty());
}

fn solvers() -> SolverRegistry {
    let mut r = SolverRegistry::new(exact_layout_block::block_factory);
    exact_layout_flex::register_flex(&mut r);
    exact_layout_grid::register_grid(&mut r);
    r
}

fn space(width: i32) -> ConstraintSpace {
    ConstraintSpace::root(
        [
            Available::Definite(LayoutUnit::from_raw(width * 64)),
            Available::MaxContent,
        ],
        EnvRevision(1),
    )
}

/// The list laid out once in a job of `owner`, every shaping reply delivered.
fn laid_out<O: std::borrow::Borrow<LayoutReleases>>(job: &mut LiveJob<SimpleTree, O>) {
    loop {
        match job.step(&mut Budget::new(u32::MAX)) {
            Poll::Yielded => (),
            Poll::Done(_) => return,
            Poll::Refused(reason) => panic!("{reason:?}"),
            Poll::NeedsShaping(batch) => {
                for (ticket, input) in batch.requests {
                    let run = DeterministicShaper::default().shape(&input.request());
                    job.deliver_shaping(ticket, Ok(run)).unwrap();
                }
            }
        }
    }
}

/// A release owner dropped with the list queued frees it in one call, which the layout
/// engine's interface leaves to its host: the owner dropped after its job, dropped by an
/// unwind, and destroyed with the job that carries it.
#[test]
#[ignore = "release arm64 macOS instruction readings; run alone"]
fn an_owner_dropped_with_work_queued() {
    assert!(!cfg!(debug_assertions));
    // Each ending is read four times and judged, as a poll is, by the least it can hold
    // of the call's own instructions: the platform's allocator returns freed regions to
    // the kernel, whose work the counter bills to the call.
    let read = |name: &str, f: &dyn Fn() -> (u64, u64)| {
        let passes: Vec<_> = (0..4).map(|_| vec![f()]).collect();
        judged(name, &passes)
    };
    let sample = |f: &mut dyn FnMut()| {
        let (_, cost, system) = counter::marked(f);
        (cost.instructions, system)
    };
    let queued = |unwind: bool| {
        let owner = LayoutReleases::default();
        let (data, root, solver) = build(Tree::List);
        let mut job = owner.job(1, 1, data, solvers());
        job.start(root, space(390), solver).unwrap();
        laid_out(&mut job);
        let (_, job_drop, _) = counter::marked(|| drop(job));
        assert!(job_drop.instructions <= BOUND);
        let mut owner = Some(owner);
        sample(&mut || {
            let owner = owner.take();
            if unwind {
                let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                    let _owner = owner;
                    std::panic::resume_unwind(Box::new(()));
                }));
                assert!(unwind.is_err());
            } else {
                drop(owner);
            }
        })
    };
    let owned = || {
        let (data, root, solver) = build(Tree::List);
        let mut session = LayoutReleases::default().into_job(1, 1, data, solvers());
        session.start(root, space(390), solver).unwrap();
        laid_out(&mut session);
        let mut session = Some(session);
        sample(&mut || drop(session.take()))
    };
    let endings: [(&str, &dyn Fn() -> (u64, u64)); 3] = [
        ("queued-owner", &|| queued(false)),
        ("unwind-owner", &|| queued(true)),
        ("owned-job-and-final-owner", &owned),
    ];
    let mut readings = vec![];
    for (name, ending) in endings {
        let (peak, raw, _) = read(name, ending);
        println!("END list {name} {peak} raw {raw}");
        readings.push((name.to_string(), peak));
    }
    let failures = verdict(&readings, ENDINGS, stands());
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
