//! The rows of what the processor was doing through a frame reading's blocks
//! (`processor.rs`), read back and held to each other on a record made here, each
//! misstatement of one refused, and the rows the judge reads (`frame_bar.rs`) taken from the
//! writer to the judge. Part of `tests/admission.rs`.
use super::{judge, processor};
use processor::{Attempt, Block, Class, Sources, System};

/// A block of 100 frames that each took `cpu` µs on a processor, ended on `cores` and ran
/// at `mhz`. Its counters ran for all its processor time: its cycles are that time at its
/// clock, and its instructions 2.4 million a frame.
fn block(cpu: f64, cores: &[(usize, u32)], mhz: f64) -> Block {
    let nanos = (cpu * 100_000.) as u64;
    Block {
        frames: 100,
        times: [cpu, cpu + 300., 300.],
        drained: cpu + 320.,
        ends: [cores[0].0, cores[cores.len() - 1].0].map(Some),
        cores: cores.to_vec(),
        changes: cores.len() as u32 - 1,
        capacity: Some(
            cores
                .iter()
                .map(|&(c, n)| [854., 1024.][c - 6] * f64::from(n))
                .sum::<f64>()
                / 100.,
        ),
        switches: Some([100, 2]),
        mhz: Some(mhz),
        clocks: [Some(mhz); 2],
        counted: [
            Some([(cpu * mhz).round() as u64 * 100, nanos, nanos]),
            Some([240_000_000, nanos, nanos]),
        ],
        threads: Some([9, 9]),
        spent: [Some([120_000, 10_000]), Some([110_000, 10_000])],
    }
}

const CORES: &str = "# cores\t1\tallowed 0-7\tcapacity 230,230,230,230,230,230,854,1024\theld to 7";
const COUNTERS: &str = "# counters\t1\tcycles opened\tinstructions opened\tperf_event_paranoid -1";

/// The rows of one set of one process's 2,000-draw frame: its `frame` or `held` row, its
/// `counted` row, and each executor's `# block` rows and `# processor` row.
fn set_rows(held: bool, read: &[Vec<Block>; 2]) -> Vec<String> {
    let (set, row, core) = match held {
        true => ("held", "held", "\tcore 7"),
        false => ("free", "frame", ""),
    };
    let spreads =
        |of: &[Block]| [0, 1, 2].map(|c| processor::triple(of.iter().map(|b| Some(b.times[c])), 5));
    let pairs = read[0].iter().zip(&read[1]);
    let ratio = processor::triple(pairs.map(|(v, w)| Some(v.times[0] / w.times[0])), 5);
    let spreads = [spreads(&read[0]), spreads(&read[1])].concat().join("\t");
    let mut rows = vec![format!(
        "{row}\t1\theavy\t1,1,1\t1,1,1\t{ratio}\t{spreads}{core}"
    )];
    let of = format!("1\theavy\t{set}");
    rows.push(processor::counted_row(&of, [&read[0], &read[1]], None));
    for (executor, blocks) in processor::EXECUTORS.into_iter().zip(read) {
        let of = format!("1\theavy\t{set}\t{executor}");
        rows.extend(blocks.iter().enumerate().map(|(n, b)| b.row(&of, n + 1)));
        rows.push(processor::summary(&of, blocks));
    }
    rows
}

/// The 24 blocks of each executor of a process's free set, and of its held set.
fn sets() -> [[Vec<Block>; 2]; 2] {
    let free = [
        (0..24)
            .map(|n| match n % 2 {
                0 => block(1050. + f64::from(n), &[(6, 40), (7, 60)], 1804.8),
                _ => block(1100. + f64::from(n), &[(6, 100)], 1612.8),
            })
            .collect::<Vec<_>>(),
        (0..24)
            .map(|n| block(980. + f64::from(n), &[(6, 100)], 1804.8))
            .collect(),
    ];
    let held = free.clone().map(|of| {
        of.iter()
            .map(|b| block(b.times[0] - 200., &[(7, 100)], 2208.))
            .collect()
    });
    [free, held]
}

