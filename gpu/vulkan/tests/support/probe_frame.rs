//! The frame reading: where the time of the frame rows' 2,000-draw frame goes on this
//! executor, over the blocks the record reads (`gpu/measurements/frame_blocks.rs`: 200
//! frames discarded, then 24 rounds of drained 100-frame blocks on one thread).
//! `EXACT_VULKAN_FRAME=<draws>[,<process>]` names the frame and which of a sitting's
//! processes this is; unset, nothing is timed. A round is three blocks, in an order that
//! turns with the round and the process: this executor with its record off, this executor
//! with it on (`laps.rs`), and the reference. The device is restricted by
//! `EXACT_VULKAN_PROFILE` as in every test, so a restricted profile's path is read on any
//! driver, though its times are that driver's.
//!
//! It prints tab-separated rows, each time a median, least and most over the blocks in
//! microseconds a frame: `time` rows for the frame with the record off and on, for the
//! phases summed and for the reference (CPU, elapsed, and elapsed less CPU); `cost` rows,
//! which are what the record costs; a `drain` row for the wait after each kind of block,
//! which is outside every frame's time; a `phase` row for each phase; a `native` row for
//! each kind of native call a frame made (its phase, calls a frame, the calls timed, the
//! nanoseconds one took less the empty bracket, and microseconds a frame); and an `inside`
//! row, which sets the native calls of the pass's commands beside the phase that holds them.
//!
//! This is a test executable's executor: every seam a test can deal a result through is
//! compiled in, which the product's is not, so its frame is read beside the frame rows'.
use super::*;
use crate::laps::{CALLS, Call, Fault, Laps, PHASES, Phase, STRIDE, Sums};
use exact_gpu_ring_fixture::case;

mod ffi {
    pub fn thread_cpu_ns() -> u64 {
        crate::laps::cpu_ns()
    }
}
#[allow(dead_code)]
#[path = "../../../measurements/frame_blocks.rs"]
mod blocks;
#[allow(dead_code)]
#[path = "processor.rs"]
mod processor;

/// The record's rounds, and the frames of a block.
const ROUNDS: usize = 24;
const FRAMES: u64 = 100;

/// Makes the scene's resources on this executor from its baked shader, as the frame rows do.
fn scene(d: &mut VulkanDevice, serial: &mut u64) {
    let shaders = baked();
    let setup = rewrite(&case(1, 15, 0), &shaders);
    let keys: Vec<_> = setup
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::CreateBakedShaderModule(_, key, _) => Some(*key),
            _ => None,
        })
        .collect();
    let used = shaders
        .into_iter()
        .filter(|(_, s)| keys.contains(&s.reflection.key));
    d.register(used.map(|(_, s)| s).collect()).unwrap();
    blocks::block(d, &setup, 1, serial);
}

/// A block of frames with the device's record on, and what the record held.
fn split(d: &mut VulkanDevice, work: &Frame, frames: u64, serial: &mut u64) -> ([f64; 3], Sums) {
    d.cx.laps.start();
    let times = blocks::block(d, work, frames, serial);
    (times, d.cx.laps.stop())
}

/// The native calls one frame of `draws` draws makes on a profile, whatever the driver:
/// each kind that is the same every frame, and its count. The plain queue records into
/// buffers of its one pool, so it makes, resets and destroys no pool and frees no buffer.
fn calls_a_frame(draws: u64, profile: &Profile) -> Vec<(Call, u64)> {
    use Call::*;
    let fences = u64::from(profile.completion == Path::Legacy);
    let made = [BeginBuffer, BeginPass, Viewport, Scissor];
    let bound = [BindPipeline, BindSets, EndPass, EndBuffer, Submit];
    let none = [Clear, Copy, BlendConstants, BindIndex, DrawIndexed];
    let never = [DrawIndirect, Acquire, Present];
    let pooled = [CreatePool, ResetPool, Free, DestroyPool];
    let once = made.into_iter().chain(bound).map(|call| (call, 1));
    let unmade = none
        .into_iter()
        .chain(never)
        .chain(pooled)
        .map(|call| (call, 0));
    once.chain(unmade)
        .chain([(BindVertex, 2), (Draw, draws), (ResetFences, fences)])
        .collect()
}

