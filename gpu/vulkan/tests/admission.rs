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
        "kept::tests::the_end_drops_what_waits_and_joins_what_runs",
        "corpus::pool_tests::a_run_makes_the_threads_once_and_a_loaded_cache_makes_none",
    ];
    // An executable's `--list`: each test's name, then their count.
    let names = || plain[..1].iter().chain(&injected).chain(&plain[1..]);
    let mut list: String = names().map(|name| format!("{name}: test\n")).collect();
    list += &format!("\n{} tests, 0 benchmarks\n", names().count());
    assert_eq!(listed(&list, None), plain);
    assert_eq!(listed(&list, Some("launch_tests")), plain[..1]);
    assert_eq!(listed(&list, Some("lifetimes::")), plain[2..3]);
    // The compile threads' tests that are dealt a panic, a start refused, a loss as a thread
    // warms or a wait that runs out are of the list by name, and a run filtered to their
    // modules gives a phone only the tests that are dealt nothing.
    let dealt = [
        "kept::tests::a_task_that_panics_on_a_kept_thread_does_not_take_the_threads_with_it",
        "kept::tests::a_thread_that_cannot_start_leaves_its_batch_to_the_asking_thread",
        "kept::tests::a_start_refused_ahead_of_a_batch_leaves_the_next_batch_to_the_asking_thread",
        "kept::tests::an_end_by_a_deadline_leaves_a_thread_inside_its_task_for_a_later_end_to_join",
        "corpus::launch_tests::a_thread_that_cannot_start_leaves_its_pipeline_to_the_calling_thread",
        "corpus::pool_tests::a_device_lost_as_it_warms_its_asking_thread_does_not_open",
        "corpus::pool_tests::a_device_lost_in_a_kept_thread_s_warming_call_is_reported_once",
        "corpus::pool_tests::a_kept_thread_held_in_its_task_past_the_bound_holds_neither_a_loss_nor_a_drop",
        "corpus::pool_tests::a_lost_device_keeps_no_thread_and_its_replacement_warms_anew",
        "corpus::pool_tests::a_warming_pipeline_refused_under_a_restricted_profile_leaves_the_device_whole_and_its_threads_cold",
    ];
    for name in dealt {
        assert!(injected.contains(&name), "a phone is given {name}");
    }
    assert_eq!(listed(&list, Some("kept::")), plain[3..4]);
    assert_eq!(listed(&list, Some("pool_tests")), plain[4..]);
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

/// What `android-reading launch` printed on each phone, whole, a file for each sitting: every
/// `submit` and `call` row and every summary line. The first sitting ran 87 processes
/// (`launch-adreno-722.txt`, `launch-pixel-5.txt`); the three after it ran those and 33 more.
const LAUNCHES: [(&str, [&str; 4]); 2] = [
    (
        "Adreno 722",
        [
            include_str!("../launch-adreno-722.txt"),
            include_str!("../launch-adreno-722-2.txt"),
            include_str!("../launch-adreno-722-3.txt"),
            include_str!("../launch-adreno-722-4.txt"),
        ],
    ),
    (
        "Pixel 5",
        [
            include_str!("../launch-pixel-5.txt"),
            include_str!("../launch-pixel-5-2.txt"),
            include_str!("../launch-pixel-5-3.txt"),
            include_str!("../launch-pixel-5-4.txt"),
        ],
    ),
];

/// What the probes `android-reading launch` now runs printed on the Linux software driver,
/// in the release build: four rounds of each launch setting over three fixtures and of each
/// pipeline setting, every process with its `whole` row.
const SOFTWARE: &str = include_str!("../launch-software.txt");

/// One process of the launch probe: its `submit` row, the native time it summed, and its
/// `call` rows.
struct Process<'a> {
    reading: &'a str,
    elapsed: &'a str,
    native: Option<&'a str>,
    calls: Vec<Call<'a>>,
    /// Its `whole` row: the time from just before its device was created to the frame's
    /// commit, and the device creation's own.
    whole: Option<(&'a str, &'a str)>,
}

struct Call<'a> {
    micros: u64,
    caller: bool,
    first: bool,
    capacity: &'a str,
    beside: usize,
}

/// A row's milliseconds, which every row gives to the microsecond.
fn micros(ms: &str) -> u64 {
    let (whole, part) = ms.split_once('.').unwrap();
    assert_eq!(part.len(), 3, "{ms}");
    whole.parse::<u64>().unwrap() * 1000 + part.parse::<u64>().unwrap()
}

