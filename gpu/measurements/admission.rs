//! The judge of an admission record (LLP 1187 §3): the `frame` and `launch` rows of three
//! processes, read from the record's text. A reading over its bar is a miss, and a reading
//! the record does not hold is unread; neither is a pass. A record is read by its executor's
//! bars.

/// Each bar and the share of its control the native reading may reach.
pub type Bars = [(&'static str, f64); 5];

/// Every executor's bars but the Vulkan executor's.
pub const BARS: Bars = [
    ("2,000-draw CPU (us)", 0.85),
    ("steady CPU (us)", 1.05),
    ("steady wall (us)", 1.0),
    ("cold pipelines (ms)", 0.5),
    ("warm pipelines (ms)", 0.5),
];

/// The Vulkan executor's bars: its cold launch may take as long as the reference's (§3), and
/// every other bar is `BARS`'s.
pub const VULKAN_BARS: Bars = {
    let mut bars = BARS;
    bars[3].1 = 1.0;
    bars
};

/// One process's native reading and its control for each bar, in the order of `BARS`: wgpu
/// for the first four, and the same process's cold launch for the warm one. `None` is a
/// reading the record does not hold.
pub type Reading = [Option<[f64; 2]>; 5];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Finding {
    Miss(&'static str, f64, f64),
    Unread(&'static str),
}

/// The record's three processes, and the launch rows whose loads were not read (`-`).
pub fn readings(record: &str) -> ([Reading; 3], Vec<String>) {
    let mut frames = [[[None; 2]; 2]; 3];
    let mut launches = [[None; 3]; 3];
    let mut unread = Vec::new();
    for line in record.lines() {
        if line.starts_with('#') || line.is_empty() {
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
                let slot = match *workload {
                    "heavy" => 0,
                    "steady" => 1,
                    _ => panic!("unknown frame workload {workload}"),
                };
                let [cpu, wall] = [[native_cpu, wgpu_cpu], [native_wall, wgpu_wall]]
                    .map(|pair| pair.map(|s| triple(s)[0]));
                assert!(frames[process][slot][0].replace(cpu).is_none(), "{line}");
                assert!(frames[process][slot][1].replace(wall).is_none(), "{line}");
            }
            ["launch", _, mode, before, after, time] => {
                let slot = match *mode {
                    "cold" => 0,
                    "wgpu" => 1,
                    "warm" => 2,
                    _ => panic!("unknown launch mode {mode}"),
                };
                assert!(
                    launches[process][slot].replace(number(time)).is_none(),
                    "{line}"
                );
                if [before, after].contains(&&"-") {
                    unread.push(format!(
                        "process {}: {mode} launch load unread",
                        process + 1
                    ));
                }
            }
            _ => panic!("malformed admission record: {line}"),
        }
    }
    let readings = std::array::from_fn(|i| {
        let [cold, wgpu, warm] = launches[i];
        [
            frames[i][0][0],
            frames[i][1][0],
            frames[i][1][1],
            cold.zip(wgpu).map(|(cold, wgpu)| [cold, wgpu]),
            warm.zip(cold).map(|(warm, cold)| [warm, cold]),
        ]
    });
    (readings, unread)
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

/// One process's findings under an executor's bars.
pub fn judge_by(bars: Bars, reading: Reading) -> Vec<Finding> {
    let found = bars
        .into_iter()
        .zip(reading)
        .filter_map(|((bar, share), pair)| {
            let Some([native, control]) = pair else {
                return Some(Finding::Unread(bar));
            };
            assert!(
                native.is_finite() && native > 0.0 && control.is_finite() && control > 0.0,
                "invalid {bar} reading"
            );
            let limit = control * share;
            (native > limit).then_some(Finding::Miss(bar, native, limit))
        });
    found.collect()
}

/// Every miss and every unread reading of the record, by process.
pub fn findings(record: &str) -> Vec<String> {
    findings_by(BARS, record)
}

/// The same under an executor's bars.
pub fn findings_by(bars: Bars, record: &str) -> Vec<String> {
    let (readings, unread_loads) = readings(record);
    let mut out = Vec::new();
    for (i, reading) in readings.into_iter().enumerate() {
        let process = i + 1;
        let found = judge_by(bars, reading).into_iter();
        out.extend(found.map(|finding| match finding {
            Finding::Miss(bar, actual, limit) => {
                format!("process {process}: {bar} {actual:.5} exceeds {limit:.5}")
            }
            Finding::Unread(bar) => format!("process {process}: {bar} unread"),
        }));
    }
    out.extend(unread_loads);
    out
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

/// The Vulkan executor's cold launch is held to the reference's own time and no less, and
/// its every other reading to the bar every executor's is held to.
#[test]
fn seeded_vulkan_readings_over_each_of_its_thresholds_are_refused() {
    for (i, ((bar, share), vulkan)) in BARS.into_iter().zip(VULKAN_BARS).enumerate() {
        assert_eq!(vulkan, (bar, if i == 3 { 1.0 } else { share }));
    }
    // A cold launch as long as the reference's, and a warm one half as long as that.
    let at_limit: Reading = [
        Some([85., 100.]),
        Some([105., 100.]),
        Some([100., 100.]),
        Some([100., 100.]),
        Some([50., 100.]),
    ];
    assert!(judge_by(VULKAN_BARS, at_limit).is_empty());
    // Every other executor's bars refuse that cold launch.
    let cold = BARS[3].0;
    assert_eq!(judge(at_limit), [Finding::Miss(cold, 100., 50.)]);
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
