//! LLP 1187 §3 and §9. The phones' records, read by the judge of the Metal record under the
//! Vulkan executor's bars: its cold launch may take as long as the reference's. Each record
//! holds misses, and the second what its driver leaves unread, so each test states its
//! record's findings whole; a record that meets every bar is held to no findings at all.
#[path = "../../measurements/admission.rs"]
mod judge;

/// The Adreno 722 phone's second reading (Vulkan 1.3, the core profile).
const RECORD: &str = include_str!("../admission.tsv");
/// The Pixel 5's reading (Adreno 620, Vulkan 1.1, the legacy profile).
const PIXEL_5: &str = include_str!("../admission-pixel-5.tsv");

/// A Vulkan record's findings, each process by itself.
fn findings(record: &str) -> Vec<String> {
    judge::findings_by(judge::VULKAN_BARS, record)
}

/// Each process's paired CPU ratio on the 2,000-draw frame: the median over its 24 pairs of
/// blocks. The judge does not read it; it holds one executor's median to the other's.
fn paired(record: &str) -> Vec<f64> {
    let rows = record
        .lines()
        .filter(|line| line.starts_with("frame") && line.contains("\theavy\t"));
    rows.map(|line| {
        let ratio = line.split('\t').nth(5).unwrap();
        ratio.split(',').next().unwrap().parse().unwrap()
    })
    .collect()
}

/// The steady frame is met in every process and the warm launch is read and met. The cold
/// launch takes longer than the reference's in every process, and misses. On the 2,000-draw
/// frame the median of each process's paired ratios is under the bar (0.780 to 0.794 against
/// 0.85) and the largest of them is over it (1.711, 1.141 and 0.881). The judge, which holds
/// the two medians to each other, finds the frame met in two processes and missed in the
/// first, whose blocks ran from 534 to 1,205 us.
#[test]
fn the_adreno_722_record_meets_the_warm_launch_misses_the_cold_and_meets_2_000_draws_in_two_processes_of_three()
 {
    let found = findings(RECORD);
    let expected = [
        "process 1: 2,000-draw CPU (us) 694.05286 exceeds 608.14848",
        "process 1: cold pipelines (ms) 121.59516 exceeds 70.92760",
        "process 2: cold pipelines (ms) 118.05057 exceeds 70.62307",
        "process 3: cold pipelines (ms) 82.41130 exceeds 70.60245",
    ];
    assert_eq!(found, expected);
    assert_eq!(paired(RECORD), [0.77956, 0.78906, 0.79436]);
    eprintln!("{}", found.join("\n"));
}

/// The steady frame is met in every process. The 2,000-draw frame misses in each (the median
/// of its paired ratios is 0.903 to 0.917, against 0.85). The cold launch is no longer than
/// the reference's in two processes, which meet, and longer in the first, which misses. No
/// warm launch is a reading: the profile the record was read on asked the driver nothing of
/// how it made a pipeline. The indirect fixture did not run on this profile, and the record
/// says so.
#[test]
fn the_adreno_620_record_meets_the_steady_frame_misses_2_000_draws_meets_the_cold_launch_in_two_processes_of_three_and_misses_it_in_the_first_and_leaves_the_warm_launch_unread()
 {
    let found = findings(PIXEL_5);
    let expected = [
        "process 1: 2,000-draw CPU (us) 1052.89807 exceeds 1016.26203",
        "process 1: cold pipelines (ms) 94.48886 exceeds 84.55553",
        "process 1: warm pipelines (ms) unread",
        "process 2: 2,000-draw CPU (us) 1068.66465 exceeds 1001.94413",
        "process 2: warm pipelines (ms) unread",
        "process 3: 2,000-draw CPU (us) 1049.59955 exceeds 1012.76815",
        "process 3: warm pipelines (ms) unread",
    ];
    assert_eq!(found, expected);
    // Held to half the reference's time, as every other executor's is, each process misses.
    let halved = judge::findings(PIXEL_5);
    let cold: Vec<_> = halved.iter().filter(|f| f.contains("cold")).collect();
    let expected = [
        "process 1: cold pipelines (ms) 94.48886 exceeds 42.27776",
        "process 2: cold pipelines (ms) 70.93136 exceeds 43.10644",
        "process 3: cold pipelines (ms) 75.49631 exceeds 42.87537",
    ];
    assert_eq!(cold, expected);
    assert_eq!(paired(PIXEL_5), [0.90345, 0.91693, 0.91282]);
    assert!(PIXEL_5.contains(
        "\n# indirect\tNOT RUN: sized robust index fetch unavailable (robustness2 and maintenance5)\n"
    ));
    eprintln!("{}", found.join("\n"));
}

/// The phone script's launches walked with nothing built or run (`android-reading dry
/// [status...]`): each reading exits with the next status given, and what the walk prints is
/// what the reading's record would hold.
#[cfg(unix)]
fn dry(statuses: &[&str]) -> (Option<i32>, String, String) {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/android-reading");
    let walk = std::process::Command::new(script)
        .arg("dry")
        .args(statuses)
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (walk.status.code(), text(walk.stdout), text(walk.stderr))
}