/// Twice the median, which is whole: two middle readings can give half a microsecond.
fn twice(mut micros: Vec<u64>) -> u64 {
    micros.sort_unstable();
    micros[(micros.len() - 1) / 2] + micros[micros.len() / 2]
}

/// The median in milliseconds, exact.
fn median(micros: Vec<u64>) -> String {
    let twice = twice(micros);
    let half = if twice % 2 == 1 { "5" } else { "" };
    format!("{}.{:03}{half}", twice / 2000, twice / 2 % 1000)
}

fn ms(micros: u64) -> String {
    format!("{}.{:03}", micros / 1000, micros % 1000)
}

fn processes(rows: &str) -> Vec<Process<'_>> {
    let summed = " ms in the native pipeline calls, summed over their threads";
    let mut all: Vec<Process<'_>> = vec![];
    for line in rows.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields[0] == "submit" {
            all.push(Process {
                reading: fields[1],
                elapsed: fields[2],
                native: None,
                calls: vec![],
                whole: None,
            });
        } else if fields[0] == "whole" {
            let process = all.last_mut().unwrap();
            assert_eq!(process.reading, fields[1]);
            process.whole = Some((fields[2], fields[3]));
        } else if fields[0] == "call" {
            let process = all.last_mut().unwrap();
            // A process of two timed submissions prints its calls under both their names.
            if fields[1].contains('+') {
                continue;
            }
            assert_eq!(process.reading, fields[1]);
            process.calls.push(Call {
                micros: micros(fields[3]),
                caller: fields[4] == "caller",
                first: fields[5] == "first",
                capacity: fields[8],
                beside: fields[11].parse().unwrap(),
            });
        } else if let Some(native) = line.strip_suffix(summed) {
            let process = all.last_mut().unwrap();
            let (reading, ms) = native.rsplit_once(": ").unwrap();
            assert_eq!(process.reading, reading);
            process.native = Some(ms);
        }
    }
    all
}

/// The settings a subject (`launch`, or the pipeline `p0`) was read under, in the order each
/// was first read.
fn settings<'a>(all: &[Process<'a>], subject: &str) -> Vec<&'a str> {
    let mut seen = vec![];
    for process in all {
        let named = process.reading.split_once(' ');
        if let Some((_, setting)) = named.filter(|(of, _)| *of == subject)
            && !seen.contains(&setting)
        {
            seen.push(setting);
        }
    }
    seen
}

fn under<'p, 'a>(all: &'p [Process<'a>], subject: &str, setting: &str) -> Vec<&'p Process<'a>> {
    let reading = format!("{subject} {setting}");
    all.iter().filter(|p| p.reading == reading).collect()
}

/// The README's table of a subject's readings: a row for each three processes of a setting
/// in the order they ran, each cell the elapsed time and, in brackets, the time inside the
/// native pipeline calls summed over their threads, then the median of the three elapsed.
fn readings(all: &[Process<'_>], subject: &str) -> String {
    let mut table = format!("| `{subject}` under | 1 | 2 | 3 | Median |\n");
    table += "| --- | --- | --- | --- | --- |\n";
    for setting in settings(all, subject) {
        for (n, three) in under(all, subject, setting).chunks(3).enumerate() {
            let cell = |p: &&Process<'_>| match p.native {
                Some(native) => format!("{} ({native})", p.elapsed),
                None => p.elapsed.to_owned(),
            };
            let cells: Vec<_> = three.iter().map(cell).collect();
            let later = if n == 0 {
                ""
            } else {
                ", beside the thread settings"
            };
            let middle = median(three.iter().map(|p| micros(p.elapsed)).collect());
            table += &format!(
                "| `{setting}`{later} | {} | {middle} |\n",
                cells.join(" | ")
            );
        }
    }
    table
}

/// The median and, in brackets, the count of the calls a test keeps; nothing where none.
fn part(calls: &[&Call<'_>], keep: impl Fn(&Call<'_>) -> bool) -> String {
    let kept: Vec<u64> = calls.iter().filter(|c| keep(c)).map(|c| c.micros).collect();
    if kept.is_empty() {
        return String::new();
    }
    format!("{} ({})", median(kept.clone()), kept.len())
}

