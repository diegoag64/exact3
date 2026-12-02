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
/// each kind that is the same every frame, and its count.
fn calls_a_frame(draws: u64, profile: &Profile) -> Vec<(Call, u64)> {
    use Call::*;
    let fences = u64::from(profile.completion == Path::Legacy);
    let made = [Allocate, BeginBuffer, BeginPass, Viewport, Scissor];
    let bound = [BindPipeline, BindSets, EndPass, EndBuffer, Submit];
    let none = [Clear, Copy, BlendConstants, BindIndex, DrawIndexed];
    let never = [DrawIndirect, Acquire, Present];
    let once = made.into_iter().chain(bound).map(|call| (call, 1));
    let unmade = none.into_iter().chain(never).map(|call| (call, 0));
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
    // double withholds the answer; a frame waits for the oldest at most once, and frees a
    // buffer for each frame that finished, which is all but those in flight.
    if (!late && made(Call::Status) < frames) || made(Call::Wait) > frames {
        return Err(format!(
            "{} completion reads and {} waits in {frames} frames",
            made(Call::Status),
            made(Call::Wait)
        ));
    }
    if made(Call::Free).abs_diff(frames) > 3 {
        return Err(format!(
            "{} buffers freed in {frames} frames",
            made(Call::Free)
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
    let (times, sums) = split(&mut d, &work, frames, &mut serial);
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
    assert!(
        reason.contains("vkAllocateCommandBuffers: 160 calls in 80 frames"),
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
    eprintln!(
        "frame\t{}\t{draws} draws\t{}\t{profile:?}",
        process + 1,
        d.name()
    );
    let before = load();
    // One block of a kind and the wait that drains it: this executor with its record off
    // and on, and the reference.
    let mut block = |kind: usize, frames: u64, serial: &mut u64| {
        let (times, sums) = match kind {
            0 => (blocks::block(&mut d, &work, frames, serial), None),
            1 => {
                let (times, sums) = split(&mut d, &work, frames, serial);
                (times, Some(sums))
            }
            _ => (blocks::block(&mut reference, &work, frames, serial), None),
        };
        let start = Instant::now();
        if kind == 2 {
            blocks::drain(&mut reference, serial);
        } else {
            blocks::drain(&mut d, serial);
        }
        (times, sums, start.elapsed().as_secs_f64() * 1000.)
    };
    for kind in 0..3 {
        block(kind, 200, &mut serial);
    }
    let mut times = [vec![], vec![], vec![]];
    let mut drains = [vec![], vec![], vec![]];
    let mut records = vec![];
    for round in 0..ROUNDS {
        for turn in 0..3 {
            let kind = (round + process + turn) % 3;
            let (read, sums, drain) = block(kind, FRAMES, &mut serial);
            times[kind].push(read);
            drains[kind].push(drain);
            if let Some(sums) = sums {
                held(&sums, read, (FRAMES, u64::from(draws)), &profile, late).unwrap();
                records.push(sums);
            }
        }
    }
    let after = load();
    let columns = |rows: &[[f64; 3]]| {
        let column = |c: usize| triple(blocks::spread(rows.iter().map(|r| r[c])));
        format!("{}\t{}\t{}", column(0), column(1), column(2))
    };
    let micros = |nanos: u64| nanos as f64 / (1000 * FRAMES) as f64;
    // Each record's phases summed, as a frame's CPU, elapsed and waiting microseconds.
    let summed: Vec<[f64; 3]> = records
        .iter()
        .map(|sums| {
            let sum = |clock: usize| micros(sums.phases.iter().map(|p| p[clock]).sum());
            [sum(0), sum(1), sum(1) - sum(0)]
        })
        .collect();
    let names = ["unsplit", "split", "phases", "reference"];
    for (name, rows) in names
        .into_iter()
        .zip([&times[0], &times[1], &summed, &times[2]])
    {
        eprintln!("time\t{name}\t{}", columns(rows));
    }
    let median = |rows: &[[f64; 3]], c: usize| blocks::spread(rows.iter().map(|r| r[c]))[0];
    eprintln!(
        "cost\tsplit over unsplit\t{:.4}\t{:.4}",
        median(&times[1], 0) / median(&times[0], 0),
        median(&times[1], 1) / median(&times[0], 1)
    );
    let over = |c: usize| {
        triple(blocks::spread(
            summed.iter().zip(&times[1]).map(|(s, t)| s[c] / t[c]),
        ))
    };
    eprintln!("cost\tphases over split\t{}\t{}", over(0), over(1));
    for (name, drain) in ["unsplit", "split", "reference"].into_iter().zip(&drains) {
        let spread = blocks::spread(drain.iter().copied());
        eprintln!("drain\t{name}\t{} ms", triple(spread));
    }
    for phase in Phase::ALL {
        let rows: Vec<[f64; 3]> = records
            .iter()
            .map(|sums| sums.phases[phase as usize].map(micros))
            .map(|[cpu, wall]| [cpu, wall, wall - cpu])
            .collect();
        eprintln!("phase\t{}\t{}", phase.name(), columns(&rows));
    }
    let empty = bracket();
    let mut inside = 0.;
    for call in Call::ALL {
        let made: u64 = records.iter().map(|sums| sums.calls[call as usize]).sum();
        if made == 0 {
            continue;
        }
        let each = records
            .iter()
            .map(|sums| sums.calls[call as usize] as f64 / FRAMES as f64);
        let [timed, nanos] = [0, 1].map(|part| {
            let parts = records.iter().map(|sums| sums.timed[call as usize][part]);
            parts.sum::<u64>()
        });
        // What one call took, less the empty bracket, and all of a frame's at that.
        let one = (nanos as f64 / timed.max(1) as f64 - empty).max(0.);
        let frame = one * made as f64 / (records.len() as u64 * FRAMES * 1000) as f64;
        let phase = call.phase();
        if phase == Some(Phase::Commands) {
            inside += frame;
        }
        eprintln!(
            "native\t{}\t{}\t{}\t{timed}\t{one:.1}\t{frame:.3}",
            call.name(&profile),
            phase.map_or("-", Phase::name),
            triple(blocks::spread(each))
        );
    }
    let commands = blocks::spread(
        records
            .iter()
            .map(|sums| micros(sums.phases[Phase::Commands as usize][1])),
    );
    eprintln!(
        "inside\t{}\t{inside:.3} native\t{:.3} the executor's own",
        Phase::Commands.name(),
        commands[0] - inside
    );
    let [cpu, elapsed] = lap();
    eprintln!(
        "bracket\t{empty:.1} ns\tlap\t{cpu:.1} ns CPU\t{elapsed:.1} ns\tload\t{before}\t{after}"
    );
    drop(reference);
    assert_clean(d, "frame reading");
}

const _: () = assert!(PHASES == 15 && CALLS == 25);