/// One process's 2,000-draw frame as the reading prints it beside what the processor was
/// doing, made from blocks stated here: 24 free blocks of each executor, on a phone of six
/// small cores, a larger and a largest, and the 24 again with the thread held to the
/// largest, its counters open, and last the row of a process that finished.
fn processor_record() -> String {
    let [free, held] = sets();
    let mut rows = vec![CORES.to_owned(), COUNTERS.to_owned()];
    rows.extend(set_rows(false, &free));
    rows.extend(set_rows(true, &held));
    rows.push(processor::complete_row(1));
    rows.join("\n")
}

/// The record with its held set's blocks changed.
fn with_held(change: impl Fn(usize, usize, &mut Block)) -> String {
    let [free, mut held] = sets();
    for (executor, blocks) in held.iter_mut().enumerate() {
        for (n, block) in blocks.iter_mut().enumerate() {
            change(executor, n + 1, block);
        }
    }
    let mut rows = vec![CORES.to_owned(), COUNTERS.to_owned()];
    rows.extend(set_rows(false, &free));
    rows.extend(set_rows(true, &held));
    rows.push(processor::complete_row(1));
    rows.join("\n")
}

/// What the judge says of the first process's 2,000-draw frame.
fn said(record: &str) -> String {
    judge::work(record)[0][0].said("process 1", "2,000-draw frame")
}

/// The rows of what the processor was doing are read back as the blocks they were printed
/// from, held to each other and to the frame rows of their record. The judge passes over
/// the rows that begin `# ` but the cores' and the held blocks', and reads the rows the
/// reading printed for it: the frame row as it always did, and for the frame bar the held
/// set's count as its blocks give it, which here is over the reference's on the core the
/// `# cores` row names the most capable.
#[test]
fn the_processor_s_rows_are_read_back_beside_the_rows_the_judge_reads() {
    let record = processor_record();
    let sets = processor::checked(&record, 100).unwrap();
    let named = |set: &processor::Set| (set.held, set.executor.clone(), set.blocks.len());
    let each = [false, true].map(|held| ["vulkan", "wgpu"].map(|of| (held, of.to_owned(), 24)));
    assert_eq!(sets.iter().map(named).collect::<Vec<_>>(), each.concat());
    assert_eq!(sets[0].blocks[0].capacity, Some(956.));
    assert_eq!(sets[0].blocks[0].estimate(), Some(1050. * 1804.8 / 1e6));
    assert_eq!(judge::readings(&record).0[0][0], Some([1086.5, 991.5]));
    let counted = "counted\t1\theavy\theld\tvulkan 195739200,187680000,203798400\twgpu 174763200,172224000,177302400\tblocks 24\tframes 100";
    assert!(record.lines().any(|row| row == counted), "{record}");
    let held = judge::Work::Counted {
        cycles: [2 * 195_739_200, 2 * 174_763_200],
        core: 7,
    };
    assert_eq!(judge::work(&record)[0][0], held);
    assert_eq!(
        said(&record),
        "process 1: 2,000-draw frame missed: 1.12003 of the reference's cycles, 195739200 against 174763200 a block of 100 frames, held to core 7"
    );
    // The reference's blocks read before this executor's are the same record to both.
    let (ours, rest): (Vec<&str>, Vec<&str>) = record
        .lines()
        .partition(|row| row.starts_with("# block\t1\theavy\theld\tvulkan\t"));
    let at = rest
        .iter()
        .position(|row| row.starts_with("# processor\t1\theavy\theld\twgpu"));
    let mut turned = rest.clone();
    turned.splice(at.unwrap()..at.unwrap(), ours);
    let turned = turned.join("\n");
    assert_ne!(turned, record);
    assert_eq!(processor::checked(&turned, 100).unwrap().len(), 4);
    assert_eq!(judge::work(&turned)[0][0], held);
    eprintln!("{record}");
}

