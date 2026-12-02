//! The seeds of the frame bar's judge (`frame_bar.rs`): a complete record at its limit, and
//! each change to it the judge must find missed or unread, by the reason it prints.
use super::*;

/// A held block's row: 100 frames on core 7, counted for `cycles` by a counter that ran
/// all the millisecond it was enabled, and for twice as many instructions.
pub fn block(process: usize, workload: &str, executor: &str, n: usize, cycles: u64) -> String {
    format!(
        "# block\t{process}\t{workload}\theld\t{executor}\t{n}\t1.00000\t2.00000\t1.00000\t0.5000\t3.000\t7\t7\t7:100\t0\t3.00\t0\t0\t-\t-\t-\t-\tcycles {cycles},1000000,1000000\tinstructions {},1000000,1000000\tthreads 9,9\tprocess 0,0\tthread 0,0",
        cycles * 2
    )
}

/// The frame bar's rows of one process of a complete record at its limit. Each frame's
/// thread is counted for 85,000,000 cycles a block against the reference's
/// 100,000,000, held to core 7, the largest of the eight it may run on, by counters that
/// opened, and the process's rows end with its completion row. Beside that, and unlike
/// it, the free set is counted for 60,000,000 against 100,000,000 and the held set's
/// processor time is 80 µs against 100.
pub fn complete(process: usize) -> Vec<String> {
    let mut rows = vec![
        format!("# cores\t{process}\tallowed 0-7\tcapacity 1,1,1,1,1,1,2,3\theld to 7"),
        format!(
            "# counters\t{process}\tcycles opened\tinstructions opened\tperf_event_paranoid -1"
        ),
    ];
    for workload in ["heavy", "steady"] {
        let counted = |set: &str, ours: u64| {
            format!(
                "counted\t{process}\t{workload}\t{set}\tvulkan {ours},{ours},{ours}\twgpu 100000000,100000000,100000000\tblocks 24\tframes 100"
            )
        };
        rows.push(counted("free", 60_000_000));
        rows.push(format!("held\t{process}\t{workload}\t1,1,1\t1,1,1\t1,1,1\t80,80,80\t80,80,80\t0,0,0\t100,100,100\t100,100,100\t0,0,0\tcore 7"));
        rows.push(counted("held", 85_000_000));
        for (executor, cycles) in [("vulkan", 85_000_000), ("wgpu", 100_000_000)] {
            rows.extend((1..=24).map(|n| block(process, workload, executor, n, cycles)));
        }
    }
    rows.push(format!("# complete\t{process}"));
    rows
}

/// What the judge says of each process's 2,000-draw frame and then its steady frame.
fn said(record: &str) -> Vec<String> {
    let mut evidence = Evidence::default();
    for line in record.lines() {
        evidence.row(line);
    }
    let each = (0..3).flat_map(|process| [(process, 0), (process, 1)]);
    each.map(|(process, workload)| {
        let frame = ["2,000-draw frame", "steady frame"][workload];
        let of = format!("process {}", process + 1);
        evidence.work(process, workload).said(&of, frame)
    })
    .collect()
}

fn record() -> String {
    (1..=3).flat_map(complete).collect::<Vec<_>>().join("\n")
}

/// The judge's lines of a complete record whose rows a seed has changed: each `from`
/// becomes its `to`, once.
fn seeded(changes: &[(&str, &str)]) -> Vec<String> {
    let mut record = record();
    for (from, to) in changes {
        let changed = record.replacen(from, to, 1);
        assert_ne!(changed, record, "{from:?}");
        record = changed;
    }
    said(&record)
}

fn met(process: usize, frame: &str) -> String {
    format!(
        "process {process}: {frame} met: 0.85000 of the reference's cycles, 85000000 against 100000000 a block of 100 frames, held to core 7"
    )
}

fn every() -> Vec<String> {
    let every = [1, 2, 3].map(|p| [met(p, "2,000-draw frame"), met(p, "steady frame")]);
    every.concat()
}

