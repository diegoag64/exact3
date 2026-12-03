//! LLP 1187 §3 and §9. The phones' records, read by the judge of the Metal record under the
//! Vulkan executor's bars: each frame is held by the cycles its thread was counted for, both
//! executors held to the most capable core, and its cold launch may take as long as the
//! reference's, each read from just before the executor is asked for its device. Each test
//! states its record's findings whole: each phone's record meets every bar and is held to no
//! findings at all.
#[path = "support/frame_bar_tests.rs"]
mod frame_bar_tests;
#[path = "../../measurements/admission.rs"]
mod judge;
#[path = "support/launch_table_tests.rs"]
mod launch_table_tests;
#[allow(dead_code)]
#[path = "support/processor.rs"]
mod processor;
#[path = "support/processor_tests.rs"]
mod processor_tests;

/// The Adreno 722 phone's fourth reading (Vulkan 1.3, the core profile): the rows of one
/// sitting's output, whole.
const RECORD: &str = include_str!("../admission.tsv");
/// The Pixel 5's third reading (Adreno 620, Vulkan 1.1, the legacy profile): the rows of one
/// sitting's output, whole.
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
/// median and the largest. They are readings of processor time, which the judge holds to no
/// bar.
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

/// Every bar is met in every process, and the cold launch by the medians too, so the record
/// is held to no findings. Each frame is met by its thread's counted cycles with both
/// executors held to core 7, the most capable of three clusters: the 2,000-draw frame at
/// 0.662 to 0.671 of the reference's and the steady frame at 0.448 to 0.508. The free set's
/// processor time on the 2,000-draw frame, a reading, is under the reference's by the median
/// of each process's paired ratios, 0.755 to 0.803, and over it in the largest pair of the
/// first and the third process. The cold launch is met on the whole in each process; its
/// submission, a reading, is no longer than the reference's in the first process and longer
/// in the others and by the medians. Every warm launch is held to the cache: the driver
/// reported all 24 of its pipelines as served from the cache whole, and none as served in
/// every stage. The rows of what the processor was doing agree with each other and with the
/// frame rows, in each of the 24 sets of 24 blocks. Every profile the sitting printed has
/// both robustness2 and maintenance5.
#[test]
fn the_adreno_722_record_meets_every_bar_in_every_process() {
    let judged = judge::vulkan(RECORD);
    assert_eq!(judged.findings, [""; 0]);
    let expected = [
        "process 1: 2,000-draw frame met: 0.67111 of the reference's cycles, 93214761.5 against 138897021.5 a block of 100 frames, held to core 7",
        "process 1: steady frame met: 0.50816 of the reference's cycles, 16064602 against 31612999 a block of 100 frames, held to core 7",
        "process 2: 2,000-draw frame met: 0.66197 of the reference's cycles, 93416828 against 141118838.5 a block of 100 frames, held to core 7",
        "process 2: steady frame met: 0.46032 of the reference's cycles, 16395070 against 35616718 a block of 100 frames, held to core 7",
        "process 3: 2,000-draw frame met: 0.66279 of the reference's cycles, 91371235.5 against 137858144.5 a block of 100 frames, held to core 7",
        "process 3: steady frame met: 0.44817 of the reference's cycles, 14127731.5 against 31523404 a block of 100 frames, held to core 7",
    ];
    assert_eq!(judged.frames, expected);
    let read = judged.readings;
    let expected = [
        "process 1: cold pipelines (ms) 58.89161 against the reference's 77.17245, no longer: a reading, held to no bar",
        "process 2: cold pipelines (ms) 101.46109 against the reference's 98.72630, longer: a reading, held to no bar",
        "process 3: cold pipelines (ms) 121.35891 against the reference's 86.87719, longer: a reading, held to no bar",
        "medians: cold pipelines (ms) 101.46109 against the reference's 86.87719, longer: a reading, held to no bar",
    ];
    assert_eq!(read, expected);
    // Its submission held to half the reference's, as every other executor's is, misses in
    // each process, and its 2,000-draw frame's processor time held to 85 % of the reference's
    // in none: that judge is not this record's.
    let halved = judge::findings(RECORD);
    let expected = [
        "process 1: cold pipelines (ms) 58.89161 exceeds 38.58622",
        "process 2: cold pipelines (ms) 101.46109 exceeds 49.36315",
        "process 3: cold pipelines (ms) 121.35891 exceeds 43.43859",
    ];
    assert_eq!(halved, expected);
    assert_eq!(
        paired(RECORD),
        [[0.80298, 1.73329], [0.75464, 0.83316], [0.77952, 1.08107]]
    );
    assert_eq!(held_to_the_cache(RECORD), Ok(vec![[0, 0]; 3]));
    let sets = processor::checked(RECORD, 100).unwrap();
    assert_eq!(sets.len(), 24);
    assert!(sets.iter().all(|set| set.blocks.len() == 24));
    let readme = include_str!("../README.md");
    assert!(readme.contains(&format!("`{}`", judged.frames[0])));
    assert!(readme.contains(&format!("`{}`", read[1])));
    assert!(
        readme.contains("0.80298, 0.75464 and 0.77952")
            && readme.contains("1.73329, 0.83316 and 1.08107")
    );
    let profiles = RECORD.lines().filter(|row| row.contains(" Profile { "));
    let granted = profiles
        .filter(|row| row.contains("maintenance5: true, robustness2: true"))
        .count();
    assert_eq!(granted, RECORD.matches(" Profile { ").count());
    assert_eq!(granted, 12);
    eprintln!("{}\n{}", judged.frames.join("\n"), read.join("\n"));
}