/// A row that says other than its blocks read is refused, by what it misstates: a held
/// block that left its core, a busy share, an estimate, a capacity, a count where no
/// counter opened, a `# processor` row and a frame row that are not their blocks' spread, a
/// `held` row of another core than its blocks', and a `counted` row that is not its own
/// set's counts: the free set's cycles in the held set's row, a count left out where the
/// blocks hold one, and blocks the row does not count.
#[test]
fn seeded_changes_to_the_processor_s_rows_are_each_refused() {
    let record = processor_record();
    let seeds = [
        (
            "7\t7\t7:100\t0\t1024.00",
            "7\t6\t6:40,7:60\t1\t956.00",
            "a held block left core 7",
        ),
        (
            "\t0.7778\t",
            "\t0.7800\t",
            "the busy share is not the processor time over the elapsed",
        ),
        (
            "\t1.8950\t",
            "\t1.9000\t",
            "the estimate is not the processor time multiplied by the mean clock",
        ),
        (
            "854,1024\theld",
            "854,1000\theld",
            "the capacity is not the mean of its cores'",
        ),
        (
            "\tcycles opened\t",
            "\tcycles none: errno 13\t",
            "a count of cycles where no counter opened",
        ),
        (
            "\tinstructions opened\t",
            "\tinstructions none: errno 13\t",
            "a count of instructions where no counter opened",
        ),
        (
            "vulkan\t1086.50000,",
            "vulkan\t1087.50000,",
            "a processor row is not the spread of its blocks",
        ),
        (
            "\t1086.50000,1050.00000,",
            "\t1085.50000,1050.00000,",
            "a frame row is not the spread of its blocks",
        ),
        (
            "held\t1\theavy\t1,1,1\t1,1,1\t1.1",
            "held\t1\theavy\t1,1,1\t1,1,1\t1.2",
            "a frame row is not the spread of its blocks",
        ),
        (
            "\tcore 7",
            "\tcore 6",
            "a held row names another core than its blocks'",
        ),
        (
            "counted\t1\theavy\theld\tvulkan 195739200,187680000,203798400",
            "counted\t1\theavy\theld\tvulkan 186044160,177004800,200759040",
            "a counted row is not the counts of its blocks",
        ),
        (
            "counted\t1\theavy\theld\tvulkan 195739200,187680000,203798400\twgpu 174763200,172224000,177302400\tblocks 24\tframes 100",
            "counted\t1\theavy\theld\tnone: errno 13",
            "a counted row is not the counts of its blocks",
        ),
        (
            "wgpu 174763200,172224000,177302400\tblocks 24\tframes 100",
            "wgpu 174763200,172224000,177302400\tblocks 12\tframes 100",
            "a counted row is not the counts of its blocks",
        ),
        (
            "\tthreads 9,9\tprocess 120000,10000\tthread 110000,10000\n# processor",
            "\tthreads 9,31\tprocess 120000,10000\tthread 110000,10000\n# processor",
            "a processor row is not the spread of its blocks",
        ),
    ];
    for (from, to, why) in seeds {
        let changed = record.replacen(from, to, 1);
        assert_ne!(changed, record, "{from:?}");
        let refused = processor::checked(&changed, 100).unwrap_err();
        assert!(refused.starts_with(why), "{from:?}: {refused}");
    }
    // A policy's mean clock weighs each frequency by the time spent at it, in its ticks.
    let (from, to) = (
        vec![[300_000, 10], [1_800_000, 5]],
        vec![[300_000, 13], [1_800_000, 14]],
    );
    assert_eq!(processor::mean_khz(&from, &to), Some(1_425_000.));
    assert_eq!(processor::mean_khz(&to, &to), None);
}