/// Holds one block's record to the frames it read: every native call counted under its
/// kind, the phases together the frame's time and no more, and each timed call inside the
/// phase its kind is made in.
fn held(
    sums: &Sums,
    times: [f64; 3],
    (frames, draws): (u64, u64),
    p: &Profile,
    late: bool,
) -> Result<(), String> {
    if sums.frames != frames {
        return Err(format!("{} frames marked of {frames}", sums.frames));
    }
    // A frame begins one buffer: a recycled one, reset, or a new one while the queue holds
    // fewer than it can use, which are three in flight and the one recording.
    let (allocated, reset) = (
        sums.calls[Call::Allocate as usize],
        sums.calls[Call::ResetBuffer as usize],
    );
    if allocated + reset != frames || allocated > 4 {
        return Err(format!(
            "command buffers: {allocated} allocated and {reset} reset in {frames} frames, \
             not one a frame and at most four allocated"
        ));
    }
    for (call, each) in calls_a_frame(draws, p) {
        let made = sums.calls[call as usize];
        if made != each * frames {
            let name = call.name(p);
            return Err(format!(
                "{name}: {made} calls in {frames} frames, not {each} a frame"
            ));
        }
    }
    let made = |call: Call| sums.calls[call as usize];
    // A frame's poll reads the completion of the frame it submitted, unless the test's
    // double withholds the answer; a frame waits for the oldest at most once.
    if (!late && made(Call::Status) < frames) || made(Call::Wait) > frames {
        return Err(format!(
            "{} completion reads and {} waits in {frames} frames",
            made(Call::Status),
            made(Call::Wait)
        ));
    }
    for (clock, name) in ["CPU", "elapsed"].into_iter().enumerate() {
        let sum: u64 = sums.phases.iter().map(|phase| phase[clock]).sum();
        let whole = times[clock] * 1000. * frames as f64;
        if sum as f64 > whole + 1. || (sum as f64) < 0.95 * whole {
            return Err(format!(
                "the phases' {name} time is {sum} ns of the frames' {whole:.0}"
            ));
        }
    }
    for call in Call::ALL {
        let [timed, nanos] = sums.timed[call as usize];
        if timed != made(call) / STRIDE {
            return Err(format!("{}: {timed} calls timed", call.name(p)));
        }
        if let Some(phase) = call.phase()
            && nanos > sums.phases[phase as usize][1]
        {
            return Err(format!(
                "{}: {nanos} ns timed outside its phase ({})",
                call.name(p),
                phase.name()
            ));
        }
    }
    Ok(())
}

/// A short block of the 2,000-draw frame on a device of its own, held to `held`: under a
/// seed of the record, a seed of the executor, or neither. With `waited` the device reads
/// each frame's completion late, so that every frame waits for the oldest on any driver.
fn checked(fault: Fault, seed: crate::trace::Seed, waited: bool) -> Result<(), String> {
    checked_as(fault, seed, waited, |_| {})
}

/// `checked`, with the block's record changed before it is held.
fn checked_as(
    fault: Fault,
    seed: crate::trace::Seed,
    waited: bool,
    change: impl FnOnce(&mut Sums),
) -> Result<(), String> {
    let (frames, draws) = (80, 2000);
    let mut d = native(Capabilities::default());
    let mut serial = 0;
    scene(&mut d, &mut serial);
    let work = case(1, 16, draws as u32);
    blocks::block(&mut d, &work, 8, &mut serial);
    d.cx.trace.borrow_mut().seed = seed;
    if waited {
        d.cx.trace.borrow_mut().late.delay = crate::trace::Delay::Fixed(64);
    }
    d.cx.laps.fault.set(fault);
    let (times, mut sums) = split(&mut d, &work, frames, &mut serial);
    change(&mut sums);
    if waited && sums.calls[Call::Wait as usize] < frames - 3 {
        return Err("a frame did not wait for the oldest of three".into());
    }
    let late = waited || d.cx.trace.borrow().late.delays();
    held(&sums, times, (frames, draws), &d.profile(), late)
}

#[test]
fn the_phases_hold_the_frame_s_time_and_its_native_calls() {
    use crate::trace::Seed;
    checked(Fault::None, Seed::None, false).unwrap();
    checked(Fault::None, Seed::None, true).unwrap();
}

/// A record that leaves a kind of call out is refused by that kind's count.
#[test]
fn seeded_uncounted_draws_are_refused_by_the_call_counts() {
    let refused = checked(Fault::Uncounted(Call::Draw), Default::default(), false);
    let reason = refused.unwrap_err();
    assert!(
        reason.contains("vkCmdDraw: 0 calls in 80 frames"),
        "{reason}"
    );
}