/// The second process's 2,000-draw frame, as the judge says it.
const SECOND: usize = 2;
const COUNTED: &str = "counted\t2\theavy\theld\tvulkan 85000000,85000000,85000000\twgpu 100000000,100000000,100000000\tblocks 24\tframes 100";
const HELD: &str = "held\t2\theavy\t1,1,1\t1,1,1\t1,1,1\t80,80,80\t80,80,80\t0,0,0\t100,100,100\t100,100,100\t0,0,0\tcore 7";
const CORES: &str = "# cores\t2\tallowed 0-7\tcapacity 1,1,1,1,1,1,2,3\theld to 7";
const COUNTERS: &str = "# counters\t2\tcycles opened\tinstructions opened\tperf_event_paranoid -1";
const COMPLETE: &str = "# complete\t2";
/// What a symmetric machine's cores row says was compared, before its list of cores.
const ALIKE: &str = "symmetric cpuinfo_max_freq 3812176 cpuinfo vendor_id=Vendor,cpu_family=6,model=17,stepping=1 cache 32K,32K,1024K,32768K";

fn fifth(executor: &str, cycles: u64) -> String {
    block(2, "heavy", executor, 5, cycles)
}

/// The bar is met at 85 of 100 and missed one cycle over, by whole numbers: every block
/// of this executor counted for 85,000,001 cycles against the reference's 100,000,000
/// is a miss, which a count divided by its frames before the median would round to
/// 85 %; and so is half a cycle in the median, twelve blocks of the 24 one cycle over.
#[test]
fn seeded_one_cycle_over_in_a_block_is_missed_by_whole_numbers() {
    assert_eq!(said(&record()), every());
    let over = |blocks: std::ops::RangeInclusive<usize>, median: &str, most: &str| {
        let mut record = record().replacen(
            COUNTED,
            &COUNTED.replace(
                "vulkan 85000000,85000000,85000000",
                &format!("vulkan {median},85000000,{most}"),
            ),
            1,
        );
        for n in blocks {
            let was = block(2, "heavy", "vulkan", n, 85_000_000);
            record = record.replacen(&was, &block(2, "heavy", "vulkan", n, 85_000_001), 1);
        }
        said(&record)
    };
    // One block over leaves the median, and the verdict, where they were.
    let one = over(24..=24, "85000000", "85000001");
    assert_eq!(one, every());
    let half = over(13..=24, "85000000.5", "85000001");
    let missed = "process 2: 2,000-draw frame missed: 0.85000 of the reference's cycles, 85000000.5 against 100000000 a block of 100 frames, held to core 7";
    assert_eq!(half[SECOND], missed);
    let all = seeded(&[(
        COUNTED,
        &COUNTED.replace(
            "vulkan 85000000,85000000,85000000",
            "vulkan 85000001,85000001,85000001",
        ),
    )]);
    // The summary alone, which its blocks contradict, is unread; with its blocks, missed.
    assert_eq!(
        all[SECOND],
        "process 2: 2,000-draw frame unread: its counted row gives vulkan other cycles than its block rows"
    );
    let mut record = record().replacen(
        COUNTED,
        &COUNTED.replace(
            "vulkan 85000000,85000000,85000000",
            "vulkan 85000001,85000001,85000001",
        ),
        1,
    );
    for n in 1..=24 {
        let was = block(2, "heavy", "vulkan", n, 85_000_000);
        record = record.replacen(&was, &block(2, "heavy", "vulkan", n, 85_000_001), 1);
    }
    let all = said(&record);
    assert_eq!(
        all[SECOND],
        "process 2: 2,000-draw frame missed: 0.85000 of the reference's cycles, 85000001 against 100000000 a block of 100 frames, held to core 7"
    );
    let others = |found: &[String]| [&found[..SECOND], &found[SECOND + 1..]].concat();
    assert_eq!(others(&all), others(&every()));
    assert_eq!(WORK_OF[0] as f64 / WORK_OF[1] as f64, 0.85);
    eprintln!("{missed}\n{}", all[SECOND]);
}

