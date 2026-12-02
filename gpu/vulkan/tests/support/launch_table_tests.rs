//! The README's tables of the launch probe's rows (`android-reading launch`): each is what
//! the phones' and the software driver's rows give, cell for cell, and a table that
//! misstates one reading is refused. Part of `tests/admission.rs`.
use super::raised;

/// What `android-reading launch` printed on each phone, whole, a file for each sitting: every
/// `submit` and `call` row and every summary line. The first sitting ran 87 processes
/// (`launch-adreno-722.txt`, `launch-pixel-5.txt`); the three after it ran those and 33 more.
const LAUNCHES: [(&str, [&str; 4]); 2] = [
    (
        "Adreno 722",
        [
            include_str!("../../launch-adreno-722.txt"),
            include_str!("../../launch-adreno-722-2.txt"),
            include_str!("../../launch-adreno-722-3.txt"),
            include_str!("../../launch-adreno-722-4.txt"),
        ],
    ),
    (
        "Pixel 5",
        [
            include_str!("../../launch-pixel-5.txt"),
            include_str!("../../launch-pixel-5-2.txt"),
            include_str!("../../launch-pixel-5-3.txt"),
            include_str!("../../launch-pixel-5-4.txt"),
        ],
    ),
];

/// What `android-reading launch` printed on each phone at its fifth sitting, whole: the
/// executor as it ships, which keeps and warms its compile threads, in the mode's 24
/// processes, every one with its `whole` row.
const AS_SHIPPED: [(&str, &str); 2] = [
    ("Adreno 722", include_str!("../../launch-adreno-722-5.txt")),
    ("Pixel 5", include_str!("../../launch-pixel-5-5.txt")),
];

/// What the probes `android-reading launch` now runs printed on the Linux software driver,
/// in the release build: four rounds of each launch setting over three fixtures and of each
/// pipeline setting, every process with its `whole` row.
const SOFTWARE: &str = include_str!("../../launch-software.txt");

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
    let readme = include_str!("../../README.md");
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
        include_str!("../../README.md").contains(&table),
        "{phone}: the README lacks\n{table}"
    );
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
        include_str!("../../README.md").contains(&table),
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
        include_str!("../../README.md").contains(&table),
        "the README lacks\n{table}"
    );
}

/// Nor is a table that misstates one span of one launch on a phone: the submission as the
/// executor ships, or the reference's frame read from its device's creation.
#[test]
fn seeded_changed_spans_of_a_phone_are_refused_as_its_spans_table() {
    let readme = include_str!("../../README.md");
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