/// The record as the sitting printed it meets every bar; a part of it does not. Without the
/// third process's completion row both of that process's frames are unread, and the record
/// is not met by its other two. With the whole taken from the reference's first launch the
/// cold launch is unread there and by the medians.
#[test]
fn seeded_parts_of_the_adreno_722_record_are_unread_and_not_met() {
    let stopped = RECORD.replacen("# complete\t3\n", "", 1);
    assert_ne!(stopped, RECORD);
    let why = "unread: its process printed no completion row, which ends the rows of a process that finished";
    let expected =
        ["2,000-draw frame", "steady frame"].map(|frame| format!("process 3: {frame} {why}"));
    assert_eq!(findings(&stopped), expected);
    let whole = "\t77.172448\t252.560365\t175.386302\n";
    let narrow = RECORD.replacen(whole, "\t77.172448\n", 1);
    assert_ne!(narrow, RECORD);
    assert_eq!(findings(&narrow), [unread("process 1"), unread("medians")]);
}

/// Every bar is met in every process, and the cold launch by the medians too, so the record
/// is held to no findings. Each frame is met by its thread's counted cycles with both
/// executors held to core 7, the most capable: the 2,000-draw frame at 0.581 to 0.591 of the
/// reference's and the steady frame at 0.293 to 0.321. The free set's processor time on the
/// 2,000-draw frame, a reading, is over the reference's by the median of each process's paired
/// ratios, 1.048 to 1.187: time read the scheduler there, and the count did not. The cold
/// launch is met on the whole in each process; its submission, a reading, is longer than the
/// reference's in the first process and no longer in the others and by the medians. Every
/// warm launch is held to the cache: the driver reported all 24 of its pipelines as served
/// from the cache whole, and all 24 in every stage. The rows of what the processor was doing
/// agree with each other and with the frame rows, in each of the 24 sets of 24 blocks. Every
/// profile the sitting printed has neither robustness2 nor maintenance5, so the indirect
/// fixture cannot run on this phone.
#[test]
fn the_adreno_620_record_meets_every_bar_in_every_process() {
    let judged = judge::vulkan(PIXEL_5);
    assert_eq!(judged.findings, [""; 0]);
    let expected = [
        "process 1: 2,000-draw frame met: 0.58314 of the reference's cycles, 97311731.5 against 166875142 a block of 100 frames, held to core 7",
        "process 1: steady frame met: 0.32099 of the reference's cycles, 11656473.5 against 36314183 a block of 100 frames, held to core 7",
        "process 2: 2,000-draw frame met: 0.59102 of the reference's cycles, 98783681 against 167140148 a block of 100 frames, held to core 7",
        "process 2: steady frame met: 0.29301 of the reference's cycles, 11317410.5 against 38624438 a block of 100 frames, held to core 7",
        "process 3: 2,000-draw frame met: 0.58076 of the reference's cycles, 98179631.5 against 169053853 a block of 100 frames, held to core 7",
        "process 3: steady frame met: 0.31561 of the reference's cycles, 11424899 against 36199339 a block of 100 frames, held to core 7",
    ];
    assert_eq!(judged.frames, expected);
    let read = judged.readings;
    let expected = [
        "process 1: cold pipelines (ms) 85.19798 against the reference's 80.02662, longer: a reading, held to no bar",
        "process 2: cold pipelines (ms) 78.50313 against the reference's 83.86074, no longer: a reading, held to no bar",
        "process 3: cold pipelines (ms) 74.99173 against the reference's 85.78157, no longer: a reading, held to no bar",
        "medians: cold pipelines (ms) 78.50313 against the reference's 83.86074, no longer: a reading, held to no bar",
    ];
    assert_eq!(read, expected);
    // Its submission held to half the reference's, as every other executor's is, misses in
    // each process. So does its 2,000-draw frame's processor time held to 85 % of the
    // reference's, as every other executor's is: that judge is not this record's.
    let halved = judge::findings(PIXEL_5);
    let expected = [
        "process 1: 2,000-draw CPU (us) 1202.23744 exceeds 844.04379",
        "process 1: cold pipelines (ms) 85.19798 exceeds 40.01331",
        "process 2: 2,000-draw CPU (us) 1103.54302 exceeds 834.00388",
        "process 2: cold pipelines (ms) 78.50313 exceeds 41.93037",
        "process 3: 2,000-draw CPU (us) 1053.50607 exceeds 830.18236",
        "process 3: cold pipelines (ms) 74.99173 exceeds 42.89079",
    ];
    assert_eq!(halved, expected);
    assert_eq!(
        paired(PIXEL_5),
        [[1.18730, 1.60370], [1.13403, 1.61563], [1.04806, 1.62050]]
    );
    assert_eq!(held_to_the_cache(PIXEL_5), Ok(vec![[0, 24]; 3]));
    let sets = processor::checked(PIXEL_5, 100).unwrap();
    assert_eq!(sets.len(), 24);
    assert!(sets.iter().all(|set| set.blocks.len() == 24));
    let readme = include_str!("../README.md");
    assert!(readme.contains(&format!("`{}`", judged.frames[0])));
    assert!(readme.contains(&format!("`{}`", read[0])));
    assert!(
        readme.contains("1.18730, 1.13403 and 1.04806")
            && readme.contains("1.60370, 1.61563 and 1.62050")
    );
    let profiles = PIXEL_5.lines().filter(|row| row.contains(" Profile { "));
    let lacking = profiles
        .filter(|row| row.contains("maintenance5: false, robustness2: false"))
        .count();
    assert_eq!(lacking, PIXEL_5.matches(" Profile { ").count());
    assert_eq!(lacking, 12);
    eprintln!("{}\n{}", judged.frames.join("\n"), read.join("\n"));
}