/// The bar reads the cycles the thread was counted for with both executors held, this
/// executor's over the reference's, and nothing else. Each seed is a reading another
/// judge would take for that count, and none moves the verdict: the free set's cycles,
/// over or under the bar; the processor time of the held set, however long; the order
/// the blocks were read in, since they are joined by their executors' names; and the
/// reference's count over this executor's, which the judge finds missed where its
/// inverse would meet.
#[test]
fn seeded_frame_bar_reads_the_held_set_s_cycles_and_no_other_reading() {
    let free = "counted\t2\theavy\tfree\tvulkan 60000000,60000000,60000000";
    let over = "counted\t2\theavy\tfree\tvulkan 120000000,120000000,120000000";
    assert_eq!(seeded(&[(free, over)]), every());
    let slow = HELD.replace("80,80,80\t80,80,80", "300,300,300\t300,300,300");
    assert_eq!(seeded(&[(HELD, &slow)]), every());

    // The reference's blocks before this executor's: the same verdict.
    let record = record();
    let of = |executor: &str| {
        let named = format!("# block\t2\theavy\theld\t{executor}\t");
        let rows = record.lines().filter(|row| row.starts_with(&named));
        rows.collect::<Vec<_>>().join("\n")
    };
    let [ours, reference] = [of("vulkan"), of("wgpu")];
    let turned = record.replacen(&ours, "# its blocks", 1);
    let turned = turned.replacen(&reference, &ours, 1);
    let turned = turned.replacen("# its blocks", &reference, 1);
    assert_ne!(turned, record);
    assert_eq!(said(&turned), every());

    // The reference's count over this executor's, in the summary and in the blocks:
    // 100 against 85 is missed at 1.17647.
    let mut exchanged = record.replacen(
        COUNTED,
        "counted\t2\theavy\theld\tvulkan 100000000,100000000,100000000\twgpu 85000000,85000000,85000000\tblocks 24\tframes 100",
        1,
    );
    for n in 1..=24 {
        let [ours, theirs] = ["vulkan", "wgpu"].map(|of| {
            let cycles = if of == "vulkan" {
                85_000_000
            } else {
                100_000_000
            };
            (
                block(2, "heavy", of, n, cycles),
                block(2, "heavy", of, n, 185_000_000 - cycles),
            )
        });
        exchanged = exchanged.replacen(&ours.0, &ours.1, 1);
        exchanged = exchanged.replacen(&theirs.0, &theirs.1, 1);
    }
    let missed = "process 2: 2,000-draw frame missed: 1.17647 of the reference's cycles, 100000000 against 85000000 a block of 100 frames, held to core 7";
    assert_eq!(said(&exchanged)[SECOND], missed);
    eprintln!("{}\n{missed}", every().join("\n"));
}