/// What `corpus [word]` would run on a phone of a test executable, from the executable's
/// `--list` (`android-reading list [word]`).
#[cfg(unix)]
fn listed(list: &str, word: Option<&str>) -> Vec<String> {
    use std::{io::Write, process::Stdio};
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/android-reading");
    let mut step = std::process::Command::new(script);
    step.arg("list").args(word);
    let mut step = step
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut given = step.stdin.take().unwrap();
    given.write_all(list.as_bytes()).unwrap();
    drop(given);
    let out = step.wait_with_output().unwrap();
    assert!(out.status.success());
    let names = String::from_utf8(out.stdout).unwrap();
    names.lines().map(str::to_owned).collect()
}

/// The tests that are dealt a loss, a failure or a refusal in place of the driver's answer
/// (`injected-tests`) are given to no phone: not by the default run, not by a run filtered
/// to a word of their names or to one of them whole, and not by name in the script. Every
/// other test is given.
#[cfg(unix)]
#[test]
fn a_phone_is_given_no_test_that_injects_a_fault() {
    let injected: Vec<&str> = include_str!("../injected-tests").lines().collect();
    let six = "corpus::launch_tests::a_loss_beside_a_failure_is_answered_whole_and_once_in_each_finishing_order";
    assert!(injected.contains(&six));
    // A driver's reports withheld are an answer dealt in its place too, and that test a seed.
    let fewer = "corpus::launch_tests::seeded_driver_report_of_fewer_pipelines_than_it_made_leaves_the_warm_launch_unread";
    assert!(injected.contains(&fewer));
    let plain = [
        "corpus::launch_tests::a_warm_launch_counts_the_pipelines_the_cache_served_whole",
        "corpus::exact_corpus_on_the_same_adapter",
        "lifetimes::a_slow_oldest_frame_is_waited_for",
    ];
    // An executable's `--list`: each test's name, then their count.
    let names = || plain[..1].iter().chain(&injected).chain(&plain[1..]);
    let mut list: String = names().map(|name| format!("{name}: test\n")).collect();
    list += &format!("\n{} tests, 0 benchmarks\n", names().count());
    assert_eq!(listed(&list, None), plain);
    assert_eq!(listed(&list, Some("launch_tests")), plain[..1]);
    assert_eq!(listed(&list, Some("lifetimes::")), plain[2..]);
    // Nor is a seed, whatever it plants: it hands the driver the executor's own wrong work.
    let seed = "lifetimes::seeded_early_reuse_crosses_the_completion_bound";
    let seeded = format!("{seed}: test\n{list}");
    assert_eq!(listed(&seeded, None), plain);
    assert_eq!(listed(&seeded, Some("seeded_")), [""; 0]);
    let script = include_str!("../android-reading");
    for name in injected {
        assert_eq!(listed(&list, Some(name)), [""; 0], "{name}");
        let leaf = name.rsplit("::").next().unwrap();
        assert!(!script.contains(leaf), "the script runs {name} by name");
        // `launch` runs the probe's tests, by names it puts together.
        assert!(!name.starts_with("corpus::probe::"), "{name}");
    }
}

/// A launch discarded after its pipelines compiled (status 79) voids its variant: the rows
/// the variant had given never reach the record, and the fresh variant's are its only rows.
#[cfg(unix)]
#[test]
fn a_variant_baked_afresh_leaves_the_record_one_row_for_each_launch() {
    // Process 1: cold succeeds and the reference is discarded. Process 2, which begins with
    // the reference: it and the cold launch succeed and the warm launch is discarded for
    // load, then taken. Process 3: the cold launch is discarded at once.
    let (status, record, walk) = dry(&["0", "79", "0", "0", "0", "0", "0", "77", "0", "79"]);
    assert_eq!(status, Some(0), "{walk}");
    // The reader refuses a second row for one launch of one process.
    let (readings, unread) = judge::readings(&record);
    assert!(unread.is_empty());
    for reading in readings {
        assert!(reading[3].is_some() && reading[4].is_some(), "{record}");
    }
    let rows = record.lines().filter(|line| line.starts_with("launch"));
    assert_eq!(rows.count(), 9, "{record}");
    for (process, launch) in [(1, "wgpu"), (3, "cold")] {
        let dropped = format!(
            "# process {process}: its {launch} launch was discarded after its pipelines compiled; the rows its variant gave are dropped"
        );
        assert!(record.contains(&dropped), "{record}");
    }
    assert_eq!(walk.matches("bake cold").count(), 2, "{walk}");
}