/// The record as the sitting printed it meets every bar; a part of it does not. Without the
/// second process's completion row both of that process's frames are unread, and the record
/// is not met by its other two. With the whole taken from the reference's third launch the
/// cold launch is unread there and by the medians.
#[test]
fn seeded_parts_of_the_adreno_620_record_are_unread_and_not_met() {
    let stopped = PIXEL_5.replacen("# complete\t2\n", "", 1);
    assert_ne!(stopped, PIXEL_5);
    let why = "unread: its process printed no completion row, which ends the rows of a process that finished";
    let expected =
        ["2,000-draw frame", "steady frame"].map(|frame| format!("process 2: {frame} {why}"));
    assert_eq!(findings(&stopped), expected);
    let whole = "\t85.781571\t173.279392\t87.495790\n";
    let narrow = PIXEL_5.replacen(whole, "\t85.781571\n", 1);
    assert_ne!(narrow, PIXEL_5);
    assert_eq!(findings(&narrow), [unread("process 3"), unread("medians")]);
}

/// Three processes' readings as a cell states them, or the one where the three are equal.
fn each(of: [String; 3]) -> String {
    match &of {
        [first, second, third] if first == second && second == third => first.clone(),
        [first, second, third] => format!("{first}, {second} and {third}"),
    }
}