/// A frame whose held set's count the record does not establish is unread, with the
/// reason, and is never met and never a panic. Each seed changes one row of the second
/// process's 2,000-draw frame and leaves every other frame of the record met.
#[test]
fn seeded_frame_whose_evidence_the_record_does_not_carry_is_unread() {
    let none = "counted\t2\theavy\theld\tnone: errno 13";
    let counted = |from: &str, to: &str| COUNTED.replace(from, to);
    let cycles =
        |to: &str| fifth("vulkan", 85_000_000).replace("cycles 85000000,1000000,1000000", to);
    let on = |to: &str| fifth("vulkan", 85_000_000).replace("7\t7\t7:100\t0", to);
    let block_5 = fifth("vulkan", 85_000_000);
    let wgpu_5 = fifth("wgpu", 100_000_000);
    let seeds: Vec<(&str, String, &str)> = vec![
        // A retake's second row, where a discarded attempt's rows were published.
        (
            HELD,
            format!("held\t2\theavy\tnot read: thermal status 2\n{HELD}"),
            "a second held row for one set: held 2 heavy 1,1,1 1,1,1 1,1,1",
        ),
        (
            COUNTED,
            format!("{COUNTED}\n{none}"),
            "a second counted row for one set: counted 2 heavy held none: errno 13",
        ),
        (HELD, "# no held set".into(), "the record holds no held set"),
        (
            HELD,
            "held\t2\theavy\tnot read: thermal status 2".into(),
            "the held set was not read: thermal status 2",
        ),
        (
            HELD,
            "held\t2\theavy\tnot read: the thread was not held".into(),
            "the held set was not read: the thread was not held",
        ),
        (
            HELD,
            HELD.replacen("1,1,1\t1,1,1", "1,1,1\t40.01,1,1", 1),
            "the held set was taken over a one-minute load of 40",
        ),
        (
            HELD,
            HELD.replace("core 7", "core x"),
            "a row of the frame bar is not of its form: held 2 heavy 1,1,1 1,1,1 1,1,1",
        ),
        (
            COUNTED,
            "# no count".into(),
            "the record holds no count of the held set",
        ),
        (
            COUNTED,
            none.into(),
            "the thread's cycles were not counted: errno 13",
        ),
        // The count itself: whole numbers a counter can hold, and greater than nothing.
        (
            COUNTED,
            counted("wgpu 100000000,", "wgpu 1e100,"),
            "\"1e100\" is no count a counter can hold: counted 2 heavy held vulkan 85000000,85000000,85000000 wgpu 1e100,100000000,100000000",
        ),
        (
            COUNTED,
            counted("vulkan 85000000,", "vulkan -85000000,"),
            "\"-85000000\" is no count a counter can hold: counted 2 heavy held vulkan -85000000,85000000,85000000 wgpu 100000000,100000000,100000000",
        ),
        (
            &block_5,
            cycles("cycles 0,1000000,1000000"),
            "block 5 of vulkan counted no cycle",
        ),
        (
            &block_5,
            cycles("cycles -5,1000000,1000000"),
            "\"-5\" is no count a counter can hold: # block 2 heavy held vulkan 5",
        ),
        (
            &block_5,
            cycles("cycles 18446744073709551616,1000000,1000000"),
            "\"18446744073709551616\" is no count a counter can hold: # block 2 heavy held vulkan 5",
        ),
        (
            &block_5,
            cycles("cycles -"),
            "block 5 of vulkan holds no count of its cycles",
        ),
        // Complete by the nanoseconds: one short is not all, and more than all is none.
        (
            &block_5,
            cycles("cycles 85000000,99999,100000"),
            "the cycles counter ran 99999 ns of the 100000 it was enabled in block 5 of vulkan",
        ),
        (
            &block_5,
            cycles("cycles 85000000,100001,100000"),
            "the cycles counter ran 100001 ns of the 100000 it was enabled in block 5 of vulkan",
        ),
        (
            &block_5,
            cycles("cycles 85000000,0,0"),
            "the cycles counter ran 0 ns of the 0 it was enabled in block 5 of vulkan",
        ),
        // The summary is what its named blocks give.
        (
            COUNTED,
            counted("vulkan 85000000,", "vulkan 84000000,"),
            "its counted row gives vulkan other cycles than its block rows",
        ),
        (
            COUNTED,
            counted("100000000\tblocks", "100000001\tblocks"),
            "its counted row gives wgpu other cycles than its block rows",
        ),
        (
            COUNTED,
            counted("blocks 24", "blocks 12"),
            "its counted row is of 12 blocks of 100 frames, where a set holds 24 of 100",
        ),
        (
            COUNTED,
            counted("frames 100", "frames 50"),
            "its counted row is of 24 blocks of 50 frames, where a set holds 24 of 100",
        ),
        (
            COUNTED,
            counted(
                "vulkan 85000000,85000000,85000000\twgpu 100000000,100000000,100000000",
                "wgpu 100000000,100000000,100000000\tvulkan 85000000,85000000,85000000",
            ),
            "a row of the frame bar is not of its form: counted 2 heavy held wgpu 100000000,100000000,100000000 vulkan 85000000,85000000,85000000",
        ),
        (
            &wgpu_5,
            "# no block".into(),
            "23 block rows of wgpu where a set holds 24",
        ),
        (
            &wgpu_5,
            block(2, "heavy", "wgpu", 6, 100_000_000),
            "the block rows of wgpu are not numbered 1 to 24",
        ),
        (
            &wgpu_5,
            wgpu_5.replace("\twgpu\t5\t", "\tthe reference\t5\t"),
            "a block row names an executor that is neither vulkan nor wgpu: # block 2 heavy held the reference 5",
        ),
        // Every block whole on the core the summary names.
        (
            &block_5,
            on("6\t6\t6:100\t0"),
            "block 5 of vulkan was not 100 frames on core 7, the core its held row names",
        ),
        (
            &block_5,
            on("7\t7\t7:50\t0"),
            "block 5 of vulkan was not 100 frames on core 7, the core its held row names",
        ),
        (
            &block_5,
            on("7\t6\t6:40,7:60\t1"),
            "block 5 of vulkan was not 100 frames on core 7, the core its held row names",
        ),
        (
            HELD,
            HELD.replace("core 7", "core 6"),
            "block 1 of vulkan was not 100 frames on core 6, the core its held row names",
        ),
        // A block row of the form before these readings.
        (
            &block_5,
            block_5.rsplitn(6, '\t').last().unwrap().to_owned() + "\t1.700000\t0.850000\t1.0000",
            "a block row holds 19 readings where its form holds 21: # block 2 heavy held vulkan 5",
        ),
        (
            &block_5,
            block_5.replace("threads 9,9", "threads nine"),
            "\"nine\" is no count a counter can hold: # block 2 heavy held vulkan 5",
        ),
    ];
    for (from, to, why) in &seeds {
        let judged = seeded(&[(from, to)]);
        let unread = format!("process 2: 2,000-draw frame unread: {why}");
        assert_eq!(judged[SECOND], unread);
        let others = |found: &[String]| [&found[..SECOND], &found[SECOND + 1..]].concat();
        assert_eq!(others(&judged), others(&every()), "{why}");
        eprintln!("{unread}");
    }
    // A row that names none of the three processes leaves every frame unread.
    let stray = seeded(&[(HELD, &HELD.replacen("held\t2", "held\t4", 1))]);
    let why = "a row names none of the three processes: held 4 heavy 1,1,1 1,1,1 1,1,1";
    assert!(stray.iter().all(|said| said.ends_with(why)), "{stray:?}");
    // One that names no workload leaves both of its process's.
    let both = seeded(&[(HELD, &HELD.replacen("heavy", "light", 1))]);
    let why = "a row names neither workload: held 2 light 1,1,1 1,1,1 1,1,1";
    assert!(both[2].ends_with(why) && both[3].ends_with(why), "{both:?}");
    assert_eq!((&both[..2], &both[4..]), (&every()[..2], &every()[4..]));
}

