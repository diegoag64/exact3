//! LLP 1172.026.004 §7, check 6: a full disk at every write, and during a rewrite.
use super::full_schedule::{self as schedule, full_disk, reopen, Bench, Call, Fill, Finding};
use super::*;
use std::time::Instant;

struct WebBench(Driver);

fn bench(defect: Defect) -> impl Fn(Files, Rc<Fill>) -> WebBench {
    move |disk, fill| {
        let host = TestHost {
            fill,
            ..TestHost::with_disk(disk)
        };
        let mut driver = directory(host, defect);
        driver.inner.options = Options {
            slice_bytes: 256 * 1024,
            rewrite_floor: 1,
            rewrite_ratio: NonZeroU64::MAX,
            ..Options::default()
        };
        WebBench(driver)
    }
}

impl Bench for WebBench {
    type Store = WebStore<CountedFiles>;

    fn open(&self, epoch: u64) -> Result<Self::Store, Refusal> {
        self.0.open(Path::new(""), epoch)
    }

    fn destroy(&self) -> Result<(), Refusal> {
        self.0.destroy(Path::new(""))
    }

    fn report(&self, allowance: u64) {
        self.0.host.allowance.set(Some(allowance));
    }

    fn phase(&self, store: &Self::Store) -> &'static str {
        match (&store.retired, &store.rewrite) {
            (Some(_), _) => "reclaim",
            (None, Some(rewrite)) if rewrite.ready().is_some() => "publish",
            (None, Some(_)) => "rewrite",
            (None, None) => "freeze",
        }
    }

    fn frozen(&self, store: &Self::Store) -> bool {
        store.state.frozen.is_some()
    }
}

fn check(defect: Defect, first: usize) -> Result<schedule::Report, Finding> {
    let make = bench(defect);
    full_disk(&make, first, &mut |cut, image| reopen(&make, cut, image))
}

/// Every operation that writes has a refused write and a refused flush, and every commit
/// a refusal by the allowance. Returns the census.
fn census(report: &schedule::Report, rewrite_flushes: usize) -> String {
    let count = |op: &str, call: Option<Call>| {
        let here = |point: &&(&str, Option<Call>, usize)| point.0 == op && point.1 == call;
        report.points.iter().filter(here).count()
    };
    let mut census = Vec::new();
    for op in [
        "open",
        "strict commit",
        "relaxed commit",
        "freeze",
        "rewrite",
        "publish",
        "destroy",
    ] {
        for call in [Some(Call::Write), Some(Call::Flush), None] {
            let points = count(op, call);
            // A relaxed commit never flushes, a rewrite flushes only as its run passes
            // each MiB, and only a commit asks the allowance.
            let expected = match (op, call) {
                ("relaxed commit", Some(Call::Flush)) => false,
                ("rewrite", Some(Call::Flush)) => rewrite_flushes > 0,
                (_, Some(_)) => true,
                (_, None) => op.ends_with("commit"),
            };
            assert_eq!(points > 0, expected, "{op} {call:?}: {points} points");
            if points > 0 {
                census.push(format!("{op} {call:?} {points}"));
            }
        }
    }
    assert_eq!(count("rewrite", Some(Call::Flush)), rewrite_flushes);
    // Reclaim reads lengths and writes nothing, so it has no call to refuse.
    let reclaim = |slice: &&(&str, usize)| slice.0 == "reclaim";
    assert!(report.slices.iter().filter(reclaim).count() >= 2);
    assert!(report
        .slices
        .iter()
        .filter(reclaim)
        .all(|slice| slice.1 == 0));
    assert_eq!(count("reclaim", Some(Call::Write)), 0);
    census.join(", ")
}

fn loses_nothing(name: &str, first: usize, rewrite_flushes: usize, least: usize) {
    let start = Instant::now();
    let report = check(Defect::None, first).unwrap();
    let census = census(&report, rewrite_flushes);
    let images: usize = report.points.iter().map(|point| point.2).sum();
    assert!(
        report.points.len() >= 60 && images >= least,
        "{images} images"
    );
    println!(
        "full disk, {name}: {} refusals, {images} images, {} distinct reopened with room and with none, {} maintenance slices, {:?} wall; {census}",
        report.points.len(),
        report.distinct,
        report.slices.len(),
        start.elapsed(),
    );
}

#[test]
fn a_disk_that_fills_at_any_write_loses_nothing_acknowledged() {
    loses_nothing("every tear", schedule::QUICK, 0, 300);
}

/// The reader's comparison runs this script in every build; the store's own reopening of
/// its images is hourly.
#[test]
#[ignore = "seventy runs of a script that writes a run past its 1 MiB flush"]
fn hourly_a_disk_that_fills_past_a_run_flush_loses_nothing_acknowledged() {
    loses_nothing("a run past its 1 MiB flush", schedule::BIG, 2, 120);
}

/// Each seeded store is refused by its own rule, at the operation and call that show it.
#[test]
fn seeded_full_disk_stores_are_refused() {
    let commit = "strict commit";
    for (defect, rule, op, call) in [
        // A full refusal that leaves half its batch in the memtable.
        (Defect::HalfOnFull, schedule::LEFT, commit, None),
        (Defect::IgnoreAllowance, schedule::BEGAN, commit, None),
        (Defect::EarlyAck, schedule::ROWS, commit, None),
        (Defect::HideFullRepair, schedule::NO_HANDLE, commit, None),
        (Defect::ForgetRefusal, schedule::RESUMED, commit, None),
        (
            Defect::ApplyBeforeWrite,
            schedule::LEFT,
            commit,
            Some(Call::Write),
        ),
        (Defect::Retry, schedule::RESUMED, commit, Some(Call::Write)),
        // A rewrite that publishes after its run's flush was refused.
        (
            Defect::PublishUnflushed,
            schedule::WENT_ON,
            "publish",
            Some(Call::Flush),
        ),
    ] {
        // The sound store passes the same script in the check above.
        let found = check(defect, schedule::QUICK).expect_err("a seeded store was accepted");
        assert_eq!(found, Finding { rule, op, call });
        println!("{rule}: {op} {call:?}");
    }
}