/// A frame bar's cell for one record (`at` is 0 for the 2,000-draw frame and 1 for the
/// steady one): the judge's verdict over the three processes; then each process's cycles
/// over the reference's, with the two medians they are of, or why it is unread; then the
/// free set's processor time beside the reference's, a reading no bar holds.
pub fn frame_cell(record: &str, at: usize) -> String {
    let work = judge::work(record).map(|of| of[at].clone());
    let verdict = judge::frame_bar::verdict(work.each_ref().map(judge::Work::met));
    let said = |work: &judge::Work| match work {
        judge::Work::Unread(why) => why.clone(),
        counted => format!(
            "{:.5} of the reference's cycles",
            counted.ratio().expect("a count")
        ),
    };
    let found = match work.each_ref().map(judge::Work::medians) {
        [Some(first), Some(second), Some(third)] => {
            let side = |side: usize| each([&first, &second, &third].map(|of| of[side].clone()));
            let ratios = work
                .each_ref()
                .map(|of| format!("{:.5}", of.ratio().unwrap()));
            format!(
                "{} of the reference's cycles ({} a block of 100 frames against {})",
                each(ratios),
                side(0),
                side(1)
            )
        }
        _ => each(work.each_ref().map(said)),
    };
    let time = judge::readings(record).0;
    let time = time.map(|reading| reading[at].expect("each frame row"));
    let side = |side: usize| each(time.map(|pair| format!("{:.5}", pair[side])));
    format!(
        "{verdict}: {found}; processor time, which no bar holds, read {} µs against the reference's {}",
        side(0),
        side(1)
    )
}