/// A held set is judged only where its `# cores` row carries evidence that its core is
/// the most capable the thread may run on, and the judge checks that evidence: every
/// allowed core's capacity; or, where no core names one, a hybrid processor's two lists
/// of cores, the held core in the performance list; or every allowed core alike in its
/// greatest frequency, its processor identity and its cache sizes. One allowed core needs
/// no ranking. A process's cores are those of both its workloads.
#[test]
fn seeded_core_the_cores_row_does_not_establish_as_the_most_capable_is_unread() {
    let row = |allowed: &str, evidence: &str| {
        format!("# cores\t2\tallowed {allowed}\t{evidence}\theld to 7")
    };
    let seeds = [
        // Capacities: the greatest of the allowed cores', and every one of them named.
        (row("0-7", "capacity 1,1,1,1,1,1,3,3"), None),
        (row("0-5,7", "capacity 1,1,1,1,1,1,-,3"), None),
        (
            row("0-7", "capacity 1,1,1,1,1,1,4,3"),
            Some("held to core 7 of capacity 3, where core 6 has 4"),
        ),
        (
            row("0-7", "capacity 1,1,1,1,1,1,-,3"),
            Some("core 6 names no capacity where core 7 names 3, and may be the larger"),
        ),
        (
            row("0-7", "capacity 1,1,1,1,1,1,2,-"),
            Some("core 7 names no capacity where core 6 names 2, and may be the larger"),
        ),
        (
            row("0-7", "capacity -"),
            Some(
                "no core its thread may run on names a capacity, so core 7 is not known to be the most capable",
            ),
        ),
        (
            row("0-7", "capacity -,-,-,-,-,-,-,-"),
            Some(
                "no core its thread may run on names a capacity, so core 7 is not known to be the most capable",
            ),
        ),
        (
            row("0-6", "capacity 1,1,1,1,1,1,2,3"),
            Some("held to core 7, which its thread may not run on"),
        ),
        // A hybrid processor's own lists, where no core names a capacity.
        (row("0-7", "classes core 6-7 atom 0-5"), None),
        (
            row("6-7", "classes core 0-5 atom 6-7"),
            Some(
                "held to core 7, which is not of the performance class, and no core its thread may run on is",
            ),
        ),
        (
            row("0-7", "classes core 0-5 atom 6-7"),
            Some("held to core 7, which is not of the performance class, where core 5 is"),
        ),
        (
            row("0-7", "classes core 0-3 atom 4-6"),
            Some("core 7 is not of one of the two classes its cores row names"),
        ),
        (
            row("0-7", "classes core 0-7 atom 6-7"),
            Some("core 6 is not of one of the two classes its cores row names"),
        ),
        // A symmetric machine: no lists of classes, and every allowed core alike in its
        // greatest frequency, its processor identity and its cache sizes, each stated.
        (row("0-7", &format!("{ALIKE} on 0-7")), None),
        (row("0-7", &format!("{ALIKE} on 0-95")), None),
        (
            row("0-7", &format!("{ALIKE} on 0-6")),
            Some("core 7 is not among the cores its cores row says are alike"),
        ),
        // One greatest frequency alone ranks nothing: cores of two kinds may share it.
        (
            row("0-7", "symmetric cpuinfo_max_freq 3812176 on 0-7"),
            Some(
                "a row of the frame bar is not of its form: # cores 2 allowed 0-7 symmetric cpuinfo_max_freq 3812176 on 0-7 held to 7",
            ),
        ),
        (
            row(
                "0-7",
                "symmetric cpuinfo_max_freq 3812176 cpuinfo - cache 32K,32K on 0-7",
            ),
            Some(
                "a row of the frame bar is not of its form: # cores 2 allowed 0-7 symmetric cpuinfo_max_freq 3812176 cpuinfo - cache 32K,32K on 0-7 held to 7",
            ),
        ),
        (
            row(
                "0-7",
                "symmetric cpuinfo_max_freq 3812176 cpuinfo model=17 cache - on 0-7",
            ),
            Some(
                "a row of the frame bar is not of its form: # cores 2 allowed 0-7 symmetric cpuinfo_max_freq 3812176 cpuinfo model=17 cache - on 0-7 held to 7",
            ),
        ),
        (
            row("0-7", &format!("{} on 0-7", ALIKE.replace("3812176", "0"))),
            Some(
                "a row of the frame bar is not of its form: # cores 2 allowed 0-7 symmetric cpuinfo_max_freq 0 cpuinfo vendor_id=Vendor,cpu_family=6,model=17,stepping=1 cache 32K,32K,1024K,32768K on 0-7 held to 7",
            ),
        ),
        (
            row("0-7", "symmetric"),
            Some(
                "a row of the frame bar is not of its form: # cores 2 allowed 0-7 symmetric held to 7",
            ),
        ),
        // One allowed core needs no ranking, whatever the row says of the others; a row
        // that says the thread may run on one core where it may run on more is unread.
        (row("7", "single"), None),
        (row("7", "classes core 0-5 atom 6-7"), None),
        (row("7", "none: core 7 gives no cpuinfo_max_freq"), None),
        (
            row("6-7", "single"),
            Some("its cores row says its thread may run on one core, where it may run on 2"),
        ),
        // Neither: nothing ranks the cores.
        (
            row("0-7", "none: cores 0 and 3 differ in cpuinfo_max_freq"),
            Some(
                "nothing ranks the cores its thread may run on: cores 0 and 3 differ in cpuinfo_max_freq",
            ),
        ),
        (
            row(
                "0-7",
                "none: one list of a hybrid processor's cores was read and not the other",
            ),
            Some(
                "nothing ranks the cores its thread may run on: one list of a hybrid processor's cores was read and not the other",
            ),
        ),
        (
            row(
                "0-7",
                "none: a virtual machine, by the hypervisor flag of /proc/cpuinfo",
            ),
            Some(
                "nothing ranks the cores its thread may run on: a virtual machine, by the hypervisor flag of /proc/cpuinfo",
            ),
        ),
        // The cores the thread may run on, unread: the error is kept and is the reason.
        (
            row("none: errno 22", "none: its allowed cores were not read"),
            Some("the cores its thread may run on were not read: errno 22"),
        ),
        (
            row("-", "capacity -"),
            Some(
                "a row of the frame bar is not of its form: # cores 2 allowed - capacity - held to 7",
            ),
        ),
        (
            "# no cores".to_owned(),
            Some("no cores row says that core 7 is the most capable"),
        ),
        (
            format!("{CORES}\n{CORES}"),
            Some("a second cores row: # cores 2 allowed 0-7 capacity 1,1,1,1,1,1,2,3 held to 7"),
        ),
    ];
    for (to, why) in &seeds {
        let judged = seeded(&[(CORES, to)]);
        let expected: Vec<String> = match why {
            None => every(),
            Some(why) => {
                let mut expected = every();
                for (at, frame) in [(2, "2,000-draw frame"), (3, "steady frame")] {
                    expected[at] = format!("process 2: {frame} unread: {why}");
                }
                expected
            }
        };
        assert_eq!(judged, expected, "{to}");
        eprintln!("{to}: {}", why.unwrap_or("read"));
    }
    // Two cores, of which one names a capacity: the other may be the larger.
    let two = cores(&["allowed 0-1", "capacity 512,-", "held to 0"]).unwrap();
    assert_eq!(
        two.ranks(0).unwrap_err(),
        "core 1 names no capacity where core 0 names 512, and may be the larger"
    );
    let one = cores(&["allowed 0", "capacity 512,-", "held to 0"]).unwrap();
    assert_eq!(one.ranks(0), Ok(()));
    // Where the counters did not open and nothing ranks the cores, the count's reason
    // is said: it is looked for first.
    let none = "counted\t2\theavy\theld\tnone: errno 13";
    let unranked = row("0-7", "none: cores 0 and 3 differ in cpuinfo_max_freq");
    let judged = seeded(&[(CORES, &unranked), (COUNTED, none)]);
    assert_eq!(
        judged[SECOND],
        "process 2: 2,000-draw frame unread: the thread's cycles were not counted: errno 13"
    );
}