/// The README's table of the launch fixture's native calls, a row for each setting over
/// every launch under it: the calls; the median of a thread's first call on the asking
/// thread and on a compile thread and of its later calls, each with its count; the calls by
/// the capacity of the processor each began on; and the most calls in flight as one began,
/// with the calls that began so.
fn native_calls(all: &[Process<'_>]) -> String {
    let mut table = "| `launch` under | Calls | First on the asking thread | First on a compile thread | Later on its thread | By capacity | Most in flight |\n".to_owned();
    table += "| --- | --- | --- | --- | --- | --- | --- |\n";
    for setting in settings(all, "launch") {
        let launches = under(all, "launch", setting);
        let calls: Vec<&Call<'_>> = launches.iter().flat_map(|p| &p.calls).collect();
        if calls.is_empty() {
            continue;
        }
        let mut capacities = std::collections::BTreeMap::new();
        for call in &calls {
            *capacities
                .entry(call.capacity.parse::<u32>().unwrap())
                .or_insert(0) += 1;
        }
        let capacities: Vec<_> = capacities
            .iter()
            .map(|(c, n)| format!("{c}: {n}"))
            .collect();
        let most = calls.iter().map(|c| c.beside).max().unwrap();
        let so = calls.iter().filter(|c| c.beside == most).count();
        table += &format!(
            "| `{setting}` | {} | {} | {} | {} | {} | {most} ({so}) |\n",
            calls.len(),
            part(&calls, |c| c.first && c.caller),
            part(&calls, |c| c.first && !c.caller),
            part(&calls, |c| !c.first),
            capacities.join(", "),
        );
    }
    table
}

/// The README's table of a subject over every sitting of a phone, a row for each setting in
/// the order it was first read: the processes that read it, the median, the least and the
/// most of their elapsed times, that median over the reference's, and the median of each
/// sitting, `-` where a sitting did not read the setting.
fn sittings(all: &[Vec<Process<'_>>], subject: &str) -> String {
    let mut seen = vec![];
    for setting in all.iter().flat_map(|sitting| settings(sitting, subject)) {
        if !seen.contains(&setting) {
            seen.push(setting);
        }
    }
    let read = |sitting: &[Process<'_>], setting: &str| -> Vec<u64> {
        let of = under(sitting, subject, setting);
        of.iter().map(|p| micros(p.elapsed)).collect()
    };
    let over = |setting: &str| -> Vec<u64> { all.iter().flat_map(|s| read(s, setting)).collect() };
    let reference = twice(over("reference"));
    let mut table = format!(
        "| `{subject}` under | Read | Median | Least | Most | Of the reference | Sitting 1 | 2 | 3 | 4 |\n"
    );
    table += "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n";
    for setting in seen {
        let every = over(setting);
        // To the nearest hundredth.
        let share = (200 * twice(every.clone()) + reference) / (2 * reference);
        let each = all.iter().map(|sitting| match read(sitting, setting) {
            none if none.is_empty() => "-".to_owned(),
            read => median(read),
        });
        table += &format!(
            "| `{setting}` | {} | {} | {} | {} | {}.{:02} | {} |\n",
            every.len(),
            median(every.clone()),
            ms(*every.iter().min().unwrap()),
            ms(*every.iter().max().unwrap()),
            share / 100,
            share % 100,
            each.collect::<Vec<_>>().join(" | ")
        );
    }
    table
}

/// The README's table of a subject read over both spans, a row for each setting whose
/// processes printed a `whole` row: how many did; the submission's median and, in brackets,
/// its least and most; the same from just before the device was created to the frame's
/// commit; and the device creation's own median.
fn spans(all: &[Process<'_>], subject: &str) -> String {
    let mut table = format!(
        "| `{subject}` under | Read | The submission | From the device's creation | The device's creation |\n"
    );
    table += "| --- | --- | --- | --- | --- |\n";
    let within = |read: Vec<u64>| {
        let (least, most) = (*read.iter().min().unwrap(), *read.iter().max().unwrap());
        format!("{} ({} to {})", median(read), ms(least), ms(most))
    };
    for setting in settings(all, subject) {
        let of = under(all, subject, setting);
        let whole: Vec<_> = of.iter().filter_map(|p| p.whole).collect();
        if whole.is_empty() {
            continue;
        }
        assert_eq!(whole.len(), of.len(), "{subject} {setting}");
        table += &format!(
            "| `{setting}` | {} | {} | {} | {} |\n",
            of.len(),
            within(of.iter().map(|p| micros(p.elapsed)).collect()),
            within(whole.iter().map(|w| micros(w.0)).collect()),
            median(whole.iter().map(|w| micros(w.1)).collect()),
        );
    }
    table
}

/// The README's tables over the four sittings of each phone are what the sittings' rows
/// give, cell for cell, and each number stated of them is the rows' own.
fn the_sittings_are_the_phones_rows(readme: &str) {
    let [adreno, pixel] = LAUNCHES.map(|(phone, files)| {
        let all = files.map(processes);
        assert_eq!(all.each_ref().map(Vec::len), [87, 126, 126, 126], "{phone}");
        // A phone's rows were printed before any probe printed a `whole` row.
        assert!(all.iter().flatten().all(|p| p.whole.is_none()), "{phone}");
        for table in [sittings(&all, "launch"), sittings(&all, "p0")] {
            assert!(
                readme.contains(&table),
                "{phone}: the README lacks\n{table}"
            );
        }
        all
    });
    let over = |all: &[Vec<Process<'_>>; 4], subject: &str, setting: &str| {
        let of = all.iter().flat_map(|s| under(s, subject, setting));
        median(of.map(|p| micros(p.elapsed)).collect())
    };
    let stated = [
        (over(&adreno, "launch", "reference"), "71.6855"),
        (over(&adreno, "launch", "shipped"), "98.4205"),
        (over(&adreno, "launch", "inline"), "90.203"),
        (over(&adreno, "launch", "4,kept"), "70.881"),
        (over(&adreno, "launch", "8,kept"), "78.963"),
        (over(&adreno, "launch", "inline,warm"), "92.193"),
        (over(&adreno, "launch", "8,kept,warm"), "60.002"),
        (over(&adreno, "p0", "shipped"), "15.0915"),
        (over(&adreno, "p0", "warm"), "6.675"),
        (over(&adreno, "p0", "reference"), "5.3135"),
        (over(&pixel, "launch", "reference"), "84.9375"),
        (over(&pixel, "launch", "shipped"), "79.592"),
        (over(&pixel, "launch", "inline"), "100.127"),
        (over(&pixel, "launch", "4,kept"), "97.9975"),
        (over(&pixel, "launch", "8,kept"), "70.3665"),
        (over(&pixel, "launch", "inline,warm"), "97.283"),
        (over(&pixel, "launch", "8,kept,warm"), "64.803"),
        (over(&pixel, "p0", "shipped"), "6.7015"),
        (over(&pixel, "p0", "warm"), "5.482"),
        (over(&pixel, "p0", "reference"), "4.820"),
    ];
    for (read, said) in stated {
        assert_eq!(read, said);
        assert!(readme.contains(said), "the README states no {said}");
    }
}

/// The README's table of both spans on the software driver is what that driver's rows give.
fn the_spans_are_the_software_drivers_rows(readme: &str) {
    let all = processes(SOFTWARE);
    assert_eq!(all.len(), 72);
    for table in [spans(&all, "launch"), spans(&all, "p0")] {
        assert_eq!(
            table.lines().count(),
            if table.contains("`launch`") { 7 } else { 5 }
        );
        assert!(readme.contains(&table), "the README lacks\n{table}");
    }
}

/// The README's three tables for each phone are what the phone's rows give, cell for cell,
/// and each number its three statements rest on is the rows' own. So are its tables over
/// the four sittings of each phone and its table of both spans on the software driver.
#[test]
fn the_launch_tables_are_the_phones_rows() {
    let readme = include_str!("../README.md");
    the_sittings_are_the_phones_rows(readme);
    the_spans_are_the_software_drivers_rows(readme);
    for (phone, [rows, ..]) in LAUNCHES {
        let all = processes(rows);
        assert_eq!(all.len(), 87, "{phone}");
        assert_eq!(all.iter().map(|p| p.calls.len()).sum::<usize>(), 1047);
        for table in [
            readings(&all, "launch"),
            readings(&all, "p0"),
            native_calls(&all),
        ] {
            assert!(
                readme.contains(&table),
                "{phone}: the README lacks\n{table}"
            );
        }
    }
    let [adreno, pixel] = LAUNCHES.map(|(_, [rows, ..])| processes(rows));
    let elapsed = |all: &[Process<'_>], subject: &str, setting: &str| {
        let of = under(all, subject, setting);
        median(of.iter().map(|p| micros(p.elapsed)).collect())
    };
    let call = |all: &[Process<'_>], setting: &str, first: bool, caller: Option<bool>| {
        let launches = under(all, "launch", setting);
        let calls: Vec<&Call<'_>> = launches.iter().flat_map(|p| &p.calls).collect();
        part(&calls, |c| {
            c.first == first && caller.is_none_or(|on| c.caller == on)
        })
    };
    let stated = [
        (elapsed(&adreno, "launch", "reference"), "71.858"),
        (elapsed(&adreno, "launch", "shipped"), "97.0335"),
        (elapsed(&adreno, "launch", "inline"), "85.074"),
        (elapsed(&adreno, "launch", "4,kept"), "100.904"),
        (elapsed(&adreno, "launch", "8,kept"), "100.339"),
        (elapsed(&adreno, "launch", "8"), "146.408"),
        (call(&adreno, "inline", false, None), "3.083 (69)"),
        (call(&adreno, "inline", true, Some(true)), "13.235 (3)"),
        (call(&adreno, "shipped", true, Some(false)), "20.8755 (126)"),
        (call(&adreno, "4,kept", true, None), "38.2795 (12)"),
        (call(&adreno, "8,kept", true, None), "68.170 (24)"),
        (elapsed(&adreno, "p0", "shipped"), "15.450"),
        (elapsed(&adreno, "p0", "reference"), "6.557"),
        (elapsed(&pixel, "launch", "reference"), "85.029"),
        (elapsed(&pixel, "launch", "shipped"), "76.6535"),
        (elapsed(&pixel, "launch", "inline"), "98.443"),
        (elapsed(&pixel, "launch", "8,kept"), "63.272"),
        (elapsed(&pixel, "launch", "8"), "83.917"),
        (call(&pixel, "inline", true, None), "5.740 (3)"),
        (call(&pixel, "inline", false, None), "4.007 (69)"),
        (call(&pixel, "2", true, None), "6.965 (72)"),
        (call(&pixel, "4", true, None), "14.3835 (72)"),
        (call(&pixel, "8,kept", false, None), "17.546 (48)"),
        (call(&pixel, "8", true, None), "21.0985 (72)"),
    ];
    for (read, said) in stated {
        assert_eq!(read, said);
        let said = said.split(' ').next().unwrap();
        assert!(readme.contains(said), "the README states no {said}");
    }
}

/// A table that misstates one reading is not the rows'.
#[test]
#[should_panic(expected = "the README lacks")]
fn seeded_changed_reading_is_refused_as_the_rows_table() {
    let (phone, [rows, ..]) = LAUNCHES[0];
    let changed = rows.replacen(
        "submit\tlaunch inline\t83.089",
        "submit\tlaunch inline\t83.090",
        1,
    );
    assert_ne!(changed, rows);
    let table = readings(&processes(&changed), "launch");
    assert!(
        include_str!("../README.md").contains(&table),
        "{phone}: the README lacks\n{table}"
    );
}

/// Rows with a nine written before the first reading after `key`.
fn raised(rows: &str, key: &str) -> String {
    let at = rows.find(key).expect("a row to change") + key.len();
    format!("{}9{}", &rows[..at], &rows[at..])
}

/// A table that misstates one reading of a later sitting is not the four sittings'.
#[test]
#[should_panic(expected = "the README lacks")]
fn seeded_changed_later_sitting_is_refused_as_the_sittings_table() {
    let (phone, files) = LAUNCHES[1];
    let changed = raised(files[2], "submit\tlaunch 8,kept,warm\t");
    let all = [files[0], files[1], &changed, files[3]].map(processes);
    let table = sittings(&all, "launch");
    assert!(
        include_str!("../README.md").contains(&table),
        "{phone}: the README lacks\n{table}"
    );
}

/// A table that misstates one launch read from its device's creation is not the rows'.
#[test]
#[should_panic(expected = "the README lacks")]
fn seeded_changed_whole_row_is_refused_as_the_spans_table() {
    let changed = raised(SOFTWARE, "whole\tlaunch shipped\t");
    let table = spans(&processes(&changed), "launch");
    assert!(
        include_str!("../README.md").contains(&table),
        "the README lacks\n{table}"
    );
}