/// An executor that submits a second command buffer for each frame is refused by the
/// counts of a frame's buffer and submission.
#[test]
fn seeded_second_submission_is_refused_by_the_call_counts() {
    let seed = crate::trace::Seed::ExtraSubmit;
    let reason = checked(Fault::None, seed, false).unwrap_err();
    // Timing decides how many of the second buffers are new; each frame begins two.
    let begun: Option<u64> = reason
        .strip_prefix("command buffers: ")
        .and_then(|rest| rest.split_once(" reset in 80 frames"))
        .and_then(|(counts, _)| counts.split_once(" allocated and "))
        .and_then(|(made, reset)| Some(made.parse::<u64>().ok()? + reset.parse::<u64>().ok()?));
    assert_eq!(begun, Some(160), "{reason}");
}

/// A record of a pool made, reset or destroyed, or a buffer freed, each frame is refused
/// by that kind's count, and one of a frame that allocates past the queue's four buffers
/// by the buffers' count.
#[test]
fn seeded_pool_calls_and_extra_allocations_are_refused_by_the_call_counts() {
    use Call::*;
    let pooled = [
        (CreatePool, "vkCreateCommandPool"),
        (ResetPool, "vkResetCommandPool"),
        (Free, "vkFreeCommandBuffers"),
        (DestroyPool, "vkDestroyCommandPool"),
    ];
    for (call, name) in pooled {
        let made = |sums: &mut Sums| sums.calls[call as usize] += 80;
        let reason = checked_as(Fault::None, Default::default(), false, made).unwrap_err();
        assert!(
            reason.contains(&format!("{name}: 80 calls in 80 frames, not 0 a frame")),
            "{reason}"
        );
    }
    // Set, not shifted: timing decides whether the window already allocated a buffer.
    let allocated = |sums: &mut Sums| {
        sums.calls[Allocate as usize] = 5;
        sums.calls[ResetBuffer as usize] = 75;
    };
    let reason = checked_as(Fault::None, Default::default(), false, allocated).unwrap_err();
    assert!(
        reason.contains("command buffers: 5 allocated and 75 reset in 80 frames"),
        "{reason}"
    );
}

/// A record that takes no lap after the wait gives the wait's time to the phase after it,
/// and is refused by the timed waits, which are then outside their phase.
#[test]
fn seeded_lap_not_taken_after_the_wait_is_refused_by_the_timed_waits() {
    let refused = checked(Fault::Skipped(Phase::Wait), Default::default(), true);
    let reason = refused.unwrap_err();
    assert!(
        reason.contains("ns timed outside its phase (wait for the oldest"),
        "{reason}"
    );
}

/// A record that gives a phase's time to no phase is refused by the phases' sum.
#[test]
fn seeded_phase_given_no_time_is_refused_by_the_sum() {
    let refused = checked(Fault::Lost(Phase::Commands), Default::default(), false);
    let reason = refused.unwrap_err();
    assert!(reason.contains("the phases' CPU time is"), "{reason}");
}

fn triple(values: [f64; 3]) -> String {
    values.map(|v| format!("{v:.3}")).join(",")
}

fn load() -> String {
    let text = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let fields: Vec<_> = text.split_whitespace().take(3).collect();
    fields.join(",")
}

/// The elapsed nanoseconds a timed call reads with nothing inside it: what the record's two
/// readings of the clock cost between them, which is taken out of every timed call.
fn bracket() -> f64 {
    let spare = Laps::default();
    spare.start();
    for _ in 0..STRIDE * 4096 {
        drop(spare.native(Call::Draw));
    }
    let [timed, nanos] = spare.stop().timed[Call::Draw as usize];
    nanos as f64 / timed as f64
}

/// The CPU and elapsed nanoseconds one lap costs the phase after it: its own two readings.
fn lap() -> [f64; 2] {
    let spare = Laps::default();
    spare.start();
    spare.mark();
    let laps = 4096;
    for _ in 0..laps {
        spare.lap(Phase::Check);
    }
    spare.stop().phases[Phase::Check as usize].map(|nanos| nanos as f64 / laps as f64)
}