/// Three processes of which one is unread are not met by the other two, and the
/// verdict says which.
#[test]
fn seeded_record_with_one_process_unread_is_not_met_by_the_other_two() {
    let record = record().replacen(COUNTED, "counted\t2\theavy\theld\tnone: errno 13", 1);
    let mut evidence = Evidence::default();
    record.lines().for_each(|line| assert!(evidence.row(line)));
    let heavy = [0, 1, 2].map(|process| evidence.work(process, 0).met());
    assert_eq!(heavy, [Some(true), None, Some(true)]);
    assert_eq!(
        verdict(heavy),
        "met in two processes of three and unread in the second"
    );
    assert_eq!(evidence.work(1, 0).ratio(), None);
    assert_eq!(evidence.work(1, 0).medians(), None);
    assert_eq!(evidence.work(0, 0).ratio(), Some(0.85));
    assert_eq!(verdict([Some(true); 3]), "met in each process");
    assert_eq!(verdict([None; 3]), "unread in each process");
    assert_eq!(
        verdict([Some(false), Some(false), None]),
        "missed in two processes of three and unread in the third"
    );
    assert_eq!(
        verdict([None, Some(false), Some(true)]),
        "met in the third, missed in the second and unread in the first"
    );
    assert!(!evidence.row("frame\t1\theavy"));
}

