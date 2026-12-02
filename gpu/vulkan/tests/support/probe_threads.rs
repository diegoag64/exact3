//! Where a probe's native pipeline calls run (`EXACT_VULKAN_PROBE_THREADS`), what each call
//! prints of its thread and processor, and the check that a setting changes nothing else.
//!
//! A `call` row is one native pipeline call, tab-separated: the reading, the call's place in
//! the order they returned, its milliseconds, its thread (`caller` asked for the pipeline,
//! `t1` on are compile threads in the order they first returned), `first` or `again` as the
//! thread had made no pipeline or one before, the processor it was on as the call began and
//! as it returned, each one's capacity and the device's largest
//! (`/sys/devices/system/cpu/cpuN/cpu_capacity`; `-` where the system gives none), and the
//! calls in flight as it began, itself among them. A `submit` row is a timed submission's own
//! thread: the reading, its milliseconds, and the same processors and capacities.
//!
//! A thread's warming call is a `call` row of its own kind, `warm` in place of `first` or
//! `again`, numbered apart from the frame's calls, which then read `again` on that thread.
//! As shipped the asking thread warmed as the device opened, before any clock here, and each
//! kept thread warms as it is made, beside the submission. Under `warm` after a thread word
//! the asking thread warms before the timed submission; the probe's kept threads are made
//! inside it, so each warms there and none begins the frame's pipelines until all have; the
//! time until then is taken out of the submission's and printed beside it. The warming
//! calls' own sum is printed too, and is no part of the time summed over the frame's calls.
use super::*;
use crate::{ffi::Call, trace::Threads};
use std::time::Duration;

/// The setting a variable's words ask for, none where it names no placement, and whether
/// its last word asks each thread to warm.
pub(super) fn setting(asked: &str) -> (Option<Threads>, bool) {
    let mut words: Vec<&str> = asked.split(',').filter(|word| !word.is_empty()).collect();
    let warm = words.last() == Some(&"warm");
    if warm {
        words.pop();
    }
    let kept = words.last() == Some(&"kept");
    if kept {
        words.pop();
    }
    let here = words == ["made"];
    let most = match words[..] {
        [] if !kept => return (None, warm),
        ["inline"] if !kept => None,
        ["made"] if !kept => Some(8),
        [most @ ("1" | "2" | "4" | "8")] => most.parse().ok(),
        _ => panic!(
            "no threads {asked}: inline, made, or 1, 2, 4 or 8, kept after a number, and warm last"
        ),
    };
    (Some(Threads { most, kept, here }), warm)
}

/// The devices this thread opens next are opened as the words ask: with a word that places
/// the native pipeline calls, cold, with no thread warmed, nothing to warm one from and no
/// compile thread of the executor's own, at registration or after, so that a setting reads
/// what it names and nothing the executor now does of itself.
pub(super) fn opening(asked: &str) {
    crate::model::open_cold(setting(asked).0.is_some());
}

/// Warms the asking thread, which makes and destroys the warming pipeline, and leaves what
/// that pipeline is made from with the device for the probe's kept threads: what a device
/// does of itself as it opens, done here to one that was opened cold.
pub(super) fn warm(d: &mut VulkanDevice) {
    d.launch.warm(&d.cx).expect("a probe's device is not lost");
}

