//! LLP 1187 §3 and §9. The phones' records, read by the judge of the Metal record under the
//! Vulkan executor's bars: its cold launch may take as long as the reference's, each read
//! from just before the executor is asked for its device. Each record holds findings, so
//! each test states its record's findings whole; a record that meets every bar is held to
//! no findings at all.
#[path = "../../measurements/admission.rs"]
mod judge;

/// The Adreno 722 phone's third reading (Vulkan 1.3, the core profile).
const RECORD: &str = include_str!("../admission.tsv");
/// The Pixel 5's second reading (Adreno 620, Vulkan 1.1, the legacy profile).
const PIXEL_5: &str = include_str!("../admission-pixel-5.tsv");

/// A Vulkan record's findings: each process by itself, and its cold launch by the medians.
fn findings(record: &str) -> Vec<String> {
    judge::vulkan(record).findings
}

/// The cold bar's finding where a record's launch rows hold the submission alone.
fn unread(of: &str) -> String {
    format!("{of}: cold launch from before its device (ms) unread")
}

/// Each process's paired CPU ratios on the 2,000-draw frame, over its 24 pairs of blocks: the
/// median and the largest. The judge reads neither; it holds one executor's median to the
/// other's.
fn paired(record: &str) -> Vec<[f64; 2]> {
    let rows = record
        .lines()
        .filter(|line| line.starts_with("frame") && line.contains("\theavy\t"));
    rows.map(|line| {
        let ratio = line.split('\t').nth(5).unwrap();
        let mut of = ratio.split(',').map(|n| n.parse().unwrap());
        [of.next().unwrap(), of.nth(1).unwrap()]
    })
    .collect()
}