/// The judge's lines of a seed that leaves both frames of the second process unread for
/// one reason and every other frame met.
fn second_unread(changes: &[(&str, &str)], why: &str) {
    let mut expected = every();
    for (at, frame) in [(2, "2,000-draw frame"), (3, "steady frame")] {
        expected[at] = format!("process 2: {frame} unread: {why}");
    }
    assert_eq!(seeded(changes), expected, "{changes:?}");
    eprintln!("{}", expected[2]);
}

/// Rows that speak of the same thing say the same thing, or the bar is unread. The core
/// the `# cores` row says a held set is held to is the core the `held` row and every
/// block name. A `# counters` row that says the cycles counter did not open stands beside
/// no count, and a count is read only where that row says the counter opened.
#[test]
fn seeded_rows_that_contradict_each_other_are_unread() {
    for held in ["-", "6", "07x"] {
        let to = CORES.replace("held to 7", &format!("held to {held}"));
        let why = match held {
            "07x" => format!(
                "a row of the frame bar is not of its form: {}",
                to.replace('\t', " ")
            ),
            _ => format!("its cores row says held to {held}, where its held row names core 7"),
        };
        second_unread(&[(CORES, &to)], &why);
    }
    let refused = COUNTERS.replace("cycles opened", "cycles none: errno 13");
    second_unread(
        &[(COUNTERS, &refused)],
        "its counters row says the cycles counter did not open (errno 13), beside a count of its held set",
    );
    second_unread(
        &[(COUNTERS, "# no counters")],
        "no counters row says that its cycles counter opened",
    );
    second_unread(
        &[(COUNTERS, &format!("{COUNTERS}\n{refused}"))],
        "a second counters row: # counters 2 cycles none: errno 13 instructions opened perf_event_paranoid -1",
    );
    second_unread(
        &[(COUNTERS, &COUNTERS.replace("cycles opened", "cycles open"))],
        "a row of the frame bar is not of its form: # counters 2 cycles open instructions opened perf_event_paranoid -1",
    );
    // The instructions are counted by themselves: refused, they leave the cycles judged.
    let alone = COUNTERS.replace("instructions opened", "instructions none: errno 2");
    assert_eq!(seeded(&[(COUNTERS, &alone)]), every());
    // Where the count itself says the counter was refused, that is the reason.
    let none = "counted\t2\theavy\theld\tnone: errno 13";
    let judged = seeded(&[(COUNTERS, &refused), (COUNTED, none)]);
    assert_eq!(
        judged[SECOND],
        "process 2: 2,000-draw frame unread: the thread's cycles were not counted: errno 13"
    );
}

