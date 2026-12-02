//! The judge of an admission record (LLP 1187 §3): the `frame` and `launch` rows of three
//! processes, read from the record's text. A reading over its bar is a miss, and a reading
//! the record does not hold is unread; neither is a pass. A record is read by its executor's
//! bars.
//!
//! A launch row holds its submission's time, from the first pipeline-creating submit to the
//! commit after all 24 `PipelineReady` replies. A row of the Vulkan record holds two times
//! more: the whole's, from just before the executor was asked for its instance to that same
//! commit, and of the whole the time until the device was returned. Every launch is judged on
//! its submission but the Vulkan executor's cold launch, which is judged on the whole, each
//! process by itself and by the medians of the three (`vulkan`).
//!
//! The Vulkan executor's frame bar counts work and not time (§3): `frame_bar.rs` judges it,
//! from rows of its own, and no bar here reads a Vulkan frame's processor time.
#[path = "frame_bar.rs"]
pub mod frame_bar;
pub use frame_bar::Work;

/// Bars, each with the share of its control the native reading may reach.
pub type Bars<const N: usize = 5> = [(&'static str, f64); N];

/// Every executor's bars but the Vulkan executor's.
pub const BARS: Bars = [
    ("2,000-draw CPU (us)", 0.85),
    ("steady CPU (us)", 1.05),
    ("steady wall (us)", 1.0),
    ("cold pipelines (ms)", 0.5),
    ("warm pipelines (ms)", 0.5),
];

/// The Vulkan executor's two frames, which its frame bar holds by their thread's counted
/// cycles (`frame_bar.rs`): no share of a time stands for either.
pub const VULKAN_FRAMES: [&str; 2] = ["2,000-draw frame", "steady frame"];

/// The Vulkan executor's other bars (§3): the steady frame's elapsed time, which is the
/// free set's; its cold launch, which may take as long as the reference's, each read from
/// just before the executor is asked for its device; and its warm launch.
pub const VULKAN_BARS: Bars<3> = [
    BARS[2],
    ("cold launch from before its device (ms)", 1.0),
    BARS[4],
];

/// One process's native reading and its control for each bar, in the order of the bars:
/// under `BARS`, wgpu for the first four and the same process's cold launch for the warm
/// one. `None` is a reading the record does not hold.
pub type Reading<const N: usize = 5> = [Option<[f64; 2]>; N];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Finding {
    Miss(&'static str, f64, f64),
    Unread(&'static str),
}

/// One launch row: its submission's milliseconds and, where the row holds them, the whole's
/// from just before its device and, of those, the device creation's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Launch {
    pub submission: f64,
    pub whole: Option<[f64; 2]>,
}

/// A record's rows by process: the two executors' medians of each frame workload's CPU and
/// elapsed time; the cold, the reference's and the warm launch; the launch rows whose
/// loads were not read (`-`); and the frame bar's rows.
struct Rows {
    frames: [[[Option<[f64; 2]>; 2]; 2]; 3],
    launches: [[Option<Launch>; 3]; 3],
    unread: Vec<String>,
    work: frame_bar::Evidence,
}

impl Rows {
    /// Each process's readings, its cold launch beside the reference's by the time `cold`
    /// takes of each.
    fn readings(&self, cold: impl Fn(Launch) -> Option<f64>) -> [Reading; 3] {
        let pair = |native: Option<f64>, control: Option<f64>| {
            native
                .zip(control)
                .map(|(native, control)| [native, control])
        };
        std::array::from_fn(|i| {
            let [native, wgpu, warm] = self.launches[i];
            let submission = |launch: Option<Launch>| launch.map(|l| l.submission);
            [
                self.frames[i][0][0],
                self.frames[i][1][0],
                self.frames[i][1][1],
                pair(native.and_then(&cold), wgpu.and_then(&cold)),
                pair(submission(warm), submission(native)),
            ]
        })
    }
}

impl Rows {
    /// Each process's readings of the Vulkan executor's other bars: the steady frame's
    /// elapsed time and the warm launch as every executor's are read, and the cold launch
    /// on the whole.
    fn vulkan(&self) -> [Reading<3>; 3] {
        self.readings(whole)
            .map(|[_, _, wall, cold, warm]| [wall, cold, warm])
    }
}

/// The record's three processes, each launch by its submission, and the launch rows whose
/// loads were not read (`-`).
pub fn readings(record: &str) -> ([Reading; 3], Vec<String>) {
    let rows = rows(record);
    (rows.readings(|launch| Some(launch.submission)), rows.unread)
}

/// A Vulkan record's three processes by its bars but the frame bar, the cold launch of each
/// read on the whole beside the reference's, and the launch rows whose loads were not read.
pub fn vulkan_readings(record: &str) -> ([Reading<3>; 3], Vec<String>) {
    let rows = rows(record);
    (rows.vulkan(), rows.unread)
}

/// What the frame bar finds in a Vulkan record: for each process, its 2,000-draw frame and
/// then its steady frame.
pub fn work(record: &str) -> [[Work; 2]; 3] {
    let rows = rows(record);
    std::array::from_fn(|process| std::array::from_fn(|workload| rows.work.work(process, workload)))
}

/// The milliseconds from just before a launch's device to its commit, where its row holds
/// them.
fn whole(launch: Launch) -> Option<f64> {
    launch.whole.map(|[whole, _]| whole)
}

/// The record's launches by process: the cold one, the reference's and the warm one.
pub fn launches(record: &str) -> [[Option<Launch>; 3]; 3] {
    rows(record).launches
}

/// A frame workload's place among the bars: the 2,000-draw frame's, then the steady one's.
fn workload(named: &str) -> usize {
    match named {
        "heavy" => 0,
        "steady" => 1,
        _ => panic!("unknown frame workload {named}"),
    }
}

fn rows(record: &str) -> Rows {
    let mut rows = Rows {
        frames: [[[None; 2]; 2]; 3],
        launches: [[None; 3]; 3],
        unread: Vec::new(),
        work: Default::default(),
    };
    for line in record.lines() {
        if rows.work.row(line) || line.starts_with('#') || line.is_empty() {
            continue;
        }
        let fields = line.split_whitespace().collect::<Vec<_>>();
        let process = fields[1].parse::<usize>().unwrap() - 1;
        for load in &fields[3..5] {
            if fields[0] == "launch" && *load == "-" {
                continue;
            }
            let load = triple(load);
            assert!(
                load[0] <= 40.,
                "unqualified load in process {}",
                process + 1
            );
        }
        match fields.as_slice() {
            [
                "frame",
                _,
                workload,
                _,
                _,
                ratio,
                native_cpu,
                native_wall,
                native_off,
                wgpu_cpu,
                wgpu_wall,
                wgpu_off,
            ] => {
                for spread in [
                    ratio,
                    native_cpu,
                    native_wall,
                    native_off,
                    wgpu_cpu,
                    wgpu_wall,
                    wgpu_off,
                ] {
                    let [median, min, max] = triple(spread);
                    assert!(min <= median && median <= max, "{spread}");
                }
                let slot = self::workload(workload);
                let [cpu, wall] = [[native_cpu, wgpu_cpu], [native_wall, wgpu_wall]]
                    .map(|pair| pair.map(|s| triple(s)[0]));
                assert!(
                    rows.frames[process][slot][0].replace(cpu).is_none(),
                    "{line}"
                );
                assert!(
                    rows.frames[process][slot][1].replace(wall).is_none(),
                    "{line}"
                );
            }
            ["launch", _, mode, before, after, time, spans @ ..] => {
                let slot = match *mode {
                    "cold" => 0,
                    "wgpu" => 1,
                    "warm" => 2,
                    _ => panic!("unknown launch mode {mode}"),
                };
                let submission = number(time);
                let whole = match spans {
                    [] => None,
                    [whole, device] => {
                        let [whole, device] = [whole, device].map(|ms| number(ms));
                        // The device is made, and then the frame submitted, inside the whole.
                        // Each time is a whole number of nanoseconds, so parts that pass
                        // their whole pass it by one at least: half of one is the sum's
                        // rounding and nothing a clock read.
                        assert!(submission + device <= whole + 5e-7, "{line}");
                        Some([whole, device])
                    }
                    _ => panic!("malformed admission record: {line}"),
                };
                let launch = Launch { submission, whole };
                assert!(
                    rows.launches[process][slot].replace(launch).is_none(),
                    "{line}"
                );
                if [before, after].contains(&&"-") {
                    rows.unread.push(format!(
                        "process {}: {mode} launch load unread",
                        process + 1
                    ));
                }
            }
            _ => panic!("malformed admission record: {line}"),
        }
    }
    rows
}

fn number(text: &str) -> f64 {
    let value = text.parse::<f64>().unwrap();
    assert!(value.is_finite() && value >= 0.0, "{text}");
    value
}

fn triple(text: &str) -> [f64; 3] {
    text.split(',')
        .map(number)
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

pub fn judge(reading: Reading) -> Vec<Finding> {
    judge_by(BARS, reading)
}

/// One process's findings under bars of time.
pub fn judge_by<const N: usize>(bars: Bars<N>, reading: Reading<N>) -> Vec<Finding> {
    let found = bars.into_iter().zip(reading);
    found.filter_map(|(bar, pair)| held(bar, pair)).collect()
}

/// What one bar finds in a native reading beside its control.
fn held((bar, share): (&'static str, f64), pair: Option<[f64; 2]>) -> Option<Finding> {
    let Some([native, control]) = pair else {
        return Some(Finding::Unread(bar));
    };
    assert!(
        native.is_finite() && native > 0.0 && control.is_finite() && control > 0.0,
        "invalid {bar} reading"
    );
    let limit = control * share;
    (native > limit).then_some(Finding::Miss(bar, native, limit))
}

/// A finding as a record's line, by the process it is of.
fn said(of: &str, finding: Finding) -> String {
    match finding {
        Finding::Miss(bar, actual, limit) => {
            format!("{of}: {bar} {actual:.5} exceeds {limit:.5}")
        }
        Finding::Unread(bar) => format!("{of}: {bar} unread"),
    }
}

/// Every miss and every unread reading of the record, by process, under every executor's
/// bars but the Vulkan executor's: bars of time, which are none of a Vulkan record's
/// frames (`vulkan`).
pub fn findings(record: &str) -> Vec<String> {
    let (readings, unread_loads) = readings(record);
    let mut out = Vec::new();
    for (i, reading) in readings.into_iter().enumerate() {
        let found = judge(reading).into_iter();
        out.extend(found.map(|finding| said(&format!("process {}", i + 1), finding)));
    }
    out.extend(unread_loads);
    out
}

/// What the judge says of a Vulkan record.
pub struct Judged {
    /// Every miss and every unread reading by process, each frame by its counted cycles and
    /// the cold launch read on the whole; then that launch's finding by the medians of the
    /// three processes; then the launch rows whose loads were not read.
    pub findings: Vec<String>,
    /// The frame bar, whatever it finds: each process's 2,000-draw frame and then its steady
    /// frame, met or missed with this executor's cycles over the reference's, or unread with
    /// the reason.
    pub frames: Vec<String>,
    /// What the record holds beside the bar, held to none: each process's cold submission
    /// against the reference's, and the medians of the three.
    pub readings: Vec<String>,
}

/// The median of each side of three pairs, or `None` where a process holds no pair.
pub fn medians(pairs: [Option<[f64; 2]>; 3]) -> Option<[f64; 2]> {
    let [first, second, third] = pairs;
    let pairs = [first?, second?, third?];
    Some([0, 1].map(|side| {
        let mut of = pairs.map(|pair| pair[side]);
        of.sort_by(f64::total_cmp);
        of[1]
    }))
}

/// A Vulkan record under its bars (§3). Each frame is held by the cycles its thread was
/// counted for with both executors held to the most capable core, in each process; a frame
/// whose held set, count or core the record does not establish is unread, with the reason.
/// Its cold launch is held on the whole, from just before each executor is asked for its
/// device, each process by itself and by the medians of the three; a record whose rows hold
/// only the submission is unread there. The cold submission is printed beside the
/// reference's as a reading, with no finding. The warm launch is held on the submission, to
/// half its own cold launch's.
pub fn vulkan(record: &str) -> Judged {
    let rows = rows(record);
    let whole = rows.vulkan();
    let (mut findings, mut frames) = (vec![], vec![]);
    for (process, reading) in whole.into_iter().enumerate() {
        let of = format!("process {}", process + 1);
        for (workload, frame) in VULKAN_FRAMES.iter().enumerate() {
            let work = rows.work.work(process, workload);
            frames.push(work.said(&of, frame));
            if work.met() != Some(true) {
                findings.push(work.said(&of, frame));
            }
        }
        let found = judge_by(VULKAN_BARS, reading).into_iter();
        findings.extend(found.map(|finding| said(&of, finding)));
    }
    let by_medians = held(VULKAN_BARS[1], medians(whole.map(|reading| reading[1])));
    findings.extend(by_medians.map(|finding| said("medians", finding)));
    let submitted = rows.readings(|launch| Some(launch.submission));
    let submitted = submitted.map(|reading| reading[3]);
    let reading = |of: String, pair: Option<[f64; 2]>| {
        let cold = BARS[3].0;
        let Some([native, control]) = pair else {
            return format!("{of}: {cold} unread: a reading, held to no bar");
        };
        let no = if native > control { "" } else { "no " };
        format!(
            "{of}: {cold} {native:.5} against the reference's {control:.5}, {no}longer: a reading, held to no bar"
        )
    };
    let mut readings: Vec<String> = (1..=3)
        .zip(submitted)
        .map(|(process, pair)| reading(format!("process {process}"), pair))
        .collect();
    readings.push(reading("medians".into(), medians(submitted)));
    findings.extend(rows.unread);
    Judged {
        findings,
        frames,
        readings,
    }
}

#[test]
fn seeded_readings_over_each_admission_threshold_are_refused() {
    let at_limit: Reading = [
        Some([85., 100.]),
        Some([105., 100.]),
        Some([100., 100.]),
        Some([50., 100.]),
        Some([25., 50.]),
    ];
    assert!(judge(at_limit).is_empty());
    for (i, (bar, share)) in BARS.into_iter().enumerate() {
        let mut over = at_limit;
        let [native, control] = over[i].as_mut().unwrap();
        *native += 1.;
        let limit = *control * share;
        assert_eq!(judge(over), [Finding::Miss(bar, limit + 1., limit)]);
        let mut unread = at_limit;
        unread[i] = None;
        assert_eq!(judge(unread), [Finding::Unread(bar)]);
        eprintln!("{bar} refused over {limit}, and unread");
    }
}

/// The Vulkan executor's bars of time are three: the steady frame's elapsed time and the
/// warm launch as every executor's, and the cold launch held to the reference's own time
/// and no less. No bar of time holds either of its frames.
#[test]
fn seeded_vulkan_readings_over_each_of_its_thresholds_are_refused() {
    let cold = ("cold launch from before its device (ms)", 1.0);
    assert_eq!(VULKAN_BARS, [BARS[2], cold, BARS[4]]);
    assert_eq!(VULKAN_FRAMES, ["2,000-draw frame", "steady frame"]);
    // An elapsed time and a cold launch as long as the reference's, and a warm launch
    // half as long as that.
    let at_limit: Reading<3> = [Some([100., 100.]), Some([100., 100.]), Some([50., 100.])];
    assert!(judge_by(VULKAN_BARS, at_limit).is_empty());
    // Every other executor's bars refuse that cold launch.
    let other: Reading = [
        Some([85., 100.]),
        Some([105., 100.]),
        at_limit[0],
        at_limit[1],
        at_limit[2],
    ];
    assert_eq!(judge(other), [Finding::Miss(BARS[3].0, 100., 50.)]);
    for (i, (bar, share)) in VULKAN_BARS.into_iter().enumerate() {
        let mut over = at_limit;
        let [native, control] = over[i].as_mut().unwrap();
        *native += 1.;
        let limit = *control * share;
        let found = judge_by(VULKAN_BARS, over);
        assert_eq!(found, [Finding::Miss(bar, limit + 1., limit)]);
        let mut unread = at_limit;
        unread[i] = None;
        assert_eq!(judge_by(VULKAN_BARS, unread), [Finding::Unread(bar)]);
        eprintln!("Vulkan: {bar} refused over {limit}, and unread");
    }
}

#[test]
fn seeded_changes_to_a_complete_record_are_each_one_finding() {
    let spread = |v: f64| format!("{v},{v},{v}");
    let frame = |process: usize, workload: &str, native: f64| {
        let mut row = format!("frame\t{process}\t{workload}\t1,1,1\t1,1,1\t{}", spread(1.));
        for value in [native, native, 0., 100., 100., 0.] {
            row += &format!("\t{}", spread(value));
        }
        row
    };
    let launch = |process: usize, mode: &str, ms: f64| {
        format!("launch\t{process}\t{mode}\t1,1,1\t1,1,1\t{ms}")
    };
    let record = |change: &dyn Fn(usize, &str) -> Option<String>| {
        let mut rows = vec!["# a complete record at its limits".to_owned()];
        for process in 1..=3 {
            let whole = [
                ("heavy", frame(process, "heavy", 85.)),
                ("steady", frame(process, "steady", 100.)),
                ("cold", launch(process, "cold", 50.)),
                ("wgpu", launch(process, "wgpu", 100.)),
                ("warm", launch(process, "warm", 25.)),
            ];
            for (name, row) in whole {
                match change(process, name) {
                    Some(changed) if changed.is_empty() => {}
                    Some(changed) => rows.push(changed),
                    None => rows.push(row),
                }
            }
        }
        rows.join("\n")
    };
    assert_eq!(findings(&record(&|_, _| None)), Vec::<String>::new());
    let one = |name: &'static str, row: String, finding: &str| {
        let changed =
            record(&|process, row_name| (process == 2 && row_name == name).then(|| row.clone()));
        assert_eq!(findings(&changed), [finding], "{name}");
    };
    one(
        "heavy",
        frame(2, "heavy", 86.),
        "process 2: 2,000-draw CPU (us) 86.00000 exceeds 85.00000",
    );
    one(
        "cold",
        launch(2, "cold", 50.5),
        "process 2: cold pipelines (ms) 50.50000 exceeds 50.00000",
    );
    one(
        "warm",
        launch(2, "warm", 26.),
        "process 2: warm pipelines (ms) 26.00000 exceeds 25.00000",
    );
    one(
        "warm",
        String::new(),
        "process 2: warm pipelines (ms) unread",
    );
    one(
        "wgpu",
        "launch\t2\twgpu\t-\t-\t100".into(),
        "process 2: wgpu launch load unread",
    );
}

/// A complete Vulkan record whose launch rows hold both spans, at its limits on the frames
/// and under them on the launches: each cold launch takes 150 ms from before its device
/// against the reference's 200 and its submission 50 against 100, and each warm submission
/// 25. A change names a process, a launch and that row's three times. Its frame bar's rows
/// are `frame_bar::tests::complete`'s, each frame counted at 85 of the reference's 100.
#[cfg(test)]
fn whole_record(changes: &[(usize, &str, [f64; 3])]) -> String {
    let spread = |v: f64| format!("{v},{v},{v}");
    let mut rows = vec![];
    for process in 1..=3 {
        for (workload, native) in [("heavy", 85.), ("steady", 100.)] {
            let mut row = format!("frame\t{process}\t{workload}\t1,1,1\t1,1,1\t1,1,1");
            for value in [native, native, 0., 100., 100., 0.] {
                row += &format!("\t{}", spread(value));
            }
            rows.push(row);
        }
        rows.extend(frame_bar::tests::complete(process));
        let launches = [
            ("cold", [50., 150., 90.]),
            ("wgpu", [100., 200., 90.]),
            ("warm", [25., 120., 90.]),
        ];
        for (mode, held) in launches {
            let changed = changes.iter().find(|c| (c.0, c.1) == (process, mode));
            let [submission, whole, device] = changed.map_or(held, |c| c.2);
            rows.push(format!(
                "launch\t{process}\t{mode}\t1,1,1\t1,1,1\t{submission}\t{whole}\t{device}"
            ));
        }
    }
    rows.join("\n")
}

/// The Vulkan executor's cold launch is judged on the whole and on nothing else. A whole over
/// the reference's is a miss though the submission is under it, in its process and, once two
/// processes miss, by the medians; a submission over the reference's is printed as a reading
/// and found as nothing where the whole is under. The warm launch is judged on the
/// submission, whatever its whole.
#[test]
fn seeded_vulkan_cold_launch_is_judged_on_the_whole_and_its_submission_is_a_reading() {
    let bar = "cold launch from before its device (ms)";
    let no_longer = [
        "process 1: cold pipelines (ms) 50.00000 against the reference's 100.00000, no longer: a reading, held to no bar",
        "process 2: cold pipelines (ms) 50.00000 against the reference's 100.00000, no longer: a reading, held to no bar",
        "process 3: cold pipelines (ms) 50.00000 against the reference's 100.00000, no longer: a reading, held to no bar",
        "medians: cold pipelines (ms) 50.00000 against the reference's 100.00000, no longer: a reading, held to no bar",
    ];
    let held = vulkan(&whole_record(&[]));
    assert_eq!(held.findings, [""; 0]);
    assert_eq!(held.readings, no_longer);
    // The bar reads each process's whole beside the reference's, and no submission.
    let (read, loads) = vulkan_readings(&whole_record(&[]));
    assert_eq!(read.map(|reading| reading[1]), [Some([150., 200.]); 3]);
    assert_eq!(loads, [""; 0]);

    // The whole misses and the submission meets: found missing, in that process.
    let over = [50., 200.5, 90.];
    let missed = vulkan(&whole_record(&[(2, "cold", over)]));
    let miss = |of: &str| format!("{of}: {bar} 200.50000 exceeds 200.00000");
    assert_eq!(missed.findings, [miss("process 2")]);
    assert_eq!(missed.readings, no_longer);
    // In two processes it is the record's median too.
    let twice = vulkan(&whole_record(&[(1, "cold", over), (2, "cold", over)]));
    let expected = [miss("process 1"), miss("process 2"), miss("medians")];
    assert_eq!(twice.findings, expected);

    // The reverse, the submission over the reference's under a whole that meets: found
    // meeting, with the submission's miss printed as a reading.
    let reverse = vulkan(&whole_record(&[(2, "cold", [100.5, 199., 90.])]));
    assert_eq!(reverse.findings, [""; 0]);
    let longer = "process 2: cold pipelines (ms) 100.50000 against the reference's 100.00000, longer: a reading, held to no bar";
    assert_eq!(reverse.readings[1], longer);
    assert_eq!(
        (&reverse.readings[0], &reverse.readings[2..]),
        (&no_longer[0].to_owned(), &held.readings[2..])
    );
    // Every other executor's judge reads that record by its submissions, and misses there.
    let halved = findings(&whole_record(&[(2, "cold", [100.5, 199., 90.])]));
    let expected = ["process 2: cold pipelines (ms) 100.50000 exceeds 50.00000"];
    assert_eq!(halved, expected);

    // The warm launch is held to half its cold launch's submission, whatever its whole.
    let warm = vulkan(&whole_record(&[(2, "warm", [26., 120., 90.])]));
    let expected = ["process 2: warm pipelines (ms) 26.00000 exceeds 25.00000"];
    assert_eq!(warm.findings, expected);
    let long = vulkan(&whole_record(&[(2, "warm", [25., 400., 90.])]));
    assert_eq!(long.findings, [""; 0]);
    eprintln!("{}\n{longer}", miss("process 2"));
}

/// A record whose launch rows hold the submission alone is unread on the Vulkan executor's
/// cold bar, in each process and by the medians, and is no pass; its submissions are still
/// printed as readings. One row without the whole leaves its process and the medians unread.
/// Every other executor's judge reads the rows the same with the two times or without.
#[test]
fn seeded_vulkan_record_without_the_whole_is_unread_on_its_cold_bar() {
    let whole = whole_record(&[]);
    let narrow = |row: &str| match row.rsplitn(3, '\t').collect::<Vec<_>>()[..] {
        [_, _, submitted] if row.starts_with("launch") => submitted.to_owned(),
        _ => row.to_owned(),
    };
    let unread = |of: &str| format!("{of}: cold launch from before its device (ms) unread");
    let submitted: Vec<String> = whole.lines().map(narrow).collect();
    let judged = vulkan(&submitted.join("\n"));
    let every = ["process 1", "process 2", "process 3", "medians"].map(unread);
    assert_eq!(judged.findings, every);
    assert_eq!(judged.readings, vulkan(&whole).readings);
    assert_eq!(readings(&submitted.join("\n")), readings(&whole));
    assert_eq!(findings(&submitted.join("\n")), findings(&whole));
    assert_eq!(launches(&whole)[1][0].unwrap().whole, Some([150., 90.]));
    assert_eq!(launches(&submitted.join("\n"))[1][0].unwrap().whole, None);

    let one = whole.lines().map(|row| {
        if row.starts_with("launch\t3\twgpu") {
            narrow(row)
        } else {
            row.to_owned()
        }
    });
    let judged = vulkan(&one.collect::<Vec<_>>().join("\n"));
    assert_eq!(judged.findings, [unread("process 3"), unread("medians")]);
    eprintln!("{}", every.join("\n"));
}

/// A launch row whose device and submission together take longer than its whole is no
/// reading of one launch, and is refused by its line: by one nanosecond here. A row whose
/// parts are its whole to the nanosecond is read, though their sum as written passes it.
#[test]
#[should_panic(expected = "launch\t2\tcold\t1,1,1\t1,1,1\t50.000001\t140\t90")]
fn seeded_launch_whose_parts_exceed_its_whole_is_refused() {
    let parts = [58.973477, 143.127581, 84.154104];
    assert!(parts[0] + parts[2] > parts[1]);
    assert_eq!(
        vulkan(&whole_record(&[(2, "cold", parts)])).findings,
        [""; 0]
    );
    vulkan(&whole_record(&[(2, "cold", [50.000001, 140., 90.])]));
}

/// A record that holds no count reads unread on both frames of every process through every
/// entry that judges a Vulkan record, whatever its processor times: the findings, the
/// frame bar's lines and its verdicts. No entry holds a Vulkan frame to a share of a time:
/// the Vulkan executor's bars of time name neither frame, and the judge of every other
/// executor's record, which reads processor time, says nothing of a count.
#[test]
fn seeded_record_with_no_count_is_unread_through_every_entry_that_judges_a_vulkan_frame() {
    let complete = whole_record(&[]);
    assert_eq!(vulkan(&complete).findings, [""; 0]);
    let counted: Vec<&str> = complete
        .lines()
        .filter(|row| row.starts_with("counted\t"))
        .collect();
    assert_eq!(counted.len(), 12);
    let mut record = complete.clone();
    for row in counted {
        let cells: Vec<&str> = row.split('\t').collect();
        let none = format!("{}\tnone: errno 13", cells[..4].join("\t"));
        record = record.replacen(row, &none, 1);
    }
    let unread = |of: usize, frame: &str| {
        format!("process {of}: {frame} unread: the thread's cycles were not counted: errno 13")
    };
    let every = [1, 2, 3].map(|of| VULKAN_FRAMES.map(|frame| unread(of, frame)));
    let judged = vulkan(&record);
    assert_eq!(judged.findings, every.concat());
    assert_eq!(judged.frames, every.concat());
    for of in work(&record).as_flattened() {
        assert_eq!((of.met(), of.ratio()), (None, None), "{of:?}");
    }
    // The bars of time read the same of both records, and neither names a frame.
    assert_eq!(vulkan_readings(&record), vulkan_readings(&complete));
    assert!(judge_by(VULKAN_BARS, vulkan_readings(&record).0[0]).is_empty());
    assert!(VULKAN_BARS.iter().all(|(bar, _)| !bar.contains("frame")));
    // The judge of another executor's record: processor time, its steady bar met at 100
    // against 100. It is not this record's, and a count is nothing to it.
    assert_eq!(findings(&record), findings(&complete));
    assert_eq!(findings(&record), [""; 0]);
    eprintln!("{}", every.concat().join("\n"));
}

/// A row of the frame bar's own kinds that is not of its form makes what it is of unread and
/// never a panic, through the entry that reads a record: spaces where its tabs belong, a space
/// before it, or too few cells, in a `counted`, `held`, `# cores`, `# counters`, `# complete`
/// or `# block` row. A row that names its set leaves that frame unread, one that names its
/// process alone both of its frames, and one that names no process every frame.
#[test]
fn seeded_malformed_row_of_the_frame_bar_s_kinds_is_unread_and_never_a_panic() {
    let complete = whole_record(&[]);
    assert_eq!(vulkan(&complete).findings, [""; 0]);
    let row = |starts: &str| {
        let found = complete.lines().find(|row| row.starts_with(starts));
        found.unwrap_or_else(|| panic!("{starts}")).to_owned()
    };
    let not = "a row of the frame bar is not of its form";
    // The row as it is, what it becomes, and the frames it leaves unread.
    let spaced = |starts: &str| (row(starts), row(starts).replace('\t', " "));
    let short = |starts: &str, cells: usize| {
        let whole = row(starts);
        let kept: Vec<&str> = whole.split('\t').take(cells).collect();
        (whole.clone(), kept.join("\t"))
    };
    // A space before the row's first cell.
    let indented = |starts: &str| (row(starts), format!(" {}", row(starts)));
    let seeds = [
        (indented("counted\t2\theavy\theld"), 2..3),
        (indented("# cores\t2"), 2..4),
        (spaced("counted\t2\theavy\theld"), 2..3),
        (
            (
                row("counted\t2\theavy\theld"),
                "counted 2 heavy held".into(),
            ),
            2..3,
        ),
        (short("counted\t2\theavy\theld", 4), 2..3),
        (short("counted\t2\theavy\theld", 3), 2..3),
        (short("counted\t2\theavy\theld", 2), 2..4),
        (short("counted\t2\theavy\theld", 1), 0..6),
        (spaced("held\t2\tsteady"), 3..4),
        (short("held\t2\tsteady", 5), 3..4),
        (short("held\t2\tsteady", 3), 3..4),
        ((row("held\t2\tsteady"), "held".into()), 0..6),
        (spaced("# cores\t2"), 2..4),
        (short("# cores\t2", 3), 2..4),
        (short("# cores\t2", 2), 2..4),
        (short("# cores\t2", 1), 0..6),
        (spaced("# counters\t2"), 2..4),
        (short("# counters\t2", 3), 2..4),
        (spaced("# complete\t2"), 2..4),
        (short("# complete\t2", 1), 0..6),
        (spaced("# block\t2\theavy\theld\twgpu\t7\t"), 2..3),
        (short("# block\t2\theavy\theld\twgpu\t7\t", 9), 2..3),
        (short("# block\t2\theavy\theld\twgpu\t7\t", 3), 2..3),
        (short("# block\t2\theavy\theld\twgpu\t7\t", 2), 2..4),
    ];
    let met = vulkan(&complete).frames;
    for ((from, to), unread) in seeds {
        let changed = complete.replacen(&from, &to, 1);
        assert_ne!(changed, complete, "{to:?}");
        let judged = vulkan(&changed).frames;
        for (at, line) in judged.iter().enumerate() {
            match unread.contains(&at) {
                true => assert!(line.contains(" unread: "), "{to:?}: {line}"),
                false => assert_eq!(*line, met[at], "{to:?}"),
            }
        }
        // The first frame it leaves unread says so by the row.
        let said = &judged[unread.start];
        let named = [not, "a row names n", "a block row holds "];
        let named = named.iter().any(|reason| said.contains(reason));
        assert!(named, "{to:?}: {said}");
        eprintln!("{said}");
    }
}