/// What the driver said of the pipelines each of a record's launches made (its `# cache`
/// rows, as the reading printed them): for each process, the cold launch's pipelines the
/// cache served whole, then the warm launch's pipelines it served in every stage. A warm
/// launch is a reading only where the driver reported all 24 of its pipelines and reported
/// each as served from the cache whole; anything else is refused here by name.
fn held_to_the_cache(record: &str) -> Result<Vec<[u32; 2]>, String> {
    let count = |cell: &str, named: &str| -> Result<u32, String> {
        let number = cell
            .strip_suffix(named)
            .ok_or(format!("{cell:?} is no{named}"))?;
        number.parse().map_err(|_| format!("{cell:?} is no count"))
    };
    let mut said = vec![];
    let mut last: Option<(&str, &str, [u32; 4])> = None;
    for line in record.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["# cache", process, mode, made, reported, whole, stages] => {
                let counts = [
                    count(made, " pipelines")?,
                    count(reported, " reported")?,
                    count(whole, " from the cache whole")?,
                    count(stages, " in every stage")?,
                ];
                last = Some((*process, *mode, counts));
            }
            // The reference prints nothing of a cache, and the cache's size is no launch's.
            ["launch", _, "wgpu", ..] | ["# cache", _, "saved", _] => {}
            ["launch", process, mode, ..] => {
                let of = last.take().filter(|(p, m, _)| (p, m) == (process, mode));
                let (.., [made, reported, whole, stages]) = of.ok_or(format!(
                    "process {process}: no cache row for its {mode} launch"
                ))?;
                if [made, reported] != [24, 24] {
                    return Err(format!(
                        "process {process}: the driver reported on {reported} of the {made} pipelines of its {mode} launch"
                    ));
                }
                match *mode {
                    "cold" => said.push([whole, 0]),
                    // A warm launch loads the cache its process's cold launch saved.
                    "warm" if whole == 24 => said.last_mut().unwrap()[1] = stages,
                    _ => {
                        return Err(format!(
                            "process {process}: its warm launch is no reading, with {whole} of 24 pipelines from the cache whole"
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(said)
}

/// The steady frame and the warm launch are met in every process, and so is the 2,000-draw
/// frame by the judge, which holds the two medians to each other: the median of each
/// process's paired ratios is 0.813 to 0.816, against 0.85, and the largest of them is over
/// it in each (1.227, 1.195 and 1.262). The cold launch is unread: the record's launches
/// were read on the submission and none from before its device, so the bar finds each
/// process and the medians unread, and the submissions are readings, longer than the
/// reference's in the first process and no longer in the others and by the medians. Every
/// warm launch is held to the cache: the driver reported all 24 of its pipelines as served
/// from the cache whole, and none as served in every stage.
#[test]
fn the_adreno_722_record_meets_every_bar_it_reads_and_its_cold_launch_is_unread_from_before_its_device()
 {
    let found = findings(RECORD);
    let expected = ["process 1", "process 2", "process 3", "medians"].map(unread);
    assert_eq!(found, expected);
    let read = judge::vulkan(RECORD).readings;
    let expected = [
        "process 1: cold pipelines (ms) 84.84880 against the reference's 73.17005, longer: a reading, held to no bar",
        "process 2: cold pipelines (ms) 69.72990 against the reference's 70.73005, no longer: a reading, held to no bar",
        "process 3: cold pipelines (ms) 65.73969 against the reference's 71.67234, no longer: a reading, held to no bar",
        "medians: cold pipelines (ms) 69.72990 against the reference's 71.67234, no longer: a reading, held to no bar",
    ];
    assert_eq!(read, expected);
    assert_eq!(
        paired(RECORD),
        [[0.81492, 1.22745], [0.81322, 1.19503], [0.81634, 1.26175]]
    );
    assert_eq!(held_to_the_cache(RECORD), Ok(vec![[0, 0]; 3]));
    let readme = include_str!("../README.md");
    assert!(readme.contains(&format!("`{}`", found[0])));
    assert!(readme.contains(&format!("`{}`", read[0])));
    assert!(
        readme.contains("0.81492, 0.81322 and 0.81634")
            && readme.contains("1.22745, 1.19503 and 1.26175")
    );
    eprintln!("{}\n{}", found.join("\n"), read.join("\n"));
}

/// The steady frame and the warm launch are met in every process. The 2,000-draw frame
/// misses in each (the median of its paired ratios is 0.902 to 0.922, against 0.85). The cold
/// launch is unread, in each process and by the medians: the record's launches were read on
/// the submission, which is no longer than the reference's in every process, a reading. Every
/// warm launch is held to the cache: the driver reported all 24 of its pipelines as served
/// from the cache whole, and all 24 in every stage. The indirect fixture did not run on this
/// profile, and the record says so.
#[test]
fn the_adreno_620_record_misses_2_000_draws_in_each_process_and_its_cold_launch_is_unread_from_before_its_device()
 {
    let found = findings(PIXEL_5);
    let expected = [
        "process 1: 2,000-draw CPU (us) 1070.14763 exceeds 1003.97449".to_owned(),
        unread("process 1"),
        "process 2: 2,000-draw CPU (us) 1075.90391 exceeds 1017.52147".to_owned(),
        unread("process 2"),
        "process 3: 2,000-draw CPU (us) 1077.88287 exceeds 1008.75987".to_owned(),
        unread("process 3"),
        unread("medians"),
    ];
    assert_eq!(found, expected);
    let read = judge::vulkan(PIXEL_5).readings;
    assert!(read.iter().all(|r| r.contains(", no longer: ")), "{read:?}");
    assert_eq!(
        read[3],
        "medians: cold pipelines (ms) 75.05881 against the reference's 84.76209, no longer: a reading, held to no bar"
    );
    // Its submission held to half the reference's, as every other executor's is, misses in
    // each process.
    let halved = judge::findings(PIXEL_5);
    let cold: Vec<_> = halved.iter().filter(|f| f.contains("cold")).collect();
    let expected = [
        "process 1: cold pipelines (ms) 75.31204 exceeds 41.70563",
        "process 2: cold pipelines (ms) 74.02949 exceeds 42.38105",
        "process 3: cold pipelines (ms) 75.05881 exceeds 43.38849",
    ];
    assert_eq!(cold, expected);
    assert_eq!(
        paired(PIXEL_5),
        [[0.92155, 0.96779], [0.90221, 0.97057], [0.90601, 0.97852]]
    );
    assert_eq!(held_to_the_cache(PIXEL_5), Ok(vec![[0, 24]; 3]));
    let readme = include_str!("../README.md");
    assert!(
        readme.contains("0.92155, 0.90221 and 0.90601")
            && readme.contains("0.96779, 0.97057 and 0.97852")
    );
    assert!(PIXEL_5.contains(
        "\n# indirect\tNOT RUN: sized robust index fetch unavailable (robustness2 and maintenance5)\n"
    ));
    eprintln!("{}", found.join("\n"));
}

/// A bar's verdict over a record's three processes, by which of them the judge found over it.
fn verdict(missed: [bool; 3]) -> String {
    let nth = |miss: bool| {
        let at = missed.iter().position(|m| *m == miss).unwrap();
        ["first", "second", "third"][at]
    };
    match missed.iter().filter(|m| **m).count() {
        0 => "met in each process".into(),
        1 => format!(
            "met in two processes of three and missed in the {}",
            nth(true)
        ),
        2 => format!(
            "missed in two processes of three and met in the {}",
            nth(false)
        ),
        _ => "missed in each process".into(),
    }
}

/// The README's "§3 bar" table: a row for each bar the judge holds and a cell for each
/// phone's record. A cell is the judge's verdict over the record's three processes, then
/// each process's reading and the most its bar allows that process, as the judge prints
/// them. The cold launch's cell is its verdict on the whole, from just before the device, in
/// each process and by the medians, or that the record is unread on that clock; either way
/// the submissions follow as readings, which no bar holds.
fn bar_table(records: [&str; 2]) -> String {
    let rows = [
        (
            1,
            "Steady frame, CPU: at most 105 % of the reference's",
            "µs",
        ),
        (
            2,
            "Steady frame, elapsed time: no greater than the reference's",
            "µs",
        ),
        (
            0,
            "2,000-draw frame, CPU: at most 85 % of the reference's",
            "µs",
        ),
        (
            3,
            "Cold launch of 24 pipelines, from just before the device's creation: no longer than the reference's",
            "ms",
        ),
        (
            4,
            "Warm launch, by its submission: at most half its cold launch's",
            "ms",
        ),
    ];
    let mut table = "| §3 bar | A069P, Adreno 722 | Pixel 5, Adreno 620 |\n".to_owned();
    table += "| --- | --- | --- |\n";
    let each = |of: [f64; 3]| format!("{:.5}, {:.5} and {:.5}", of[0], of[1], of[2]);
    for (at, title, unit) in rows {
        let (bar, share) = judge::VULKAN_BARS[at];
        let cells = records.map(|record| {
            let (readings, unread) = judge::vulkan_readings(record);
            assert!(unread.is_empty(), "{unread:?}");
            let missed = readings.map(|reading| {
                let found = judge::judge_by(judge::VULKAN_BARS, reading);
                let over = |finding: &judge::Finding| matches!(finding, judge::Finding::Miss(of, ..) if *of == bar);
                found.iter().any(over)
            });
            let held = |pairs: [[f64; 2]; 3]| {
                format!(
                    "{} {unit} against {}",
                    each(pairs.map(|[native, _]| native)),
                    each(pairs.map(|[_, control]| control * share))
                )
            };
            if at != 3 {
                let pairs = readings.map(|reading| reading[at].expect("a reading of each bar"));
                return format!("{}: {}", verdict(missed), held(pairs));
            }
            let submitted = judge::readings(record).0;
            let submitted = submitted.map(|reading| reading[at].expect("each cold submission"));
            let [native, control] = [0, 1].map(|side| each(submitted.map(|pair| pair[side])));
            let beside = format!(
                "the submission, which no bar holds, read {native} {unit} against the reference's {control}"
            );
            let wholes = readings.map(|reading| reading[at]);
            let Some([native, control]) = judge::medians(wholes) else {
                return format!("unread on this clock; {beside}");
            };
            let by = if native > control * share {
                "missed"
            } else {
                "met"
            };
            format!(
                "{}, and {by} by the medians: {}, and {native:.5} against {:.5} by the medians; {beside}",
                verdict(missed),
                held(wholes.map(Option::unwrap)),
                control * share
            )
        });
        table += &format!("| {title} | {} |\n", cells.join(" | "));
    }
    table
}

/// The README's "§3 bar" table is what the judge finds in the two records, cell for cell.
#[test]
fn the_bar_table_is_the_judge_s_findings() {
    let table = bar_table([RECORD, PIXEL_5]);
    assert!(
        include_str!("../README.md").contains(&table),
        "the README lacks\n{table}"
    );
}

/// A table of other readings is not the records'. A cold submission moved over the
/// reference's is no finding, since no bar holds it: the judge's reading says it is longer,
/// and the table's cold cell prints it. Its warm launch's bar, half that cold submission,
/// moves with it, and no other row does.
#[test]
fn seeded_changed_cold_submission_is_refused_as_the_bar_table() {
    let changed = RECORD.replacen("\t69.729896\n", "\t70.730062\n", 1);
    assert_eq!(findings(&changed), findings(RECORD));
    assert_eq!(
        judge::vulkan(&changed).readings[1],
        "process 2: cold pipelines (ms) 70.73006 against the reference's 70.73005, longer: a reading, held to no bar"
    );
    let (table, held) = (bar_table([&changed, PIXEL_5]), bar_table([RECORD, PIXEL_5]));
    assert!(!include_str!("../README.md").contains(&table));
    let rows = table.lines().zip(held.lines());
    let differing: Vec<_> = rows.filter(|(row, was)| row != was).collect();
    let [(row, was), (warm, _)] = differing[..] else {
        panic!("{differing:?}")
    };
    assert!(
        warm.starts_with("| Warm launch") && warm.contains(" ms against 42.42440, 35.36503 and ")
    );
    let cell = |second: &str| {
        format!(
            "| unread on this clock; the submission, which no bar holds, read 84.84880, {second} and 65.73969 ms against the reference's 73.17005, "
        )
    };
    assert!(was.contains(&cell("69.72990")), "{was}");
    assert!(row.contains(&cell("70.73006")), "{row}");
}

/// A record with two times more on each launch row, as the reading now prints them: the
/// milliseconds `whole` gives its process and launch from just before the device, of which
/// 100 are the device's creation.
fn widened(record: &str, whole: impl Fn(usize, &str) -> f64) -> String {
    let rows = record.lines().map(|line| {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields[..] {
            ["launch", process, mode, ..] => {
                format!("{line}\t{}\t100\n", whole(process.parse().unwrap(), mode))
            }
            _ => format!("{line}\n"),
        }
    });
    rows.collect()
}

/// Once a record's launch rows hold the whole, its cold cell is the judge's verdict on the
/// whole, with the submission beside it as a reading. The seeds give the A069P's rows wholes
/// they do not hold. A first process whose submission is longer than the reference's and
/// whose whole is not is met. A second process whose submission is no longer and whose whole
/// is longer is missed, there alone; with the third it is missed by the medians too.
#[test]
fn seeded_wholes_are_judged_in_the_bar_table_with_the_submissions_beside_them() {
    let reference = [232., 228., 236.];
    let with = |ours: [f64; 3]| {
        let record = widened(RECORD, |process, mode| match mode {
            "cold" => ours[process - 1],
            "wgpu" => reference[process - 1],
            _ => 120.,
        });
        assert_eq!(held_to_the_cache(&record), Ok(vec![[0, 0]; 3]));
        let table = bar_table([&record, PIXEL_5]);
        let (held, mut differing) = (bar_table([RECORD, PIXEL_5]), vec![]);
        for (row, was) in table.lines().zip(held.lines()) {
            if row != was {
                differing.push(row.to_owned());
            }
        }
        let [cold] = &differing[..] else {
            panic!("{differing:?}")
        };
        (findings(&record), cold.clone())
    };
    let beside = "; the submission, which no bar holds, read 84.84880, 69.72990 and 65.73969 ms against the reference's 73.17005, 70.73005 and 71.67234 | unread on this clock; ";
    let against = " ms against 232.00000, 228.00000 and 236.00000, and ";
    let (found, cold) = with([190., 186., 200.]);
    assert_eq!(found, [""; 0]);
    let met = format!(
        "| met in each process, and met by the medians: 190.00000, 186.00000 and 200.00000{against}190.00000 against 232.00000 by the medians{beside}"
    );
    assert!(cold.contains(&met), "{cold}");

    let (found, cold) = with([190., 228.5, 200.]);
    let miss = |of: &str, ms: &str, limit: &str| {
        format!("{of}: cold launch from before its device (ms) {ms} exceeds {limit}")
    };
    assert_eq!(found, [miss("process 2", "228.50000", "228.00000")]);
    let missed = format!(
        "| met in two processes of three and missed in the second, and met by the medians: 190.00000, 228.50000 and 200.00000{against}200.00000 against 232.00000 by the medians{beside}"
    );
    assert!(cold.contains(&missed), "{cold}");

    let (found, cold) = with([190., 228.5, 237.]);
    let expected = [
        miss("process 2", "228.50000", "228.00000"),
        miss("process 3", "237.00000", "236.00000"),
    ];
    assert_eq!(found, expected);
    let (found, cold_by_medians) = with([190., 233., 237.]);
    assert_eq!(found[2], miss("medians", "233.00000", "232.00000"));
    assert!(cold.contains(" and met in the first, and met by the medians: "));
    let missed = "| missed in two processes of three and met in the first, and missed by the medians: 190.00000, 233.00000 and 237.00000";
    assert!(cold_by_medians.contains(missed), "{cold_by_medians}");
}

/// What `examples/reading` printed on the Linux software driver in the release build, each
/// row a process of its own: the cold and the reference's launch of three fixtures baked
/// afresh, each with its three times; the three warm launches, unread there; and each
/// executor's instance and adapter asked for alone.
const READING: &str = include_str!("../reading-software.txt");

/// The README's table of a launch's two clocks: for this executor's cold launch and the
/// reference's, the ms of each of three processes over the submission, over the whole and
/// until the device was returned, and the ms each takes to its instance and adapter alone.
fn two_clocks(reading: &str) -> String {
    let launches = judge::launches(reading);
    let each = |of: [f64; 3]| format!("{:.3}, {:.3} and {:.3}", of[0], of[1], of[2]);
    let cells = |time: usize| {
        let of = |launch: usize| {
            each(launches.map(|process| {
                let read = process[launch].expect("a cold and a reference launch");
                let [whole, device] = read.whole.expect("each launch's whole");
                [read.submission, whole, device][time]
            }))
        };
        format!("{} | {}", of(0), of(1))
    };
    let alone = |mode: &str| {
        let rows = reading.lines().filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let asked = fields[0] == "# adapter" && fields[2] == mode;
            asked.then(|| fields[5].split(' ').next().unwrap().parse().unwrap())
        });
        each(rows.collect::<Vec<f64>>().try_into().unwrap())
    };
    format!(
        "| On the software driver | This executor, cold | The reference |\n| --- | --- | --- |\n| The submission | {} |\n| The whole, from just before the instance is asked for | {} |\n| Of the whole, until the device is returned | {} |\n| The instance and the adapter, alone in a process and dropped | {} | {} |\n",
        cells(0),
        cells(1),
        cells(2),
        alone("adapter"),
        alone("wgpu-adapter")
    )
}

/// The README's table of a launch's two clocks is what the reading printed on the software
/// driver, and the judge reads those rows as it would a phone's: the cold launch on the
/// whole, which there is longer than the reference's in the second process and no longer by
/// the medians. A table of another whole is not the reading's.
#[test]
fn the_two_clocks_table_is_the_software_drivers_reading() {
    let readme = include_str!("../README.md");
    let table = two_clocks(READING);
    assert!(readme.contains(&table), "the README lacks\n{table}");
    let cold: Vec<_> = findings(READING)
        .into_iter()
        .filter(|found| found.contains("cold launch"))
        .collect();
    let expected = ["process 2: cold launch from before its device (ms) 65.81237 exceeds 64.48500"];
    assert_eq!(cold, expected);
    assert!(readme.contains(&format!("`{}`", cold[0])));
    assert!(judge::launches(READING).iter().all(|of| of[2].is_none()));
    assert_eq!(READING.matches("# warm launch\t").count(), 3);
    let changed = raised(
        READING,
        "launch\t2\tcold\t39.11,47.43,49.64\t39.11,47.43,49.64\t4.539304\t",
    );
    assert!(!readme.contains(&two_clocks(&changed)));
}

/// A warm launch the driver did not report as served from the cache whole in each of its 24
/// pipelines is no reading, nor is one whose `# cache` row the record lacks, nor a launch
/// the driver reported on in part.
#[test]
fn seeded_warm_launches_not_held_to_the_cache_are_refused() {
    let warm = "# cache\t2\twarm\t24 pipelines\t24 reported\t24 from the cache whole\t";
    assert!(RECORD.contains(warm) && PIXEL_5.contains(warm));
    for record in [RECORD, PIXEL_5] {
        let short = record.replacen(warm, &warm.replace("24 from", "23 from"), 1);
        assert_eq!(
            held_to_the_cache(&short).unwrap_err(),
            "process 2: its warm launch is no reading, with 23 of 24 pipelines from the cache whole"
        );
        let silent = record.replacen(warm, &warm.replace("24 reported", "0 reported"), 1);
        assert_eq!(
            held_to_the_cache(&silent).unwrap_err(),
            "process 2: the driver reported on 0 of the 24 pipelines of its warm launch"
        );
        let lacking = record.replacen(warm, "# ", 1);
        assert_eq!(
            held_to_the_cache(&lacking).unwrap_err(),
            "process 2: no cache row for its warm launch"
        );
    }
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

/// The dry walk lists the frame reading's processes after the launches: the 2,000-draw frame
/// in three, then half the draws once. Each runs the one probe test, which is dealt nothing:
/// it is no test of `injected-tests` and no seed, and the script's own list gives it to a
/// phone, where a seed of its module is given to none.
#[cfg(unix)]
#[test]
fn the_frame_reading_s_processes_are_walked_dry_and_run_a_test_that_is_dealt_nothing() {
    let (status, record, walk) = dry(&[]);
    assert_eq!(status, Some(0), "{walk}");
    let test = "corpus::probe::frame::probe_frame_phases";
    let listed_frames: Vec<_> = walk.lines().filter(|l| l.starts_with("frame: ")).collect();
    let asked = ["2000,0", "2000,1", "2000,2", "1000,0"].map(|asked| {
        format!("frame: EXACT_VULKAN_FRAME={asked} ./exact_gpu_vulkan --nocapture --exact {test}")
    });
    assert_eq!(listed_frames, asked, "{walk}");
    // They follow the last launch, and add no row to the launches' record.
    let lines: Vec<_> = walk.lines().collect();
    let last = lines.iter().rposition(|l| l.contains("' -> ")).unwrap();
    assert!(lines[last + 1..].iter().all(|l| l.starts_with("frame: ")));
    assert_eq!(record.lines().count(), 9, "{record}");
    assert!(
        !include_str!("../injected-tests")
            .lines()
            .any(|name| name == test)
    );
    let seed = "corpus::probe::frame::seeded_uncounted_draws_are_refused_by_the_call_counts";
    let list = format!("{seed}: test\n{test}: test\n");
    assert_eq!(listed(&list, Some("probe::frame")), [test]);
}

/// A launch discarded after its pipelines compiled (status 79) voids its variant: the rows
/// the variant had given never reach the record, and the fresh variant's are its only rows.
/// Each row walked holds the launch's three times, as the reading prints them, so the walk's
/// record is read on the whole and meets where its launches are equal.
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
    for launch in judge::launches(&record).as_flattened() {
        let read = launch.expect("each launch of each process");
        assert_eq!((read.submission, read.whole), (1., Some([3., 2.])));
    }
    assert_eq!(
        judge::vulkan_readings(&record).0.map(|r| r[3]),
        [Some([3.; 2]); 3]
    );
    let cold = findings(&record).into_iter().filter(|f| f.contains("cold"));
    assert_eq!(cold.collect::<Vec<_>>(), [""; 0]);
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

/// What `android-reading launch` printed on each phone at its fifth sitting, whole: the
/// executor as it ships, which keeps and warms its compile threads, in the mode's 24
/// processes, every one with its `whole` row.
const AS_SHIPPED: [(&str, &str); 2] = [
    ("Adreno 722", include_str!("../launch-adreno-722-5.txt")),
    ("Pixel 5", include_str!("../launch-pixel-5-5.txt")),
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
    /// A thread's warming call, which is none of the frame's.
    warm: bool,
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
                warm: fields[5] == "warm",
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

/// A subject's median under a setting: of the submission, of the same frame from just
/// before its device was created, and of the device's creation.
fn span(all: &[Process<'_>], subject: &str, setting: &str) -> [String; 3] {
    let of = under(all, subject, setting);
    [0, 1, 2].map(|which| {
        let read = of.iter().map(|p| {
            let (whole, device) = p.whole.unwrap();
            micros([p.elapsed, whole, device][which])
        });
        median(read.collect())
    })
}

/// The README's tables of both spans on each phone are what the phone's fifth sitting
/// gives, cell for cell, and each number stated of the executor as it ships and of the
/// reference is the rows' own.
fn the_spans_are_the_phones_rows(readme: &str) {
    let [adreno, pixel] = AS_SHIPPED.map(|(phone, rows)| {
        let all = processes(rows);
        // Three rounds of one pipeline under three settings, and three fixtures under five.
        assert_eq!(all.len(), 24, "{phone}");
        assert!(all.iter().all(|p| p.whole.is_some()), "{phone}");
        // A warming call is a row of its own: one for each of the eight threads of a launch
        // as shipped, nine under `8,kept,warm`, and one on the asking thread otherwise.
        assert_eq!(all.iter().map(|p| p.calls.len()).sum::<usize>(), 351);
        for table in [spans(&all, "launch"), spans(&all, "p0")] {
            assert_eq!(
                table.lines().count(),
                if table.contains("`launch`") { 7 } else { 5 }
            );
            assert!(
                readme.contains(&table),
                "{phone}: the README lacks\n{table}"
            );
        }
        all
    });
    let stated = [
        (
            span(&adreno, "launch", "shipped"),
            ["76.390", "190.263", "114.883"],
        ),
        (
            span(&adreno, "launch", "reference"),
            ["70.310", "231.970", "160.209"],
        ),
        (
            span(&adreno, "launch", "made"),
            ["121.028", "205.104", "87.640"],
        ),
        (
            span(&adreno, "p0", "shipped"),
            ["9.272", "84.698", "75.179"],
        ),
        (
            span(&adreno, "p0", "reference"),
            ["5.184", "147.716", "142.547"],
        ),
        (
            span(&pixel, "launch", "shipped"),
            ["77.184", "148.216", "68.877"],
        ),
        (
            span(&pixel, "launch", "reference"),
            ["87.880", "181.793", "93.911"],
        ),
        (
            span(&pixel, "launch", "made"),
            ["82.646", "140.270", "59.919"],
        ),
        (span(&pixel, "p0", "shipped"), ["5.547", "72.700", "65.519"]),
        (
            span(&pixel, "p0", "reference"),
            ["4.757", "90.713", "85.938"],
        ),
    ];
    for (read, said) in stated {
        assert_eq!(read, said);
        for said in said {
            assert!(readme.contains(said), "the README states no {said}");
        }
    }
    // What moved on the Adreno 722 between `made` and the executor as it ships, by the
    // medians: the submission less, the device's creation more, and the whole less.
    let [made, shipped] =
        ["made", "shipped"].map(|s| span(&adreno, "launch", s).map(|t| micros(&t)));
    let moved = [
        made[0] - shipped[0],
        shipped[2] - made[2],
        made[1] - shipped[1],
    ];
    assert_eq!(moved.map(ms), ["44.638", "27.243", "14.841"]);
    // The device creation's own time there, least and most, on the reference and as shipped.
    let created = |setting: &str| {
        let of = under(&adreno, "launch", setting);
        let times = of.iter().map(|p| micros(p.whole.unwrap().1));
        [times.clone().min(), times.max()].map(|t| ms(t.unwrap()))
    };
    assert_eq!(created("reference"), ["158.182", "167.713"]);
    assert_eq!(created("shipped"), ["107.443", "115.100"]);
    let said = [
        "44.638 ms less",
        "27.243 ms more",
        "14.841 ms less",
        "158.182 to 167.713 ms",
        "107.443 to 115.100 ms",
    ];
    for said in said {
        assert!(readme.contains(said), "the README states no {said}");
    }
    // The launch as shipped beside the reference's, over each span.
    let beside = |phone: &str, all: &[Process<'_>]| {
        let [shipped, reference] = ["shipped", "reference"].map(|s| span(all, "launch", s));
        let cells: Vec<_> = shipped.iter().zip(&reference).collect();
        let cells = cells
            .iter()
            .map(|(shipped, reference)| format!("{shipped} | {reference}"));
        format!("| {phone} | {} |\n", cells.collect::<Vec<_>>().join(" | "))
    };
    let rows = beside("A069P, Adreno 722", &adreno) + &beside("Pixel 5, Adreno 620", &pixel);
    assert!(readme.contains(&rows), "the README lacks\n{rows}");
    // A kept thread's warming call in the launches as shipped: the least and the most.
    let warming = |all: &[Process<'_>]| {
        let launches = under(all, "launch", "shipped");
        let calls = launches.iter().flat_map(|p| &p.calls);
        let kept = calls.filter(|c| c.warm && !c.caller).map(|c| c.micros);
        let kept: Vec<u64> = kept.collect();
        assert_eq!(kept.len(), 21);
        [kept.iter().min(), kept.iter().max()].map(|of| ms(*of.unwrap()))
    };
    for (read, said) in [
        (warming(&adreno), ["14.363", "39.827"]),
        (warming(&pixel), ["7.517", "19.757"]),
    ] {
        assert_eq!(read, said);
        assert!(readme.contains(&said.join(" to ")), "{said:?}");
    }
}

/// The README's three tables for each phone are what the phone's rows give, cell for cell,
/// and each number its three statements rest on is the rows' own. So are its tables over
/// the four sittings of each phone, its tables of both spans on each phone as the executor
/// ships, and its table of both spans on the software driver.
#[test]
fn the_launch_tables_are_the_phones_rows() {
    let readme = include_str!("../README.md");
    the_sittings_are_the_phones_rows(readme);
    the_spans_are_the_phones_rows(readme);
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

/// Nor is a table that misstates one span of one launch on a phone: the submission as the
/// executor ships, or the reference's frame read from its device's creation.
#[test]
fn seeded_changed_spans_of_a_phone_are_refused_as_its_spans_table() {
    let readme = include_str!("../README.md");
    for (phone, rows) in AS_SHIPPED {
        assert!(
            readme.contains(&spans(&processes(rows), "launch")),
            "{phone}"
        );
        for key in ["submit\tlaunch shipped\t", "whole\tlaunch reference\t"] {
            let table = spans(&processes(&raised(rows, key)), "launch");
            assert!(!readme.contains(&table), "{phone}: {key}");
        }
    }
}