/// The README's "§3 bar" table: a row for each bar the judge holds and a cell for each
/// phone's record. A cell is the judge's verdict over the record's three processes, then
/// each process's reading and the most its bar allows that process, as the judge prints
/// them. A frame's cell is `frame_cell`. The cold launch's cell is its verdict on the
/// whole, from just before the device, in each process and by the medians, or that the
/// record is unread on that clock; either way the submissions follow as readings, which no
/// bar holds.
fn bar_table(records: [&str; 2]) -> String {
    let counted = "its thread's counted cycles, held to the most capable core: at most 85 % of the reference's";
    let rows = [
        (1, format!("Steady frame, {counted}"), "µs"),
        (
            2,
            "Steady frame, elapsed time: no greater than the reference's".to_owned(),
            "µs",
        ),
        (0, format!("2,000-draw frame, {counted}"), "µs"),
        (
            3,
            "Cold launch of 24 pipelines, from just before the device's creation: no longer than the reference's".to_owned(),
            "ms",
        ),
        (
            4,
            "Warm launch, by its submission: at most half its cold launch's".to_owned(),
            "ms",
        ),
    ];
    let mut table = "| §3 bar | A069P, Adreno 722 | Pixel 5, Adreno 620 |\n".to_owned();
    table += "| --- | --- | --- |\n";
    let each = |of: [f64; 3]| format!("{:.5}, {:.5} and {:.5}", of[0], of[1], of[2]);
    for (at, title, unit) in rows {
        let at: usize = at;
        let cells = records.map(|record| {
            let (readings, unread) = judge::vulkan_readings(record);
            assert!(unread.is_empty(), "{unread:?}");
            // The two frames are the frame bar's; the bars of time follow them.
            let Some(at) = at.checked_sub(2) else {
                return frame_cell(record, at);
            };
            let (bar, share) = judge::VULKAN_BARS[at];
            let met = readings.map(|reading| {
                let found = judge::judge_by(judge::VULKAN_BARS, reading);
                let over = |finding: &judge::Finding| matches!(finding, judge::Finding::Miss(of, ..) if *of == bar);
                Some(!found.iter().any(over))
            });
            let verdict = judge::frame_bar::verdict(met);
            let held = |pairs: [[f64; 2]; 3]| {
                format!(
                    "{} {unit} against {}",
                    each(pairs.map(|[native, _]| native)),
                    each(pairs.map(|[_, control]| control * share))
                )
            };
            if at != 1 {
                let pairs = readings.map(|reading| reading[at].expect("a reading of each bar"));
                return format!("{verdict}: {}", held(pairs));
            }
            let submitted = judge::readings(record).0;
            let submitted = submitted.map(|reading| reading[3].expect("each cold submission"));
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
                "{verdict}, and {by} by the medians: {}, and {native:.5} against {:.5} by the medians; {beside}",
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

/// A table of other readings is not the records'. A cold submission moved under the
/// reference's is no finding, since no bar holds it: the judge's reading says it is no
/// longer, and the table's cold cell prints it. Its warm launch's bar, half that cold
/// submission, moves with it, and no other row does.
#[test]
fn seeded_changed_cold_submission_is_refused_as_the_bar_table() {
    let changed = RECORD.replacen("\t101.461094\t", "\t98.726292\t", 1);
    assert_ne!(changed, RECORD);
    assert_eq!(findings(&changed), findings(RECORD));
    assert_eq!(
        judge::vulkan(&changed).readings[1],
        "process 2: cold pipelines (ms) 98.72629 against the reference's 98.72630, no longer: a reading, held to no bar"
    );
    let (table, held) = (bar_table([&changed, PIXEL_5]), bar_table([RECORD, PIXEL_5]));
    assert!(!include_str!("../README.md").contains(&table));
    let rows = table.lines().zip(held.lines());
    let differing: Vec<_> = rows.filter(|(row, was)| row != was).collect();
    let [(row, was), (warm, _)] = differing[..] else {
        panic!("{differing:?}")
    };
    assert!(
        warm.starts_with("| Warm launch") && warm.contains(" ms against 29.44581, 49.36315 and ")
    );
    let cell = |second: &str| {
        format!(
            " by the medians; the submission, which no bar holds, read 58.89161, {second} and 121.35891 ms against the reference's 77.17245, "
        )
    };
    assert!(was.contains(&cell("101.46109")), "{was}");
    assert!(row.contains(&cell("98.72629")), "{row}");
}

/// The record with other times on each launch row: the milliseconds `whole` gives its
/// process and launch from just before the device, of which 50 are the device's creation.
fn widened(record: &str, whole: impl Fn(usize, &str) -> f64) -> String {
    let rows = record.lines().map(|line| {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields[..] {
            ["launch", process, mode, before, after, submission, _, _] => {
                let whole = whole(process.parse().unwrap(), mode);
                format!("launch\t{process}\t{mode}\t{before}\t{after}\t{submission}\t{whole}\t50\n")
            }
            _ => format!("{line}\n"),
        }
    });
    rows.collect()
}

/// A record's cold cell is the judge's verdict on the whole, with the submission beside it
/// as a reading. The seeds give the A069P's rows other wholes than they hold. A second and
/// a third process whose submissions are longer than the reference's and whose wholes are
/// not are met. A first process whose submission is no longer and whose whole is longer is
/// missed, there alone. The second and the third missed leave the medians met, and with the
/// second's whole over the reference's median the cold launch is missed by the medians too.
#[test]
fn seeded_wholes_are_judged_in_the_bar_table_with_the_submissions_beside_them() {
    let reference = [232., 228., 236.];
    let with = |ours: [f64; 3]| {
        let record = widened(RECORD, |process, mode| match mode {
            "cold" => ours[process - 1],
            "wgpu" => reference[process - 1],
            _ => 120.,
        });
        assert_ne!(record, RECORD);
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
    let beside = "; the submission, which no bar holds, read 58.89161, 101.46109 and 121.35891 ms against the reference's 77.17245, 98.72630 and 86.87719 | met in each process, and met by the medians: ";
    let against = " ms against 232.00000, 228.00000 and 236.00000, and ";
    let (found, cold) = with([190., 186., 200.]);
    assert_eq!(found, [""; 0]);
    let met = format!(
        "| met in each process, and met by the medians: 190.00000, 186.00000 and 200.00000{against}190.00000 against 232.00000 by the medians{beside}"
    );
    assert!(cold.contains(&met), "{cold}");

    let (found, cold) = with([232.5, 186., 200.]);
    let miss = |of: &str, ms: &str, limit: &str| {
        format!("{of}: cold launch from before its device (ms) {ms} exceeds {limit}")
    };
    assert_eq!(found, [miss("process 1", "232.50000", "232.00000")]);
    let missed = format!(
        "| met in two processes of three and missed in the first, and met by the medians: 232.50000, 186.00000 and 200.00000{against}200.00000 against 232.00000 by the medians{beside}"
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
        judge::vulkan_readings(&record).0.map(|r| r[1]),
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

/// Rows with a nine written before the first reading after `key`.
fn raised(rows: &str, key: &str) -> String {
    let at = rows.find(key).expect("a row to change") + key.len();
    format!("{}9{}", &rows[..at], &rows[at..])
}