#[test]
fn probe_frame_phases() {
    let Some(asked) = std::env::var("EXACT_VULKAN_FRAME")
        .ok()
        .filter(|t| !t.is_empty())
    else {
        eprintln!("EXACT_VULKAN_FRAME names no frame; nothing timed");
        return;
    };
    let (draws, process) = asked.split_once(',').unwrap_or((&asked, "0"));
    let usage = "EXACT_VULKAN_FRAME=<draws>[,<process>]";
    let (draws, process): (u32, usize) =
        (draws.parse().expect(usage), process.parse().expect(usage));
    read((draws, process), ROUNDS, FRAMES, sources());
}

/// What this reading reads its blocks from. A test executable holds no call outside the
/// executor's own, so it opens no counter.
fn sources() -> processor::Sources {
    let unopened = || Err("unopened by this reading".to_owned());
    processor::Sources::new([unopened(), unopened()])
}

/// What a set of rounds read: each kind's times, drains and blocks, and each record.
struct Rounds {
    times: [Vec<[f64; 3]>; 3],
    drains: [Vec<f64>; 3],
    records: Vec<Sums>,
    blocks: [Vec<processor::Block>; 3],
}

/// The frame reading of one process: `rounds` rounds of blocks of `frames` frames, and
/// then, with the thread held to its most capable core, the same rounds again; where the
/// thread is not held, a row that says why in their place. It prints each row and returns
/// them.
///
/// A block is read one frame at a time, each by the frame rows' own timed code, and what
/// the processor was doing through it is read between two frames and at its two ends
/// (`processor.rs`): a `# block` row for each block and a `# processor` row for each kind
/// of block. The held rounds print their `time`, `drain` and `phase` rows under `held`.
fn read(
    (draws, process): (u32, usize),
    rounds: usize,
    frames: u64,
    sources: processor::Sources,
) -> Vec<String> {
    let mut rows = vec![];
    let mut say = |row: String| {
        eprintln!("{row}");
        rows.push(row);
    };
    let mut d = native(Capabilities::default());
    d.cx.laps.product.set(true);
    let mut reference = oracle(Capabilities::default());
    same_adapter(&d, &reference);
    let mut serial = 0;
    blocks::block(&mut reference, &case(1, 15, 0), 1, &mut serial);
    scene(&mut d, &mut serial);
    let work = case(1, 16, draws);
    let profile = d.profile();
    let late = d.cx.trace.borrow().late.delays();
    say(format!(
        "frame\t{}\t{draws} draws\t{}\t{profile:?}",
        process + 1,
        d.name()
    ));
    sources.rows(process + 1).into_iter().for_each(&mut say);
    let before = load();
    // One block of a kind and the wait that drains it: this executor with its record off
    // and on, and the reference.
    let mut block = |kind: usize, frames: u64, serial: &mut u64| {
        if kind == 1 {
            d.cx.laps.start();
        }
        let mut block = sources.begin();
        for _ in 0..frames {
            block.frame(match kind {
                2 => blocks::block(&mut reference, &work, 1, serial),
                _ => blocks::block(&mut d, &work, 1, serial),
            });
        }
        let ended = block.end();
        let sums = (kind == 1).then(|| d.cx.laps.stop());
        let start = Instant::now();
        if kind == 2 {
            blocks::drain(&mut reference, serial);
        } else {
            blocks::drain(&mut d, serial);
        }
        let drain = start.elapsed().as_secs_f64() * 1000.;
        (ended.drained(), sums, drain)
    };
    let mut set = |serial: &mut u64| {
        for kind in 0..3 {
            block(kind, 2 * frames, serial);
        }
        let mut read = Rounds {
            times: [vec![], vec![], vec![]],
            drains: [vec![], vec![], vec![]],
            records: vec![],
            blocks: [vec![], vec![], vec![]],
        };
        for round in 0..rounds {
            for turn in 0..3 {
                let kind = (round + process + turn) % 3;
                let (block, sums, drain) = block(kind, frames, serial);
                read.times[kind].push(block.times);
                read.drains[kind].push(drain);
                if let Some(sums) = sums {
                    held(
                        &sums,
                        block.times,
                        (frames, u64::from(draws)),
                        &profile,
                        late,
                    )
                    .unwrap();
                    read.records.push(sums);
                }
                read.blocks[kind].push(block);
            }
        }
        read
    };
    let Rounds {
        times,
        drains,
        records,
        blocks: free,
    } = set(&mut serial);
    let after = load();
    let columns = |rows: &[[f64; 3]]| {
        let column = |c: usize| triple(blocks::spread(rows.iter().map(|r| r[c])));
        format!("{}\t{}\t{}", column(0), column(1), column(2))
    };
    let micros = |nanos: u64| nanos as f64 / (1000 * frames) as f64;
    // Each record's phases summed, as a frame's CPU, elapsed and waiting microseconds.
    let sums = |records: &[Sums]| -> Vec<[f64; 3]> {
        let summed = records.iter().map(|sums| {
            let sum = |clock: usize| micros(sums.phases.iter().map(|p| p[clock]).sum());
            [sum(0), sum(1), sum(1) - sum(0)]
        });
        summed.collect()
    };
    let summed = sums(&records);
    let names = ["unsplit", "split", "phases", "reference"];
    let time_rows = |held: &str, times: &[Vec<[f64; 3]>; 3], summed: &Vec<[f64; 3]>| {
        let of = [&times[0], &times[1], summed, &times[2]];
        let rows = names.into_iter().zip(of);
        rows.map(|(name, rows)| format!("{held}time\t{name}\t{}", columns(rows)))
            .collect::<Vec<_>>()
    };
    time_rows("", &times, &summed)
        .into_iter()
        .for_each(&mut say);
    let median = |rows: &[[f64; 3]], c: usize| blocks::spread(rows.iter().map(|r| r[c]))[0];
    say(format!(
        "cost\tsplit over unsplit\t{:.4}\t{:.4}",
        median(&times[1], 0) / median(&times[0], 0),
        median(&times[1], 1) / median(&times[0], 1)
    ));
    let over = |c: usize| {
        triple(blocks::spread(
            summed.iter().zip(&times[1]).map(|(s, t)| s[c] / t[c]),
        ))
    };
    say(format!("cost\tphases over split\t{}\t{}", over(0), over(1)));
    let drain_rows = |held: &str, drains: &[Vec<f64>; 3]| {
        let rows = ["unsplit", "split", "reference"].into_iter().zip(drains);
        rows.map(|(name, drain)| {
            let spread = blocks::spread(drain.iter().copied());
            format!("{held}drain\t{name}\t{} ms", triple(spread))
        })
        .collect::<Vec<_>>()
    };
    drain_rows("", &drains).into_iter().for_each(&mut say);
    let phase_rows = |held: &str, records: &[Sums]| {
        let row = |phase: Phase| {
            let rows: Vec<[f64; 3]> = records
                .iter()
                .map(|sums| sums.phases[phase as usize].map(micros))
                .map(|[cpu, wall]| [cpu, wall, wall - cpu])
                .collect();
            format!("{held}phase\t{}\t{}", phase.name(), columns(&rows))
        };
        Phase::ALL.map(row)
    };
    phase_rows("", &records).into_iter().for_each(&mut say);
    let empty = bracket();
    let mut inside = 0.;
    for call in Call::ALL {
        let made: u64 = records.iter().map(|sums| sums.calls[call as usize]).sum();
        if made == 0 {
            continue;
        }
        let each = records
            .iter()
            .map(|sums| sums.calls[call as usize] as f64 / frames as f64);
        let [timed, nanos] = [0, 1].map(|part| {
            let parts = records.iter().map(|sums| sums.timed[call as usize][part]);
            parts.sum::<u64>()
        });
        // What one call took, less the empty bracket, and all of a frame's at that.
        let one = (nanos as f64 / timed.max(1) as f64 - empty).max(0.);
        let frame = one * made as f64 / (records.len() as u64 * frames * 1000) as f64;
        let phase = call.phase();
        if phase == Some(Phase::Commands) {
            inside += frame;
        }
        say(format!(
            "native\t{}\t{}\t{}\t{timed}\t{one:.1}\t{frame:.3}",
            call.name(&profile),
            phase.map_or("-", Phase::name),
            triple(blocks::spread(each))
        ));
    }
    let commands = blocks::spread(
        records
            .iter()
            .map(|sums| micros(sums.phases[Phase::Commands as usize][1])),
    );
    say(format!(
        "inside\t{}\t{inside:.3} native\t{:.3} the executor's own",
        Phase::Commands.name(),
        commands[0] - inside
    ));
    let [cpu, elapsed] = lap();
    say(format!(
        "bracket\t{empty:.1} ns\tlap\t{cpu:.1} ns CPU\t{elapsed:.1} ns\tload\t{before}\t{after}"
    ));
    let processor_rows = |set: &str, read: &[Vec<processor::Block>; 3]| {
        let mut rows = vec![];
        for (name, blocks) in ["unsplit", "split", "reference"].into_iter().zip(read) {
            let of = format!("{}\t{draws} draws\t{set}\t{name}", process + 1);
            let each = blocks.iter().enumerate();
            rows.extend(each.map(|(n, block)| block.row(&of, n + 1)));
            rows.push(processor::summary(&of, blocks));
        }
        rows
    };
    processor_rows("free", &free).into_iter().for_each(&mut say);
    // The same rounds again, the thread held to its most capable core.
    match sources.hold() {
        Ok(_held) => {
            let held = set(&mut serial);
            let summed = sums(&held.records);
            let rows = time_rows("held ", &held.times, &summed).into_iter();
            let rows = rows.chain(drain_rows("held ", &held.drains));
            let rows = rows.chain(phase_rows("held ", &held.records));
            rows.chain(processor_rows("held", &held.blocks))
                .for_each(&mut say);
        }
        Err(why) => say(format!("# frame held\t{}\tnot read: {why}", process + 1)),
    }
    drop(reference);
    assert_clean(d, "frame reading");
    rows
}