fn capacity(cpu: usize) -> Option<u32> {
    let path = format!("/sys/devices/system/cpu/cpu{cpu}/cpu_capacity");
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// A call's or a submission's processors, their capacities and the device's largest.
fn places(cpus: Option<(usize, usize)>) -> String {
    let largest = (0..1024).map_while(capacity).max();
    let text = |value: Option<String>| value.unwrap_or_else(|| "-".into());
    let cpu = |cpu: Option<usize>| text(cpu.map(|n| n.to_string()));
    let weight = |cpu: Option<usize>| text(cpu.and_then(capacity).map(|c| c.to_string()));
    let (from, to) = (cpus.map(|c| c.0), cpus.map(|c| c.1));
    format!(
        "{}\t{}\t{}\t{}\t{}",
        cpu(from),
        cpu(to),
        weight(from),
        weight(to),
        text(largest.map(|c| c.to_string()))
    )
}

pub(super) fn submitted(reading: &str, ms: f64, cpus: Option<(usize, usize)>) {
    eprintln!("submit\t{reading}\t{ms:.3}\t{}", places(cpus));
}

/// What the warming calls took, summed over their threads, and the one duration the probe
/// took out of the submission's time: what its own kept threads took to start and warm
/// inside it. The executor's own threads warm beside the submission, which waits for none of
/// them, and nothing of theirs is taken out. Nothing is said of a launch that warmed nothing.
pub(super) fn warmed(reading: &str, calls: &[Call], apart_ms: f64) -> Option<String> {
    let warming: u64 = calls.iter().filter(|c| c.warm).map(|c| c.nanos).sum();
    calls.iter().any(|c| c.warm).then(|| {
        format!(
            "{reading}: {:.3} ms in the warming pipeline calls, summed over their threads; {apart_ms:.3} ms was taken out of the submission's time",
            warming as f64 / 1e6
        )
    })
}

/// One row for each native call, made on the thread that submitted them.
pub(super) fn print(reading: &str, calls: &[Call]) {
    let caller = std::thread::current().id();
    let mut seen = vec![];
    let mut places = [0, 0];
    for call in calls {
        places[usize::from(call.warm)] += 1;
        let n = places[usize::from(call.warm)];
        let again = seen.contains(&call.thread);
        if !again {
            seen.push(call.thread);
        }
        let others = seen.iter().filter(|&&t| t != caller);
        let thread = match others.clone().position(|&t| t == call.thread) {
            Some(at) => format!("t{}", at + 1),
            None => "caller".into(),
        };
        let kind = match (call.warm, again) {
            (true, _) => "warm",
            (false, true) => "again",
            (false, false) => "first",
        };
        eprintln!(
            "call\t{reading}\t{n}\t{:.3}\t{thread}\t{kind}\t{}\t{}",
            call.nanos as f64 / 1e6,
            self::places(call.cpus),
            call.beside
        );
    }
}

const PIPELINES: usize = 24;

/// A first frame whose 24 pipelines are one run: the library's launch frame of 16, each
/// drawn into its own column and read back, and eight more made beside them.
fn frame() -> Frame {
    let mut frame = draw_states::launch(draw_states::WIDTH);
    let made = |c: &Command| matches!(c, Command::CreateRenderPipeline(..));
    let first = frame.commands.iter().position(made).unwrap();
    let end = first + draw_states::WIDTH as usize;
    let more: Vec<_> = (0..PIPELINES - draw_states::WIDTH as usize)
        .map(|k| {
            let Command::CreateRenderPipeline(_, desc) = &frame.commands[first + k] else {
                unreachable!()
            };
            Command::CreateRenderPipeline(Handle::new((end - first + k) as u32, 1), desc.clone())
        })
        .collect();
    frame.commands.splice(end..end, more);
    frame
}

/// What a launch of the frame gave, and where its native calls ran.
struct Launched {
    replies: Vec<Reply>,
    report: crate::PipelineCacheReport,
    software: bool,
    calls: Vec<Call>,
    /// Compile threads made.
    threads: u64,
    caller: std::thread::ThreadId,
    /// Shader modules made afresh for a pipeline, set layouts made unqueried, and the
    /// pipelines the device held as the frame ended.
    fresh_modules: u64,
    unqueried_layouts: u64,
    live: i64,
    /// The milliseconds a probe takes out of the submission's time.
    apart: f64,
}

/// Launches a frame on a device of its own under a setting. Each native call that has begun
/// is held until `meet.0` are in flight, for at most `meet.1`.
fn launched(asked: &str, frame: &Frame, meet: (usize, Duration)) -> Launched {
    launched_matching("", asked, frame, meet)
}

/// The same, on a device that matches the reference as the knobs say.
fn launched_matching(knobs: &str, asked: &str, frame: &Frame, meet: (usize, Duration)) -> Launched {
    let (wgsl, shader) = draw_state_shader();
    let frame = rewrite(frame, &[(wgsl, shader)]);
    let validation = std::env::var_os("EXACT_VULKAN_VALIDATION").is_some();
    crate::model::match_reference(super::knobs(knobs).0);
    opening(asked);
    let mut d = VulkanDevice::open(Capabilities::default(), validation, true).unwrap();
    opening("");
    // A run of vertex entries, as a launch manifest registers.
    register_run(&mut d);
    let (threads, warms) = setting(asked);
    d.cx.trace.borrow_mut().threads = threads;
    d.cx.meet_pipeline_calls(meet.0, meet.1);
    if warms && threads.is_some() {
        warm(&mut d);
    }
    let replies = replay(&mut d, SubmissionId(1), &frame);
    // Every kept thread has warmed and returned before its calls are read.
    d.launch.kept.end();
    unmatched();
    let launched = Launched {
        replies,
        report: d.pipeline_cache().clone(),
        software: d.cx.driver.driver_id == vk::DriverId::MESA_LLVMPIPE,
        calls: d.cx.pipeline_calls(),
        threads: d.cx.trace.borrow().spawns_asked,
        caller: std::thread::current().id(),
        fresh_modules: d.cx.trace.borrow().fresh_modules,
        unqueried_layouts: d.cx.trace.borrow().unqueried_layouts,
        live: d.cx.live_pipelines(),
        apart: d.cx.trace.borrow().warming.as_secs_f64() * 1000.,
    };
    let reading = match (knobs.is_empty(), asked.is_empty()) {
        (true, true) => "shipped".into(),
        (true, false) => asked.to_owned(),
        _ => format!("{knobs} {asked}"),
    };
    print(reading.trim(), &launched.calls);
    assert_clean(d, &reading);
    launched
}

/// A launch's replies but its pass time, which no two launches share.
fn answers(launched: &Launched) -> Vec<&ReplyBody> {
    let bodies = launched.replies.iter().map(|reply| &reply.body);
    bodies
        .filter(|body| !matches!(body, ReplyBody::PassTime { .. }))
        .collect()
}

/// The launch gave what the shipped one gave: the same replies in the same order, with the
/// same pixels, and the same cache report. A driver that serves a pipeline from what a
/// neighbour compiled may count its hits by the order they were made, so only the software
/// driver's counts of them are held equal.
fn same(asked: &str, launched: &Launched, shipped: &Launched) {
    assert!(
        answers(launched) == answers(shipped),
        "{asked:?}: the first frame is not the shipped one"
    );
    let ready = |body: &&ReplyBody| matches!(body, ReplyBody::PipelineReady(_));
    assert_eq!(
        answers(launched).into_iter().filter(ready).count(),
        PIPELINES
    );
    let (mut report, mut expected) = (launched.report.clone(), shipped.report.clone());
    if !launched.software {
        (report.hits, report.stage_hits) = (0, 0);
        (expected.hits, expected.stage_hits) = (0, 0);
    }
    assert_eq!(report, expected, "{asked:?}: the cache report");
    assert_eq!(report.created, PIPELINES as u64);
}

/// The launch's native calls ran where the setting says: how many were in flight at once,
/// how many compile threads were made, and which thread made each pipeline.
fn placed(asked: &str, launched: &Launched) {
    let calls: Vec<Call> = launched.calls.iter().filter(|c| !c.warm).copied().collect();
    assert_eq!(calls.len(), PIPELINES, "{asked:?}: native pipeline calls");
    let here = calls.iter().filter(|c| c.thread == launched.caller).count();
    let threads: std::collections::HashSet<_> = calls.iter().map(|c| c.thread).collect();
    let others = threads.len() - usize::from(here > 0);
    let flying = calls.iter().map(|c| c.beside).max().unwrap();
    // As shipped: batches of eight, the first of each here and each other on one of seven
    // kept threads, or here where none has begun it. The old behaviour: a thread made for
    // each pipeline of a batch but its first.
    let apart = PIPELINES - PIPELINES / 8;
    let setting = setting(asked).0;
    let (most, made, elsewhere) = match setting {
        None => (8, crate::kept::MOST, apart),
        Some(Threads { most: None, .. }) => (1, 0, 0),
        Some(Threads { here: true, .. }) => (8, apart, apart),
        Some(Threads {
            most: Some(n),
            kept,
            ..
        }) => (n, if kept { n } else { PIPELINES }, PIPELINES),
    };
    // What the executor's own threads have not begun, the asking thread makes.
    let fewer = setting.is_none();
    assert!(
        launched.threads == made as u64 && (others == made || fewer && others < made),
        "{asked:?}: {} compile threads were made and {others} made a pipeline, not {made}",
        launched.threads
    );
    assert!(
        flying <= most,
        "{asked:?}: {flying} native calls in flight at once, over {most}"
    );
    assert!(
        PIPELINES - here == elsewhere || fewer && PIPELINES - here < elsewhere,
        "{asked:?}: {} calls off the caller, not {elsewhere}",
        PIPELINES - here
    );
}

const SETTINGS: [&str; 10] = [
    "inline", "made", "1", "2", "4", "8", "1,kept", "2,kept", "4,kept", "8,kept",
];
const NO_HOLD: (usize, Duration) = (0, Duration::ZERO);

/// Under every setting the frame's replies, pixels and cache report are the shipped
/// launch's, and its native calls run where the setting says. Each call lingers for one more
/// than its setting allows in flight, which never comes.
#[test]
fn a_setting_changes_only_where_the_native_calls_run() {
    let frame = frame();
    let shipped = launched("", &frame, NO_HOLD);
    placed("", &shipped);
    assert_eq!(shipped.threads, 7);
    for asked in SETTINGS {
        let most = setting(asked).0.unwrap().most.unwrap_or(1);
        let launched = launched(asked, &frame, (most + 1, Duration::from_millis(5)));
        same(asked, &launched, &shipped);
        placed(asked, &launched);
        eprintln!(
            "{asked}: {} compile threads, at most {} calls in flight",
            launched.threads,
            launched.calls.iter().map(|c| c.beside).max().unwrap()
        );
    }
}

/// The warming line takes out of a submission's time only what the probe subtracted: nothing
/// under the shipped launch, whose threads warm beside the submission, and under
/// `8,kept,warm` what the probe's own threads took to start and warm inside it. A launch
/// that warmed nothing has no line.
#[test]
fn the_warming_line_takes_out_of_the_submission_only_what_the_probe_subtracted() {
    let out = |ms: f64| format!("; {ms:.3} ms was taken out of the submission's time");
    let shipped = launched("", &frame(), NO_HOLD);
    let line = warmed("shipped", &shipped.calls, shipped.apart).unwrap();
    assert!(shipped.apart == 0. && line.ends_with(&out(0.)), "{line}");
    let kept = launched("8,kept,warm", &frame(), NO_HOLD);
    let line = warmed("8,kept,warm", &kept.calls, kept.apart).unwrap();
    assert!(
        kept.apart > 0. && line.ends_with(&out(kept.apart)),
        "{line}"
    );
    let made = launched("made", &frame(), NO_HOLD);
    assert_eq!(warmed("made", &made.calls, made.apart), None);
}

/// The shipped launch makes seven compile threads, which `inline` is held to make none of.
#[test]
#[should_panic(expected = "\"inline\": 7 compile threads were made")]
fn seeded_shipped_launch_is_refused_as_inline() {
    placed("inline", &launched("", &frame(), NO_HOLD));
}

/// Seven kept threads are not the old behaviour's thread for each pipeline.
#[test]
#[should_panic(expected = "\"made\": 7 compile threads were made")]
fn seeded_kept_threads_are_refused_as_a_thread_made_for_each() {
    placed("made", &launched("", &frame(), NO_HOLD));
}

/// A thread made for each pipeline is not the shipped launch's seven.
#[test]
#[should_panic(expected = "\"\": 21 compile threads were made")]
fn seeded_thread_made_for_each_pipeline_is_refused_as_shipped() {
    placed("", &launched("made", &frame(), NO_HOLD));
}

/// Four threads at once, each call held until three are in flight, have three in flight,
/// which `2` is held never to have.
#[test]
#[should_panic(expected = "native calls in flight at once, over 2")]
fn seeded_three_calls_in_flight_are_refused_under_two() {
    let hold = (3, Duration::from_secs(30));
    placed("2", &launched("4", &frame(), hold));
}

/// A thread made for each call is not a thread kept.
#[test]
#[should_panic(expected = "24 compile threads were made")]
fn seeded_thread_made_for_each_call_is_refused_as_kept() {
    placed("2,kept", &launched("2", &frame(), NO_HOLD));
}

/// A launch that draws another pipeline is not the shipped frame.
#[test]
#[should_panic(expected = "the first frame is not the shipped one")]
fn seeded_changed_pipeline_is_refused_as_the_shipped_frame() {
    let frame = frame();
    let mut changed = frame.clone();
    let masked = changed.commands.iter_mut().find_map(|c| match c {
        Command::CreateRenderPipeline(h, desc) if h.index == 5 => Some(desc),
        _ => None,
    });
    masked.unwrap().targets[0].write_mask = 0;
    let shipped = launched("", &frame, NO_HOLD);
    same("inline", &launched("inline", &changed, NO_HOLD), &shipped);
}

/// The frame's set layouts and the stages of its pipelines.
const LAYOUTS: u64 = 2;
const STAGES: u64 = 2 * PIPELINES as u64;

/// A launch did what its words say and nothing they do not: `modules` made a module afresh
/// for each stage of each pipeline, `layout` made each set layout unqueried, and `warm`, or
/// no thread word at all, had the asking thread and each kept thread make one warming
/// pipeline before any of the frame's, on that thread, which the device neither counts nor
/// keeps. Any other thread word warms nothing.
fn said(knobs: &str, asked: &str, launched: &Launched) {
    let has = |knob: &str| knobs.split(',').any(|name| name == knob);
    let fresh = if has("modules") { STAGES } else { 0 };
    assert!(
        launched.fresh_modules == fresh,
        "{knobs:?}: {} modules were made afresh, not {fresh}",
        launched.fresh_modules
    );
    let unqueried = if has("layout") { LAYOUTS } else { 0 };
    assert!(
        launched.unqueried_layouts == unqueried,
        "{knobs:?}: {} set layouts were made unqueried, not {unqueried}",
        launched.unqueried_layouts
    );
    let (threads, warm) = setting(asked);
    let kept = match threads {
        // As shipped, and under `warm` alone, which is the same.
        None => crate::kept::MOST,
        Some(threads) => threads.most.filter(|_| threads.kept).unwrap_or(0),
    };
    let warm = warm || threads.is_none();
    let warmed = if warm { 1 + kept } else { 0 };
    let warming: Vec<&Call> = launched.calls.iter().filter(|c| c.warm).collect();
    assert!(
        warming.len() == warmed,
        "{asked:?}: {} warming calls, not {warmed}",
        warming.len()
    );
    let threads: std::collections::HashSet<_> = warming.iter().map(|c| c.thread).collect();
    assert_eq!(threads.len(), warmed, "{asked:?}: a thread warmed twice");
    assert!(!warm || threads.contains(&launched.caller), "{asked:?}");
    // Each warmed thread warmed before it made any of the frame's pipelines.
    let mut cold = threads.clone();
    for call in &launched.calls {
        let unwarmed = cold.contains(&call.thread);
        assert!(
            call.warm || !unwarmed,
            "{asked:?}: a call before its thread warmed"
        );
        cold.remove(&call.thread);
    }
    if kept > 0 && warm {
        let frame = launched.calls.iter().filter(|c| !c.warm);
        assert!(
            frame.clone().all(|c| threads.contains(&c.thread)),
            "{asked:?}"
        );
    }
    assert_eq!(launched.live, PIPELINES as i64, "{asked:?}: pipelines kept");
}

/// Each new word, and all of them, under the settings a phone reads them with.
const WORDS: [(&str, &str); 9] = [
    ("modules", "inline"),
    ("layout", ""),
    ("layout", "inline"),
    ("", "warm"),
    ("", "inline,warm"),
    ("", "4,kept,warm"),
    ("", "8,kept,warm"),
    ("modules,layout", "inline,warm"),
    ("all,modules,layout", "inline,warm"),
];

/// Under each new word the frame's replies and pixels are the shipped launch's, its cache
/// report is equal, its native calls run where the thread setting says, and the word does
/// what it says and nothing else.
#[test]
fn a_word_changes_only_what_it_says() {
    let frame = frame();
    let shipped = launched("", &frame, NO_HOLD);
    said("", "", &shipped);
    for (knobs, asked) in WORDS {
        let launched = launched_matching(knobs, asked, &frame, NO_HOLD);
        // The eight creation settings change what the driver reports of a pipeline.
        if !knobs.contains("all") {
            same(asked, &launched, &shipped);
        }
        let placement = asked.trim_end_matches("warm").trim_end_matches(',');
        placed(placement, &launched);
        said(knobs, asked, &launched);
        let warming = launched.calls.iter().filter(|c| c.warm).count();
        eprintln!(
            "{knobs:?} {asked:?}: {} modules made afresh, {} layouts unqueried, {warming} warming calls",
            launched.fresh_modules, launched.unqueried_layouts
        );
    }
}

/// A launch from its registered modules is not one that made them afresh.
#[test]
#[should_panic(expected = "0 modules were made afresh, not 48")]
fn seeded_registered_modules_are_refused_as_fresh() {
    said("modules", "inline", &launched("inline", &frame(), NO_HOLD));
}

/// A launch whose layouts were queried is not one that made them unqueried.
#[test]
#[should_panic(expected = "0 set layouts were made unqueried, not 2")]
fn seeded_queried_layouts_are_refused_as_unqueried() {
    said("layout", "", &launched("", &frame(), NO_HOLD));
}

/// A launch that warmed no thread is not a warmed one.
#[test]
#[should_panic(expected = "0 warming calls, not 1")]
fn seeded_cold_asking_thread_is_refused_as_warmed() {
    said("", "inline,warm", &launched("inline", &frame(), NO_HOLD));
}

/// Kept threads that did not warm are not warmed by the asking thread's call.
#[test]
#[should_panic(expected = "1 warming calls, not 5")]
fn seeded_cold_kept_threads_are_refused_as_warmed() {
    said(
        "",
        "4,kept,warm",
        &launched("inline,warm", &frame(), NO_HOLD),
    );
}

/// A device opened cold is not the shipped one, which warms its asking thread and the seven
/// it keeps.
#[test]
#[should_panic(expected = "0 warming calls, not 8")]
fn seeded_cold_device_is_refused_as_shipped() {
    said("", "", &launched("made", &frame(), NO_HOLD));
}

/// The modules word makes a pipeline's modules on the thread that owns the device, and
/// refuses a pipeline that falls to another.
#[test]
#[should_panic(expected = "have every pipeline made there with `inline`")]
fn seeded_fresh_modules_off_the_asking_thread_are_refused() {
    launched_matching("modules", "", &frame(), NO_HOLD);
}