/// The count is whole numbers from the counter to the judge, which decides by them and
/// before anything is rounded. A counter that ran one nanosecond short of the time it was
/// enabled did not count all of a block, though that share prints as 1.0000: unread. A
/// counter that ran longer than it was enabled is no counter's reading: unread. This
/// executor's blocks counted for 85,000,001 cycles against the reference's 100,000,000 are
/// a miss, where each count divided by its 100 frames is 85 % to the cycle.
#[test]
fn seeded_count_is_judged_by_its_whole_numbers_from_the_writer_to_the_judge() {
    assert_eq!(format!("{:.4}", 99_999. / 100_000.), "1.0000");
    let short = with_held(|executor, n, block| {
        if (executor, n) == (0, 3) {
            block.counted[0] = Some([85_000_000, 99_999, 100_000]);
        }
    });
    processor::checked(&short, 100).unwrap();
    assert_eq!(
        said(&short),
        "process 1: 2,000-draw frame unread: the cycles counter ran 99999 ns of the 100000 it was enabled in block 3 of vulkan"
    );
    let long = with_held(|executor, n, block| {
        if (executor, n) == (1, 24) {
            block.counted[0] = Some([85_000_000, 100_001, 100_000]);
        }
    });
    assert_eq!(
        processor::checked(&long, 100)
            .unwrap_err()
            .split(':')
            .next(),
        Some("the counter of cycles ran longer than it was enabled")
    );
    assert_eq!(
        said(&long),
        "process 1: 2,000-draw frame unread: the cycles counter ran 100001 ns of the 100000 it was enabled in block 24 of wgpu"
    );
    let over = |ours: u64| {
        with_held(move |executor, _, block| {
            let count = [ours, 100_000_000][executor];
            block.counted[0] = Some([count, 1_000_000, 1_000_000]);
        })
    };
    assert_eq!((85_000_001_u64 / 100) * 100, 85 * (100_000_000 / 100));
    processor::checked(&over(85_000_001), 100).unwrap();
    assert_eq!(
        said(&over(85_000_001)),
        "process 1: 2,000-draw frame missed: 0.85000 of the reference's cycles, 85000001 against 100000000 a block of 100 frames, held to core 7"
    );
    assert_eq!(
        said(&over(85_000_000)),
        "process 1: 2,000-draw frame met: 0.85000 of the reference's cycles, 85000000 against 100000000 a block of 100 frames, held to core 7"
    );
    let zero = with_held(|executor, n, block| {
        if (executor, n) == (0, 1) {
            block.counted[0] = Some([0, 1_000_000, 1_000_000]);
        }
    });
    assert_eq!(
        said(&zero),
        "process 1: 2,000-draw frame unread: block 1 of vulkan counted no cycle"
    );
}

/// The cycles are counted and judged by themselves. A thread refused its instructions, or
/// counted for them through part of its time, is judged by its cycles as one counted for
/// both is; a thread refused its cycles is unread whatever its instructions.
#[test]
fn seeded_instructions_refused_or_counted_in_part_leave_the_cycles_judged() {
    let counted = said(&processor_record());
    assert!(counted.contains(" missed: 1.12003 of "), "{counted}");
    let refused = with_held(|_, _, block| block.counted[1] = None);
    assert!(refused.contains("\tcycles 187680000,85000000,85000000\tinstructions -\t"));
    assert_eq!(said(&refused), counted);
    // The record's reader holds the blocks to the `# counters` row.
    let unopened = refused.replacen(
        "\tinstructions opened\t",
        "\tinstructions none: errno 2\t",
        1,
    );
    let free: Vec<String> = unopened
        .lines()
        .map(|row| match row.split_once("\tinstructions 240000000,") {
            Some((before, after)) if row.starts_with("# block\t1\theavy\tfree") => {
                let rest = after.split_once('\t').unwrap().1;
                format!("{before}\tinstructions -\t{rest}")
            }
            _ => row.to_owned(),
        })
        .collect();
    let free = free.join("\n");
    let why = processor::checked(&free, 100).unwrap_err();
    assert!(
        why.starts_with("a processor row is not the spread"),
        "{why}"
    );
    let partial = with_held(|_, _, block| {
        let [count, ran, enabled] = block.counted[1].unwrap();
        block.counted[1] = Some([count / 2, ran / 2, enabled]);
    });
    processor::checked(&partial, 100).unwrap();
    assert_eq!(said(&partial), counted);
    let uncounted = with_held(|_, _, block| block.counted[0] = None);
    assert!(uncounted.contains("counted\t1\theavy\theld\tnone: a block was not counted"));
    assert_eq!(
        said(&uncounted),
        "process 1: 2,000-draw frame unread: the thread's cycles were not counted: a block was not counted"
    );
    // A reading whose thread is refused both says the cycles' error.
    let refused = |_| Err(13);
    let sources = Sources::of(System::default(), processor::counters(refused));
    assert_eq!(sources.uncounted(), Some("errno 13"));
}