/// A warm launch the cache did not serve whole (status 78) is no reading and no discard:
/// its variant's other rows are printed and the run returns failure.
#[cfg(unix)]
#[test]
fn an_unread_warm_launch_keeps_its_variant_s_other_rows() {
    let (status, record, walk) = dry(&["0", "0", "78"]);
    assert_eq!(status, Some(1), "{walk}");
    let found = findings(&record);
    assert!(
        found.contains(&"process 1: warm pipelines (ms) unread".to_owned()),
        "{found:?}"
    );
    assert_eq!(
        record.lines().filter(|l| l.starts_with("launch")).count(),
        8
    );
}

/// A phone that discards every launch ends the reading, by the name of the limit it met,
/// with no row of the variant it stopped in. One discard fewer and the reading goes on.
#[cfg(unix)]
#[test]
fn a_phone_that_discards_every_launch_ends_the_reading_by_name() {
    for (discard, most, exit, name) in [
        (
            "79",
            3,
            76,
            "rebake limit: cold0 was baked afresh 3 times and its cold launch was discarded after its pipelines compiled again",
        ),
        (
            "77",
            5,
            75,
            "retake limit: the cold launch of cold0 was discarded for load or temperature 6 times",
        ),
    ] {
        let (status, record, walk) = dry(&vec![discard; most + 1]);
        assert_eq!(status, Some(exit), "{discard}: {walk}");
        assert!(walk.contains(name), "{walk}");
        assert!(!record.contains("launch\t"), "{record}");
        let (status, record, walk) = dry(&vec![discard; most]);
        assert_eq!(status, Some(0), "{discard}: {walk}");
        assert_eq!(
            record.lines().filter(|l| l.starts_with("launch")).count(),
            9
        );
    }
}

/// A variant's warm launch follows a cold launch of the same bake that returned success,
/// which wrote the variant's saved cache whole through the directory the reading checks. So
/// a variant baked afresh needs no saved cache removed, and the script removes none by its
/// path, which a link could stand in for.
#[cfg(unix)]
#[test]
fn a_fresh_bake_removes_no_saved_cache_and_its_warm_launch_follows_its_cold_launch() {
    // One launch discarded after its pipelines compiled, at each place in the walk.
    for spent in 0..9 {
        let mut statuses = vec!["0"; spent];
        statuses.push("79");
        let (status, _, walk) = dry(&statuses);
        assert_eq!(status, Some(0), "{walk}");
        assert_eq!(walk.matches("bake cold").count(), 1, "{walk}");
        assert!(!walk.contains("saved cache"), "{walk}");
        // Whether each variant's cold launch has succeeded since the variant was baked.
        let mut saved = [false; 3];
        for line in walk.lines() {
            if let Some(baked) = line.strip_prefix("bake cold") {
                saved[baked[..1].parse::<usize>().unwrap()] = false;
            } else if let Some((launch, status)) = line.split_once("' -> ") {
                let mut words = launch.rsplit(' ');
                let variant: usize = words.next().unwrap().parse().unwrap();
                match (words.next().unwrap(), status) {
                    ("cold", "0") => saved[variant] = true,
                    ("warm", _) => assert!(saved[variant], "{spent}: {walk}"),
                    _ => {}
                }
            }
        }
        assert_eq!(saved, [true; 3], "{walk}");
    }
    let script = include_str!("../android-reading");
    let removals = script
        .lines()
        .filter(|line| line.contains("rm ") && line.contains("saved-caches"));
    assert_eq!(removals.collect::<Vec<_>>(), [""; 0]);
}

/// A phone that stays hot ends the reading by the name of its cooling limit, with a status of
/// its own, after 20 waits of 30 seconds: before any launch, or between two. One hot check
/// fewer and the reading goes on.
#[cfg(unix)]
#[test]
fn a_phone_that_stays_hot_ends_the_reading_by_name() {
    let name = "android-reading stopped at its cooling limit: the phone was still at thermal status 2 after cooling for 10 minutes";
    let mut hot = vec!["thermal"];
    hot.extend(["2"; 21]);
    let (status, record, walk) = dry(&hot);
    assert_eq!(status, Some(74), "{walk}");
    assert!(walk.contains(name), "{walk}");
    assert_eq!(walk.matches("; cooling").count(), 20, "{walk}");
    assert!(
        !record.contains("launch\t") && !walk.contains(" -> "),
        "{walk}"
    );

    let (status, record, walk) = dry(&hot[..21]);
    assert_eq!(status, Some(0), "{walk}");
    assert_eq!(walk.matches("; cooling").count(), 20, "{walk}");
    let rows = record.lines().filter(|l| l.starts_with("launch"));
    assert_eq!(rows.count(), 9);

    // Cool for two launches, then hot: the variant's held rows never reach the record.
    let mut later = vec!["0", "0", "thermal", "0", "0"];
    later.extend(["3"; 21]);
    let (status, record, walk) = dry(&later);
    assert_eq!(status, Some(74), "{walk}");
    assert!(
        walk.contains(&name.replace("status 2", "status 3")),
        "{walk}"
    );
    assert_eq!(walk.matches(" -> 0").count(), 2, "{walk}");
    assert!(!record.contains("launch\t"), "{record}");
}