/// A process's rows end with its completion row, which the reading prints last. A process
/// that stopped after its last block and before it finished leaves every row the bar
/// rests on and no completion row: unread, as is a process whose rows go on after it.
#[test]
fn seeded_process_that_did_not_finish_is_unread() {
    let unfinished =
        "its process printed no completion row, which ends the rows of a process that finished";
    second_unread(&[(COMPLETE, "# no completion row")], unfinished);
    // The record cut off after the third process's last block row.
    let cut = record();
    let cut = cut.strip_suffix("\n# complete\t3").unwrap();
    let mut expected = every();
    for (at, frame) in [(4, "2,000-draw frame"), (5, "steady frame")] {
        expected[at] = format!("process 3: {frame} unread: {unfinished}");
    }
    assert_eq!(said(cut), expected);
    second_unread(
        &[(COMPLETE, &format!("{COMPLETE}\n{COMPLETE}"))],
        "a row follows its process's completion row: # complete 2",
    );
    second_unread(
        &[(COMPLETE, "# complete\t2\tin part")],
        "a row of the frame bar is not of its form: # complete 2 in part",
    );
    // A row of one set after the completion row leaves that set unread.
    let late = block(2, "heavy", "vulkan", 24, 85_000_000);
    let after = seeded(&[
        (&late, "# moved"),
        (COMPLETE, &format!("{COMPLETE}\n{late}")),
    ]);
    assert_eq!(
        after[SECOND],
        "process 2: 2,000-draw frame unread: a row follows its process's completion row: # block 2 heavy held vulkan 24"
    );
    assert_eq!(after[SECOND + 1], every()[SECOND + 1]);
}