/// Each counter is opened by itself: a thread refused its instructions alone keeps the
/// counter of its cycles, and its blocks are counted by it. The opening is the reading's
/// own (`processor::counters`), given here a counter that stands for the cycles', a file
/// of two readings of a count with the nanoseconds it was enabled and ran, and a refusal
/// of the instructions'. An opening that dropped the cycles with the instructions would
/// leave the block no count.
#[test]
fn seeded_cycles_counter_opens_and_counts_where_the_instructions_are_refused() {
    let dir = std::env::temp_dir().join(format!("exact-counter-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cycles");
    let words = [1_000_u64, 5_000, 5_000, 85_001_000, 1_005_000, 1_005_000];
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
    std::fs::write(&path, bytes).unwrap();
    let open = |event: u64| match event {
        0 => std::fs::File::open(&path).map_err(|_| 2),
        _ => Err(2),
    };
    let sources = Sources::of(System::default(), processor::counters(open));
    assert_eq!(sources.uncounted(), None);
    let row = &sources.rows(1)[1];
    let named = "# counters\t1\tcycles opened\tinstructions none: errno 2\tperf_event_paranoid ";
    assert!(row.starts_with(named), "{row}");
    let mut block = sources.begin();
    block.frame([1., 2., 1.]);
    let block = block.end().drained();
    assert_eq!(
        block.counted,
        [Some([85_000_000, 1_000_000, 1_000_000]), None]
    );
    let cells = block.row("1\theavy\theld\tvulkan", 1);
    assert!(
        cells.contains("\tcycles 85000000,1000000,1000000\tinstructions -\t"),
        "{cells}"
    );
    // The seed: both refused where the instructions are, and the block holds no count.
    let dropped = Sources::of(System::default(), processor::counters(|_| Err(2)));
    assert_eq!(dropped.uncounted(), Some("errno 2"));
    assert_eq!(dropped.begin().end().drained().counted, [None, None]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A process's rows are a record's only once its attempt is accepted. An attempt discarded
/// for load or temperature prints what it had read as lines no reader takes for a row, and
/// the process taken again under the same number is judged as if it had been taken once.
/// Rows published as they were read leave two of each, and the judge finds the bar unread.
#[test]
fn seeded_discarded_attempt_s_rows_are_not_the_record_s_and_the_retake_is_judged() {
    let record = processor_record();
    let attempt = || {
        let mut attempt = Attempt::default();
        record.lines().for_each(|row| attempt.say(row.to_owned()));
        attempt
    };
    let mut printed = attempt().discarded("heavy at thermal status 2");
    assert_eq!(printed[0], "# discarded\theavy at thermal status 2");
    assert_eq!(printed.len(), record.lines().count() + 1);
    assert!(printed.iter().all(|row| row.starts_with("# discarded\t")));
    printed.extend(attempt().accepted());
    let printed = printed.join("\n");
    assert_eq!(judge::work(&printed), judge::work(&record));
    assert_eq!(judge::readings(&printed), judge::readings(&record));
    assert_eq!(processor::checked(&printed, 100).unwrap().len(), 4);
    // The attempt's rows of the frame bar as they were read, which end with no completion
    // row, and then the retake's.
    let again = ["frame\t", "# complete\t"];
    let again = record
        .lines()
        .filter(|row| !again.iter().any(|not| row.starts_with(not)));
    let twice = format!("{}\n{record}", again.collect::<Vec<_>>().join("\n"));
    assert_eq!(
        said(&twice),
        "process 1: 2,000-draw frame unread: a second cores row: # cores 1 allowed 0-7 capacity 230,230,230,230,230,230,854,1024 held to 7"
    );
    // A discarded held set once said why in a `held` row, before the retake's.
    let held = record
        .lines()
        .find(|row| row.starts_with("held\t"))
        .unwrap();
    let warm = format!("held\t1\theavy\tnot read: thermal status 2\n{held}");
    assert_eq!(
        said(&record.replacen(held, &warm, 1)),
        "process 1: 2,000-draw frame unread: a second held row for one set: held 1 heavy 1,1,1 1,1,1 1.11959,1.08728,1.15365"
    );
}

/// A reading's `# cores` row carries the evidence of the most capable core as the system
/// publishes it, and the judge reads the bar from each form it establishes and from no
/// other: every allowed core's capacity; a hybrid processor's two lists, the held core in
/// the performance list; a symmetric machine, with no such list and every allowed core
/// alike in greatest frequency, processor identity and cache sizes; or one allowed core,
/// which needs no ranking. Unread: an allowed core that names no capacity beside one that
/// does; a thread that may run on no performance core; one list read and not the other; a
/// virtual machine; cores that differ in any of the three, or give one of them no
/// reading; and a thread whose allowed cores could not be read.
#[test]
fn seeded_cores_rows_carry_the_evidence_the_judge_reads() {
    let record = processor_record();
    let system = |of: System| System {
        allowed: of.allowed.or(Some(Ok((0..8).collect()))),
        on: of.on.or(Some(7)),
        ..of
    };
    let none = || [Err("errno 13".into()), Err("errno 13".into())];
    // The row the reading prints of a system, and what the judge says of a record whose
    // sets were held to core 7 beside it.
    let judged = |of: System| {
        let sources = Sources::of(system(of), none());
        let [cores, _] = sources.rows(1);
        let cores = cores.strip_prefix("# cores\t1\tallowed ").unwrap();
        (
            cores.to_owned(),
            said(&record.replacen(CORES, &format!("# cores\t1\tallowed {cores}"), 1)),
        )
    };
    let read = said(&record);
    let read = |cores: &str| (cores.to_owned(), read.clone());
    let unread = |cores: &str, why: &str| {
        let why = format!("process 1: 2,000-draw frame unread: {why}");
        (cores.to_owned(), why)
    };
    let unranked = |why: &str| {
        let cores = format!("0-7\tnone: {why}\theld to 7");
        unread(
            &cores,
            &format!("nothing ranks the cores its thread may run on: {why}"),
        )
    };
    let phone = [230, 230, 230, 230, 230, 230, 854, 1024].map(Some).to_vec();
    let capacities = |of: Vec<Option<u32>>| System {
        capacities: of,
        on: Some(2),
        ..Default::default()
    };
    assert_eq!(
        judged(capacities(phone.clone())),
        read(CORES.strip_prefix("# cores\t1\tallowed ").unwrap())
    );
    // The last of equals.
    let mut equal = phone.clone();
    equal[6] = Some(1024);
    assert_eq!(
        judged(capacities(equal)),
        read("0-7\tcapacity 230,230,230,230,230,230,1024,1024\theld to 7")
    );
    // One allowed core names none: it may be the larger, whichever core the set was held to.
    let mut mixed = phone.clone();
    mixed[6] = None;
    assert_eq!(
        judged(capacities(mixed)),
        unread(
            "0-7\tcapacity 230,230,230,230,230,230,-,1024\theld to 7",
            "core 6 names no capacity where core 7 names 1024, and may be the larger"
        )
    );
    let two = System {
        allowed: Some(Ok(vec![0, 1])),
        capacities: vec![Some(512), None],
        on: Some(1),
        ..Default::default()
    };
    assert_eq!(two.ranked(), ("capacity 512,-".into(), Some(0)));
    // A hybrid processor: held to its last allowed performance core.
    let hybrid = |classes: [Class; 2]| System {
        classes,
        on: Some(1),
        ..Default::default()
    };
    let listed = |cores: std::ops::Range<usize>| Class::Listed(cores.collect());
    assert_eq!(
        judged(hybrid([listed(4..8), listed(0..4)])),
        read("0-7\tclasses core 4-7 atom 0-3\theld to 7")
    );
    // Held to core 3, the row says, where the record's sets were held to core 7.
    assert_eq!(
        judged(hybrid([listed(0..4), listed(4..8)])),
        unread(
            "0-7\tclasses core 0-3 atom 4-7\theld to 3",
            "its cores row says held to 3, where its held row names core 7"
        )
    );
    // A thread that may run on no performance core is held to the core it is on, which
    // its lists do not establish: the other list may hold cores of more than one kind.
    let confined = System {
        allowed: Some(Ok(vec![6, 7])),
        on: Some(7),
        ..hybrid([listed(0..6), listed(6..8)])
    };
    assert_eq!(
        judged(confined),
        unread(
            "6-7\tclasses core 0-5 atom 6-7\theld to 7",
            "held to core 7, which is not of the performance class, and no core its thread may run on is"
        )
    );
    // One list read and not the other, either way and for either cause, ranks nothing.
    let one = "one list of a hybrid processor's cores was read and not the other";
    for classes in [
        [listed(0..8), Class::Absent],
        [Class::Absent, listed(0..8)],
        [listed(0..8), Class::Unread],
        [Class::Unread, Class::Absent],
        [Class::Unread, Class::Unread],
    ] {
        let alike = System {
            classes: classes.clone(),
            ..symmetric([3_812_176; 8])
        };
        assert_eq!(judged(alike), unranked(one), "{classes:?}");
    }
    // A symmetric machine: any allowed core, and the thread is held where it is. The row
    // states what was compared.
    assert_eq!(
        judged(symmetric([3_812_176; 8])),
        read(
            "0-7\tsymmetric cpuinfo_max_freq 3812176 cpuinfo vendor_id=Vendor,cpu_family=6,model=17,stepping=1 cache 32K,32K,1024K,32768K on 0-7\theld to 7"
        )
    );
    // One greatest frequency on cores of two kinds, or of two cache sizes, is no symmetry.
    let mut differing = [3_812_176; 8];
    differing[3] = 2_100_000;
    assert_eq!(
        judged(symmetric(differing)),
        unranked("cores 0 and 3 differ in cpuinfo_max_freq")
    );
    let mut kinds = symmetric([3_812_176; 8]);
    kinds.identities[7] = Some("vendor_id=Vendor,cpu_family=6,model=160,stepping=1".into());
    assert_eq!(
        judged(kinds),
        unranked("cores 0 and 7 differ in processor identity")
    );
    let mut sizes = symmetric([3_812_176; 8]);
    sizes.caches[5] = Some("32K,32K,512K,32768K".into());
    assert_eq!(
        judged(sizes),
        unranked("cores 0 and 5 differ in cache sizes")
    );
    // A machine that publishes less than all three, or says it is a hypervisor's.
    let mut unnamed = symmetric([3_812_176; 8]);
    unnamed.identities[2] = None;
    assert_eq!(
        judged(unnamed),
        unranked("core 2 gives no processor identity")
    );
    let mut cacheless = symmetric([3_812_176; 8]);
    cacheless.caches = vec![];
    assert_eq!(judged(cacheless), unranked("core 0 gives no cache sizes"));
    assert_eq!(
        judged(System::default()),
        unranked("core 0 gives no cpuinfo_max_freq")
    );
    let guest = System {
        guest: true,
        ..symmetric([3_812_176; 8])
    };
    assert_eq!(
        judged(guest),
        unranked("a virtual machine, by the hypervisor flag of /proc/cpuinfo")
    );
    // One allowed core needs no ranking, whatever the system says of its cores.
    let single = System {
        allowed: Some(Ok(vec![7])),
        ..hybrid([listed(0..6), listed(6..8)])
    };
    assert_eq!(judged(single), read("7\tsingle\theld to 7"));
    // The allowed cores unread: the error is kept, no set is held, and the bar is unread.
    let unknown = System {
        allowed: Some(Err("errno 22".into())),
        ..capacities(phone)
    };
    let sources = Sources::of(unknown.clone(), none());
    assert_eq!(
        sources.hold().err().unwrap(),
        "its allowed cores were not read: errno 22"
    );
    assert_eq!(
        judged(unknown),
        unread(
            "none: errno 22\tnone: its allowed cores were not read\theld to -",
            "the cores its thread may run on were not read: errno 22"
        )
    );
}

/// Eight cores that give one greatest frequency each, one processor identity and one list
/// of cache sizes, and no list of classes.
fn symmetric(greatest: [u64; 8]) -> System {
    let identity = "vendor_id=Vendor,cpu_family=6,model=17,stepping=1";
    System {
        greatest: greatest.map(Some).to_vec(),
        identities: vec![Some(identity.into()); 8],
        caches: vec![Some("32K,32K,1024K,32768K".into()); 8],
        ..Default::default()
    }
}

/// A core's processor identity is the fields of its part of `/proc/cpuinfo` that name its
/// kind, and a `hypervisor` among any core's flags says the cores are a guest's. Two cores
/// of one part and one of another, as a phone names them, and a guest's core as a
/// desktop names it.
#[test]
fn a_core_s_identity_is_read_from_its_part_of_cpuinfo() {
    let part = |core: usize, part: &str| {
        format!(
            "processor\t: {core}\nBogoMIPS\t: 38.40\nFeatures\t: fp asimd\nCPU implementer\t: 0x51\nCPU architecture: 8\nCPU variant\t: 0xd\nCPU part\t: {part}\nCPU revision\t: 14\n"
        )
    };
    let phone = [part(0, "0x805"), part(1, "0x805"), part(7, "0x804")].join("\n");
    let small =
        "CPU_implementer=0x51,CPU_architecture=8,CPU_variant=0xd,CPU_part=0x805,CPU_revision=14";
    let (each, guest) = processor::identities(&format!("{phone}\nHardware\t: a phone\n"));
    assert_eq!(
        each,
        [
            (0, small.to_owned()),
            (1, small.to_owned()),
            (7, small.replace("0x805", "0x804"))
        ]
    );
    assert!(!guest);
    let desktop = "processor\t: 0\nvendor_id\t: Vendor\ncpu family\t: 6\nmodel\t\t: 17\nmodel name\t: A 48-Core Processor\nstepping\t: 1\ncpu MHz\t\t: 3812.176\nflags\t\t: fpu vme hypervisor lm\n";
    let (each, guest) = processor::identities(desktop);
    let named = "vendor_id=Vendor,cpu_family=6,model=17,stepping=1";
    assert_eq!(each, [(0, named.to_owned())]);
    assert!(guest);
    assert_eq!(processor::identities("").0, []);
}

/// The `# sampling` row gives what one sampling costs a frame's count from blocks that took
/// it sixteen times more each frame: here 500 cycles of a frame's 110,063. Blocks that
/// were not counted whole give no cost.
#[test]
fn the_sampling_row_is_the_difference_of_its_blocks_medians() {
    let counted = |cycles: u64| Some([cycles, 7_000_000, 7_000_000]);
    let plain = [11_006_300, 11_006_100, 11_009_000].map(counted);
    let more = [11_806_300, 11_806_100, 11_900_000].map(counted);
    let row = processor::sampling_row("1\tsteady\tvulkan", [&plain, &more], (16, 100), 812.34);
    assert_eq!(
        row,
        "# sampling\t1\tsteady\tvulkan\t16 more a frame\t500.0 cycles a sampling\t110063.0 cycles a frame\t0.004543 of the frame\t812.3 ns of processor time a sampling"
    );
    let mut short = more;
    short[1] = Some([11_806_100, 6_999_999, 7_000_000]);
    let none = "# sampling\t1\tsteady\tvulkan\t16 more a frame\tnone: a block was not counted whole\t812.3 ns of processor time a sampling";
    for more in [&short[..], &[None][..], &[][..]] {
        let row = processor::sampling_row("1\tsteady\tvulkan", [&plain, more], (16, 100), 812.34);
        assert_eq!(row, none);
    }
}