/// The sets of a reading's rows, read back whole (`processor::checked`): each kind of
/// block and its count, free and then held.
fn sets_of(rows: &[String], frames: u32) -> [Vec<(String, usize)>; 2] {
    let sets = processor::checked(&rows.join("\n"), frames).unwrap();
    [false, true].map(|held| {
        let of = sets.iter().filter(|set| set.held == held);
        of.map(|set| (set.executor.clone(), set.blocks.len()))
            .collect()
    })
}

/// On any driver the reading's rows of what the processor was doing are read back whole
/// (`processor::checked`): each block is held to its frames and its cores, each
/// `# processor` row and each `time` row to its blocks, and a held block to the one core
/// its process named. A host that will not hold the thread says so in one row, and the
/// reading holds no held set. Two rounds of ten frames, which is no reading.
#[test]
fn the_frame_reading_s_processor_rows_are_read_back_and_a_held_block_stays_on_its_core() {
    let (rounds, frames) = (2, 10);
    let rows = read((2000, 0), rounds, u64::from(frames), sources());
    let each = ["unsplit", "split", "reference"].map(|kind| (kind.to_owned(), rounds));
    let [free, held] = sets_of(&rows, frames);
    assert_eq!(free, each);
    let said = |row: &str| rows.iter().filter(|r| r.starts_with(row)).count();
    assert_eq!(said("time\t"), 4);
    assert_eq!(
        said("# counters\t1\tcycles none: unopened by this reading\t"),
        1
    );
    if said("# frame held\t1\tnot read: ") == 1 {
        assert_eq!((held, said("held time\t")), (vec![], 0));
        return;
    }
    assert_eq!((held, said("held time\t")), (each.to_vec(), 4));
    let read = processor::checked(&rows.join("\n"), frames).unwrap();
    let held: Vec<_> = read.iter().filter(|set| set.held).collect();
    let core = held[0].blocks[0].ends[0].expect("the thread's core");
    for block in held.iter().flat_map(|set| &set.blocks) {
        assert_eq!(block.cores, [(core, frames)]);
    }
}

/// A reading whose thread's allowed cores could not be read holds no set: it says so in
/// its `# cores` row, with the error, and in a row in place of the held rounds, and its
/// free rounds are read as on any host.
#[test]
fn seeded_reading_whose_allowed_cores_are_unread_holds_no_set_and_says_why() {
    let (rounds, frames) = (1, 10);
    let unopened = || Err("unopened by this reading".to_owned());
    let system = processor::System {
        allowed: Some(Err("errno 22".into())),
        ..processor::System::read()
    };
    let sources = processor::Sources::of(system, [unopened(), unopened()]);
    let rows = read((2000, 0), rounds, u64::from(frames), sources);
    let cores =
        "# cores\t1\tallowed none: errno 22\tnone: its allowed cores were not read\theld to -";
    assert!(rows.iter().any(|row| row == cores), "{rows:?}");
    let unheld = "# frame held\t1\tnot read: its allowed cores were not read: errno 22";
    assert_eq!(rows.last().map(String::as_str), Some(unheld));
    let [free, held] = sets_of(&rows, frames);
    assert_eq!(free.len(), 3);
    assert_eq!(held, []);
    assert!(!rows.iter().any(|row| row.starts_with("held ")));
}

const _: () = assert!(PHASES == 15 && CALLS == 29);
