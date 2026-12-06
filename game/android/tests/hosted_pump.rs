//! The pump between the shell's crossing and the mount, on the Vulkan executor
//! (LLP 1183.014 N4, N5, N6, N8): a batch's edges reach the mount in the order
//! they happened, inputs past the world's room wait instead of being lost, a
//! restored world hears focus return, the shell's wake ends any wait of the
//! frame thread, and the first picture is reported once the display showed
//! one. Each `seeded_` test is a failure the check refuses. Where no Vulkan
//! device opens, each check says it was not run.
#![cfg(target_os = "linux")]

mod hosted;

use exact_android_shell::MainHandle;
use exact_android_shell::{Batch, Input, KeySample, Lifecycle, Phase, WaitOutcome, WindowId};
use exact_game_android::{AtomicSaveWriter, Pictured, SaveSeq, VulkanSurface};
use exact_game_host::{HostTime, Level, Refusal};
use exact_game_hosted::DeviceEvent;
use exact_game_mount::{Posted, Turn};
use hosted::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// `AKEYCODE_D`, Drift's `right`; `AKEYCODE_W`, Grey Box's forward.
const KEY_D: i32 = 32;
const KEY_W: i32 = 51;

fn key(code: i32, phase: Phase, at_ns: u64) -> Input {
    Input::Key(KeySample {
        device: 1,
        code,
        scan_code: 40,
        phase,
        at_ns,
        repeat_count: 0,
    })
}

/// Gives the run's world focus and turns until it has taken it.
fn focus<
    H: exact_game_mount::FrameHost<
        exact_gpu_vulkan::PacedVulkanDevice,
        Window = exact_game_android::Lease<()>,
    >,
>(
    run: &mut Run<H>,
) {
    let (wall, now) = run.now();
    assert!(run.main.lifecycle(Lifecycle::Resume, wall, now));
    assert!(run.main.lifecycle(Lifecycle::WindowFocus(true), wall, now));
    for _ in 0..4 {
        run.turn().unwrap();
    }
}

fn reopened(dir: &std::path::Path) -> AtomicSaveWriter {
    AtomicSaveWriter::open(dir, "game").unwrap()
}

/// A focused Drift loses focus (`Pause`) and then `end`s, both in one batch.
/// Both saves are made, the loss's first: the end's is the mount's second.
/// `edges_first` seeds a carrier that gives the mount the batch's edges
/// before its inputs.
fn pause_then(end: Lifecycle, edges_first: bool) -> Option<Result<(), String>> {
    let game = drift();
    let (executor, device) = vulkan_or_skip("pause")?;
    let bundle = bundle(&game);
    let (dir, saves) = saves(&format!("pause-{end:?}-{edges_first}"));
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let options = Options {
        read: false,
        ..Options::default()
    };
    let mut run = open(&game, &bundle, host, device, options).unwrap();
    run.until(5_000, |run| run.readings.counts().0 > 0).unwrap();
    focus(&mut run);
    let (wall, now) = run.now();
    assert!(run.main.lifecycle(Lifecycle::Pause, wall, now));
    assert!(run.main.lifecycle(end, wall + 1_000, now + 1_000));
    let mut batch = run.frame.drain();
    let carried = if edges_first {
        let inputs = std::mem::take(&mut batch.inputs);
        let rest = Batch {
            window: None,
            facts: None,
            lifecycle: Default::default(),
            lifecycle_overflow: 0,
            inputs,
        };
        run.pump
            .apply(batch, &mut run.handle)
            .and_then(|_| run.pump.apply(rest, &mut run.handle))
    } else {
        run.pump.apply(batch, &mut run.handle)
    };
    let result = carried.and_then(|_| {
        let ended = end == Lifecycle::Destroy;
        run.until(5_000, |run| {
            reopened(&dir).last_written().seq >= 2 || (ended && run.pump.waiting() == 0)
        })?;
        for _ in 0..4 {
            if let Turn::Ended = run.turn()? {
                break;
            }
        }
        Ok(())
    });
    drop(run);
    let saved = reopened(&dir).last_written();
    let _ = std::fs::remove_dir_all(dir);
    Some(match result {
        Err(Refusal(why)) => Err(why),
        Ok(())
            if saved
                != SaveSeq {
                    mount_id: 1,
                    seq: 2,
                } =>
        {
            Err(format!("the saves end at {saved:?}, not the second"))
        }
        Ok(()) => Ok(()),
    })
}

#[test]
fn a_pause_and_a_stop_in_one_batch_save_at_the_loss_and_then_at_the_stop() {
    let _one = one_at_a_time();
    if let Some(result) = pause_then(Lifecycle::Stop, false) {
        result.unwrap();
    }
}

#[test]
fn a_pause_and_a_destroy_in_one_batch_save_at_the_loss_and_then_at_the_end() {
    let _one = one_at_a_time();
    if let Some(result) = pause_then(Lifecycle::Destroy, false) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_stop_carried_before_its_focus_loss_is_refused() {
    let _one = one_at_a_time();
    if let Some(result) = pause_then(Lifecycle::Stop, true) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        assert!(
            why.contains("predates"),
            "refused for another reason: {why}"
        );
    }
}

#[test]
fn seeded_a_destroy_carried_before_its_focus_loss_is_refused() {
    let _one = one_at_a_time();
    if let Some(result) = pause_then(Lifecycle::Destroy, true) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        assert!(
            why.contains("saves end at"),
            "refused for another reason: {why}"
        );
    }
}

/// A deep sleep's length: the wall clock runs through it, the input clock
/// does not.
const SLEEP: u64 = 1_000_000_000;

/// A focused Drift takes a press of `right`, loses focus (`Pause`) and stops,
/// and the device sleeps for a second before the frame thread drains all
/// three in one batch: they are stamped on the wall clock a second earlier
/// than the crossing's clocks say at the drain. Both saves are made, the
/// loss's first. A pump that placed inputs on the wall clock by the clocks
/// it read at the drain would move the key a second later, past the stop,
/// which would then go before the focus loss; `moved` seeds that carrier.
fn key_pause_stop_then_sleep(moved: bool) -> Option<Result<(), String>> {
    let game = drift();
    let (executor, device) = vulkan_or_skip("sleep")?;
    let bundle = bundle(&game);
    let (dir, saves) = saves(&format!("sleep-{moved}"));
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let options = Options {
        read: false,
        ..Options::default()
    };
    let mut run = open(&game, &bundle, host, device, options).unwrap();
    run.until(5_000, |run| run.readings.counts().0 > 0).unwrap();
    focus(&mut run);
    let (wall, now) = run.now();
    let wall = wall - SLEEP;
    assert!(run.main.input(key(KEY_D, Phase::Down, now)));
    assert!(run
        .main
        .lifecycle(Lifecycle::Pause, wall + 1_000, now + 1_000));
    assert!(run
        .main
        .lifecycle(Lifecycle::Stop, wall + 2_000, now + 2_000));
    let mut batch = run.frame.drain();
    let carried = (batch.lifecycle.len(), batch.inputs.len());
    if moved {
        for input in &mut batch.inputs {
            if let Input::Key(KeySample { at_ns, .. }) = input {
                *at_ns += SLEEP;
            }
        }
    }
    let result = run.pump.apply(batch, &mut run.handle).and_then(|_| {
        run.until(5_000, |_| reopened(&dir).last_written().seq >= 2)?;
        run.turn().map(|_| ())
    });
    drop(run);
    let saved = reopened(&dir).last_written();
    let _ = std::fs::remove_dir_all(dir);
    Some(match result {
        Err(Refusal(why)) => Err(why),
        Ok(()) if carried != (2, 2) => Err(format!(
            "the drain carried {} edges and {} inputs",
            carried.0, carried.1
        )),
        Ok(())
            if saved
                != SaveSeq {
                    mount_id: 1,
                    seq: 2,
                } =>
        {
            Err(format!("the saves end at {saved:?}, not the second"))
        }
        Ok(()) => Ok(()),
    })
}

#[test]
fn a_key_a_pause_and_a_stop_drained_after_a_deep_sleep_save_at_the_loss_and_then_at_the_stop() {
    let _one = one_at_a_time();
    if let Some(result) = key_pause_stop_then_sleep(false) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_key_placed_by_the_clocks_after_the_sleep_carries_the_stop_before_the_loss() {
    let _one = one_at_a_time();
    if let Some(result) = key_pause_stop_then_sleep(true) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        assert!(
            why.contains("predates"),
            "refused for another reason: {why}"
        );
    }
}

/// Seventy key events (35 presses) reach a focused Drift in two batches before
/// it ticks, past the 64 its queue holds; then it stops, which saves. Every one
/// is admitted and none dropped. `direct` seeds a carrier that posts each
/// event to the mount's handle once, losing what it refuses.
fn seventy_inputs(direct: bool) -> Option<Result<(), String>> {
    let game = drift();
    let (executor, device) = vulkan_or_skip("seventy")?;
    let bundle = bundle(&game);
    let (dir, saves) = saves(&format!("seventy-{direct}"));
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let options = Options {
        read: false,
        ..Options::default()
    };
    let mut run = open(&game, &bundle, host, device, options).unwrap();
    run.until(5_000, |run| run.readings.counts().0 > 0).unwrap();
    focus(&mut run);
    let before = run.tally.devices.load(Ordering::SeqCst);
    let at = run.now().1;
    for half in 0..2u64 {
        // Presses alternate down and up across both batches.
        let stamps = (half * 35..half * 35 + 35).map(|n| (n % 2 == 0, at + n));
        if direct {
            for (down, at) in stamps {
                let event = DeviceEvent::Key("KeyD".into(), down);
                let _ = run.handle.input(Posted::Device {
                    at: HostTime(at),
                    event,
                });
            }
            continue;
        }
        let events =
            stamps.map(|(down, at)| key(KEY_D, if down { Phase::Down } else { Phase::Up }, at));
        for event in events {
            assert!(run.main.input(event));
        }
        let batch = run.frame.drain();
        run.pump.apply(batch, &mut run.handle).unwrap();
    }
    let waited = run.pump.waiting();
    let result = run.until(5_000, |run| {
        run.pump.waiting() == 0 && run.tally.devices.load(Ordering::SeqCst) >= before + 70
    });
    let admitted = run.tally.devices.load(Ordering::SeqCst) - before;
    let (wall, now) = run.now();
    assert!(run.main.lifecycle(Lifecycle::Stop, wall, now));
    let saved = run.until(5_000, |_| reopened(&dir).read_latest().is_some());
    let dropped = run.pump.dropped();
    drop(run);
    let _ = std::fs::remove_dir_all(dir);
    println!("{admitted} admitted, {waited} waited after the batches, {dropped} dropped");
    Some(if admitted != 70 || dropped != 0 {
        Err(format!(
            "{admitted} of 70 inputs admitted, {dropped} dropped"
        ))
    } else if !direct && waited == 0 {
        Err("no input waited for room: the world's queue was not exceeded".into())
    } else {
        result.and(saved).map_err(|Refusal(why)| why)
    })
}

#[test]
fn seventy_inputs_before_a_tick_all_reach_the_world_and_it_saves() {
    let _one = one_at_a_time();
    if let Some(result) = seventy_inputs(false) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_carrier_that_posts_past_the_worlds_room_loses_inputs() {
    let _one = one_at_a_time();
    if let Some(result) = seventy_inputs(true) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        assert!(
            why.contains("64 of 70"),
            "refused for another reason: {why}"
        );
    }
}

/// Drift's envelope saved while unfocused (a pause, then a stop), and the tick
/// of the save.
fn unfocused_save(bundle: &[u8]) -> (Vec<u8>, u64) {
    let game = drift();
    let (executor, device) = vulkan().unwrap();
    let (dir, saves) = saves("unfocused");
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let mut run = open(&game, bundle, host, device, Options::default()).unwrap();
    run.until(5_000, |run| run.last_tick() > 0).unwrap();
    focus(&mut run);
    let (wall, now) = run.now();
    assert!(run.main.lifecycle(Lifecycle::Pause, wall, now));
    assert!(run
        .main
        .lifecycle(Lifecycle::Stop, wall + 1_000, now + 1_000));
    run.until(5_000, |_| reopened(&dir).last_written().seq >= 2)
        .unwrap();
    let saved_at = run.last_tick();
    drop(run);
    let kept = reopened(&dir).read_latest().unwrap();
    let _ = std::fs::remove_dir_all(dir);
    (kept, saved_at)
}

/// The state hash 40 ticks after the save, of a mount restored from `kept`
/// that is given focus and, with `press`, a held key at once.
fn restored_hash(
    bundle: &[u8],
    kept: &[u8],
    saved_at: u64,
    press: bool,
    assume_focused: bool,
) -> Result<Option<u64>, String> {
    let game = drift();
    let (executor, device) = vulkan().unwrap();
    let (dir, saves) = saves(&format!("restored-{press}-{assume_focused}"));
    let host = host(executor, VulkanSurface::default(), saves, 2);
    let at = saved_at + 40;
    let options = Options {
        kept: Some(kept),
        named: vec![at],
        read: false,
        assume_focused,
        ..Options::default()
    };
    let mut run = open(&game, bundle, host, device, options).unwrap();
    let (wall, now) = run.now();
    assert!(run.main.lifecycle(Lifecycle::Resume, wall, now));
    assert!(run.main.lifecycle(Lifecycle::WindowFocus(true), wall, now));
    if press {
        assert!(run.main.input(key(KEY_D, Phase::Down, now + 1)));
    }
    let reached = run.until(5_000, |run| run.hash_at(at).is_some());
    let hash = run.hash_at(at);
    drop(run);
    let _ = std::fs::remove_dir_all(dir);
    reached
        .map(|()| hash)
        .map_err(|Refusal(why)| format!("tick {at} {why}"))
}

/// A key sent at once to a world restored from an unfocused save changes its
/// state: the world heard focus return before it.
fn check_restored_key(assume_focused: bool) -> Option<Result<(), String>> {
    vulkan_or_skip("restored")?;
    let bundle = bundle(&drift());
    let (kept, saved_at) = unfocused_save(&bundle);
    let hashes = restored_hash(&bundle, &kept, saved_at, true, assume_focused).and_then(|with| {
        Ok((
            with,
            restored_hash(&bundle, &kept, saved_at, false, assume_focused)?,
        ))
    });
    let (with, without) = match hashes {
        Ok(hashes) => hashes,
        Err(why) => return Some(Err(why)),
    };
    Some(match (with, without) {
        (Some(with), Some(without)) if with != without => Ok(()),
        _ => Err(format!(
            "the key left the restored state as it was ({with:x?}, {without:x?})"
        )),
    })
}

#[test]
fn a_key_right_after_restoring_an_unfocused_save_reaches_the_world() {
    let _one = one_at_a_time();
    if let Some(result) = check_restored_key(false) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_restored_world_assumed_focused_drops_the_first_key() {
    let _one = one_at_a_time();
    if let Some(result) = check_restored_key(true) {
        assert!(result.unwrap_err().contains("left the restored state"));
    }
}

/// What the Activity's thread sees of a driven run.
struct Activity {
    main: Arc<MainHandle<()>>,
    window: WindowId,
    pictured: Arc<AtomicBool>,
    tally: Arc<Tally>,
    /// Set once the library's loop has returned.
    done: Arc<AtomicBool>,
    /// Whether the Activity posted its end.
    destroyed: bool,
}

impl Activity {
    /// Waits up to three seconds for `done`; how long it took, or none.
    fn within(&self, done: impl Fn(&Self) -> bool) -> Option<Duration> {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(3) {
            if done(self) {
                return Some(began.elapsed());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }

    /// Waits until the world has taken no frame for a second and the mount
    /// has finished its last (asked for its record, after the submission).
    fn rested(&self) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut last = (self.frames(), Instant::now());
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            let recorded = self.tally.records.load(Ordering::SeqCst) == self.frames();
            if self.frames() != last.0 || !recorded {
                last = (self.frames(), Instant::now());
            } else if last.1.elapsed() > Duration::from_secs(1) {
                return true;
            }
        }
        false
    }

    fn frames(&self) -> usize {
        self.tally.frames.load(Ordering::SeqCst)
    }

    fn post(&self, edge: Lifecycle) {
        let at = exact_gpu_vulkan::monotonic_ns();
        assert!(self.main.lifecycle(edge, 1_000_000 + at, at));
    }

    /// Ends the Activity; how long the loop took to return, or none.
    fn destroy(&mut self) -> Option<Duration> {
        self.destroyed = true;
        self.post(Lifecycle::Destroy);
        self.within(|a| a.done.load(Ordering::SeqCst))
    }
}

/// Runs the library's loop on this thread while `activity` runs on another,
/// and then ends the Activity if it has not; `quiet` replaces the shell's wake
/// with one that does nothing. Gives the loop's result and what `activity`
/// returned.
fn driven<H, T: Send + 'static>(
    run: Run<H>,
    quiet: bool,
    activity: impl FnOnce(&mut Activity) -> T + Send + 'static,
) -> (Result<(), Refusal>, T)
where
    H: exact_game_mount::FrameHost<
            exact_gpu_vulkan::PacedVulkanDevice,
            Window = exact_game_android::Lease<()>,
        > + exact_game_android::Pictures,
{
    let Run {
        mut mount,
        mut handle,
        main,
        mut frame,
        mut pump,
        window,
        tally,
        ..
    } = run;
    if quiet {
        frame.register_wake(Arc::new(|| {}));
    }
    let pictured = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let mut seen = Activity {
        main,
        window,
        pictured: pictured.clone(),
        tally,
        done: done.clone(),
        destroyed: false,
    };
    let (finished, frame_thread) = (done.clone(), std::thread::current());
    let thread = std::thread::spawn(move || {
        let value = activity(&mut seen);
        if !seen.destroyed {
            seen.post(Lifecycle::Destroy);
        }
        // A loop no wake reaches is let go, so that the check can report.
        while !finished.load(Ordering::SeqCst) {
            frame_thread.unpark();
            std::thread::sleep(Duration::from_millis(50));
        }
        value
    });
    let report = pictured.clone();
    let result = pump.drive(&mut mount, &mut frame, &mut handle, move |_| {
        report.store(true, Ordering::SeqCst)
    });
    done.store(true, Ordering::SeqCst);
    drop(mount);
    (result, thread.join().unwrap())
}

/// The view's holder ends it while the display gives no updates, so the
/// frame thread waits in the executor for one. The end is answered well
/// within the executor's one-second bound, and no frame is drawn after it
/// was asked. `quiet` seeds a shell wake that does not reach the executor's wait.
fn surface_destroyed_while_withheld(quiet: bool) -> Option<Result<(), String>> {
    let game = drift();
    let display = Display::default();
    let (withheld, waiting) = (display.withheld.clone(), display.waiting.clone());
    let (executor, device) = match vulkan_with(display) {
        Ok(opened) => opened,
        Err(why) => {
            eprintln!("withheld: not run, no Vulkan device: {why}");
            return None;
        }
    };
    let bundle = bundle(&game);
    let (dir, saves) = saves(&format!("withheld-{quiet}"));
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let run = open(&game, &bundle, host, device, Options::default()).unwrap();
    let wake = if quiet {
        // The shell's wake as it was: it unparks the frame thread only.
        let thread = std::thread::current();
        Some(Arc::new(move || thread.unpark()))
    } else {
        None
    };
    if let Some(wake) = wake {
        run.frame.register_wake(wake);
    }
    let (result, seen) = driven(run, false, move |activity| {
        activity.within(|a| a.pictured.load(Ordering::SeqCst))?;
        withheld.store(true, Ordering::SeqCst);
        activity.within(|_| waiting.load(Ordering::SeqCst))?;
        let before = activity.frames();
        let began = Instant::now();
        let outcome = activity.main.surface_destroyed(&activity.window, 0);
        Some((outcome, began.elapsed(), before, activity.frames()))
    });
    let _ = std::fs::remove_dir_all(dir);
    Some(match (result, seen) {
        (Err(Refusal(why)), _) => Err(why),
        (Ok(()), None) => Err("no wait for a withheld update after a picture".into()),
        (Ok(()), Some((outcome, waited, before, after))) => {
            println!("answered {outcome:?} after {waited:?}");
            if outcome != WaitOutcome::Completed || waited > Duration::from_millis(500) {
                Err(format!("the end was answered {outcome:?} after {waited:?}"))
            } else if after != before {
                Err(format!("{} frames drawn after the end", after - before))
            } else {
                Ok(())
            }
        }
    })
}

#[test]
fn a_surface_destroyed_while_the_display_withholds_updates_is_answered_at_once() {
    let _one = one_at_a_time();
    if let Some(result) = surface_destroyed_while_withheld(false) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_shell_wake_that_only_unparks_waits_out_the_executors_bound() {
    let _one = one_at_a_time();
    if let Some(result) = surface_destroyed_while_withheld(true) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        assert!(
            why.contains("answered"),
            "refused for another reason: {why}"
        );
    }
}

/// How long a resting Grey Box takes to take an input, to save at a stop,
/// to frame again at a start, and to end at the Activity's end.
#[derive(Debug)]
struct Wakes {
    input: Option<Duration>,
    stop: Option<Duration>,
    start: Option<Duration>,
    end: Option<Duration>,
}

/// Each of a key, a stop and a start reaches a resting Grey Box within 250
/// ms, and its end within a second. `quiet` seeds a shell wake that does nothing.
fn resting_wakes(quiet: bool) -> Option<Result<(), String>> {
    let game = greybox();
    let (executor, device) = vulkan_or_skip("resting")?;
    let bundle = bundle(&game);
    let (dir, saves) = saves(&format!("resting-{quiet}"));
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let options = Options {
        read: false,
        ..Options::default()
    };
    let run = open(&game, &bundle, host, device, options).unwrap();
    let saved = dir.clone();
    let (result, wakes) = driven(run, quiet, move |activity| {
        let mut wakes = Wakes {
            input: None,
            stop: None,
            start: None,
            end: None,
        };
        activity.within(|a| a.frames() > 0)?;
        activity.post(Lifecycle::Resume);
        activity.post(Lifecycle::WindowFocus(true));
        if !activity.rested() {
            return Some(wakes);
        }
        let devices = activity.tally.devices.load(Ordering::SeqCst);
        let now = exact_gpu_vulkan::monotonic_ns();
        assert!(activity.main.input(key(KEY_W, Phase::Down, now)));
        wakes.input = activity.within(|a| a.tally.devices.load(Ordering::SeqCst) > devices);
        assert!(activity.main.input(key(KEY_W, Phase::Up, now + 1)));
        activity.post(Lifecycle::Stop);
        let saves = || AtomicSaveWriter::open(&saved, "game").unwrap();
        wakes.stop = activity.within(|_| saves().read_latest().is_some());
        activity.rested();
        let frames = activity.frames();
        activity.post(Lifecycle::Start);
        wakes.start = activity.within(|a| a.frames() > frames);
        activity.rested();
        wakes.end = activity.destroy();
        Some(wakes)
    });
    let _ = std::fs::remove_dir_all(dir);
    let Some(wakes) = wakes else {
        return Some(Err("Grey Box drew nothing".into()));
    };
    println!("{wakes:?}");
    // The end includes the mount's close of its device generation.
    let bounds = [250, 250, 250, 1_000].map(Duration::from_millis);
    let late = [wakes.input, wakes.stop, wakes.start, wakes.end]
        .iter()
        .zip(bounds)
        .any(|(wake, bound)| wake.is_none_or(|took| took > bound));
    Some(match result {
        Err(Refusal(why)) => Err(why),
        Ok(()) if late => Err(format!("a resting world woke late: {wakes:?}")),
        Ok(()) => Ok(()),
    })
}

#[test]
fn a_resting_grey_box_wakes_at_once_for_input_stop_start_and_the_end() {
    let _one = one_at_a_time();
    if let Some(result) = resting_wakes(false) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_shell_wake_that_does_nothing_leaves_a_resting_world_asleep() {
    let _one = one_at_a_time();
    if let Some(result) = resting_wakes(true) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        assert!(
            why.contains("woke late"),
            "refused for another reason: {why}"
        );
    }
}

/// The library's loop reports the first picture only once the display has
/// taken one: with the first `skip` presents skipped, the report comes after
/// more than `skip` frames, once the world has been told of a present that
/// was not skipped, and it says what the display said of it. The software
/// driver's offscreen target reports no presentation time, so the report is
/// `Queued`, never `Presented`, and no present was confirmed shown.
fn first_report_after_skips(skip: usize) -> Option<Result<(), String>> {
    let game = drift();
    let (executor, device) = vulkan_or_skip("skips")?;
    let bundle = bundle(&game);
    let (dir, saves) = saves(&format!("skips-{skip}"));
    let skipping = Skipping {
        surface: VulkanSurface::default(),
        skip,
        asked: 0,
    };
    let host = host(executor, skipping, saves, 1);
    let run = open(&game, &bundle, host, device, Options::default()).unwrap();
    let tally = run.tally.clone();
    let Run {
        mut mount,
        mut handle,
        main,
        mut frame,
        mut pump,
        ..
    } = run;
    let at_report = std::rc::Rc::new(std::cell::Cell::new(None));
    let report = at_report.clone();
    let pictured = Arc::new(AtomicBool::new(false));
    let seen = pictured.clone();
    let activity = std::thread::spawn(move || {
        let began = Instant::now();
        while !seen.load(Ordering::SeqCst) && began.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let at = exact_gpu_vulkan::monotonic_ns();
        assert!(main.lifecycle(Lifecycle::Destroy, 1_000_000 + at, at));
    });
    let result = pump.drive(&mut mount, &mut frame, &mut handle, |kind| {
        report.set(Some((
            kind,
            tally.frames.load(Ordering::SeqCst),
            tally.presented.load(Ordering::SeqCst),
            tally.not_reported.load(Ordering::SeqCst),
        )));
        pictured.store(true, Ordering::SeqCst);
    });
    activity.join().unwrap();
    drop(mount);
    let _ = std::fs::remove_dir_all(dir);
    Some(match (result, at_report.get()) {
        (Err(Refusal(why)), _) => Err(why),
        (Ok(()), None) => Err("no first picture was reported".into()),
        (Ok(()), Some((kind, frames, presented, queued)))
            if frames <= skip || kind != Pictured::Queued || presented != 0 || queued == 0 =>
        {
            Err(format!(
                "the first picture was reported {kind:?} after {frames} frames \
                 with {presented} presented and {queued} queued"
            ))
        }
        (Ok(()), Some(_)) => Ok(()),
    })
}

#[test]
fn the_first_picture_is_reported_after_skipped_presents_once_one_is_shown() {
    let _one = one_at_a_time();
    if let Some(result) = first_report_after_skips(3) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_run_whose_every_present_is_skipped_reports_no_picture() {
    let _one = one_at_a_time();
    if let Some(result) = first_report_after_skips(usize::MAX) {
        assert!(result.unwrap_err().contains("no first picture"));
    }
}

/// One pass of the library's loop without its parks: the crossing's batch to
/// the mount, the window ends asked for, a turn, and the windows released.
fn pass<H>(run: &mut Run<H>) -> Result<(), Refusal>
where
    H: exact_game_mount::FrameHost<
        exact_gpu_vulkan::PacedVulkanDevice,
        Window = exact_game_android::Lease<()>,
    >,
{
    let batch = run.frame.drain();
    run.pump.apply(batch, &mut run.handle)?;
    run.pump.settle(&run.handle)?;
    run.mount.turn(BOUND).map_err(|failed| failed.why)?;
    run.pump.settle(&run.handle).map(|_| ())
}

/// The view's holder ends it after the frame thread has read the shell's
/// window ends (`settle`) and before its turn arms the mount's wake, while the
/// display withholds updates. That turn does not wait for the display, and
/// the end is answered at once. `bare` seeds a shell wake that only signals
/// the mount's wake: the turn's arm counts the signal, and the turn waits out
/// the executor's bound.
fn end_between_settle_and_turn(bare: bool) -> Option<Result<(), String>> {
    let game = drift();
    let display = Display::default();
    let (withheld, waiting) = (display.withheld.clone(), display.waiting.clone());
    let (executor, device) = match vulkan_with(display) {
        Ok(opened) => opened,
        Err(why) => {
            eprintln!("between: not run, no Vulkan device: {why}");
            return None;
        }
    };
    let bundle = bundle(&game);
    let (dir, saves) = saves(&format!("between-{bare}"));
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let options = Options {
        read: false,
        ..Options::default()
    };
    let mut run = open(&game, &bundle, host, device, options).unwrap();
    // Past the launch's pipeline warming, which the executor polls for.
    run.until(5_000, |run| run.tally.taken() >= 30).unwrap();
    let fired = Arc::new(AtomicBool::new(false));
    let signalled = fired.clone();
    let shell: Arc<dyn Fn() + Send + Sync> = if bare {
        let wake = run.wake.clone();
        Arc::new(move || wake.signal())
    } else {
        run.pump.shell_wake(run.wake.clone())
    };
    run.frame.register_wake(Arc::new(move || {
        shell();
        signalled.store(true, Ordering::SeqCst);
    }));
    // With the display withheld the mount waits out a bound for it, with no
    // work left to poll for, and rests.
    withheld.store(true, Ordering::SeqCst);
    let rested = run.until(10, |_| waiting.load(Ordering::SeqCst));
    waiting.store(false, Ordering::SeqCst);
    // The frame thread's pass up to its turn: the batch, with a pressure
    // level that has the world ask for a frame again, then the window ends.
    run.handle.pressure(Level::Nominal, Level::Nominal).unwrap();
    let batch = run.frame.drain();
    run.pump.apply(batch, &mut run.handle).unwrap();
    run.pump.settle(&run.handle).unwrap();
    fired.store(false, Ordering::SeqCst);
    let (main, window) = (run.main.clone(), run.window.clone());
    let holder = std::thread::spawn(move || {
        let began = Instant::now();
        (main.surface_destroyed(&window, 0), began.elapsed())
    });
    let began = Instant::now();
    while !fired.load(Ordering::SeqCst) && began.elapsed() < Duration::from_secs(1) {
        std::thread::yield_now();
    }
    let woke = fired.load(Ordering::SeqCst);
    // The turn arms the mount's wake after the shell's signal.
    let turned = Instant::now();
    let mut result = run.mount.turn(BOUND).map(|_| ()).map_err(|f| f.why);
    let took = turned.elapsed();
    let for_display = waiting.load(Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(3);
    while result.is_ok() && !holder.is_finished() && Instant::now() < deadline {
        result = pass(&mut run);
    }
    let (outcome, answered) = holder.join().unwrap();
    drop(run);
    let _ = std::fs::remove_dir_all(dir);
    println!("the turn took {took:?}; the end was answered {outcome:?} after {answered:?}");
    Some(match result {
        Err(Refusal(why)) => Err(why),
        Ok(()) if rested.is_err() => Err(format!("not as set up: {rested:?}")),
        Ok(()) if !woke => Err("the shell's wake did not fire".into()),
        Ok(()) if took > Duration::from_millis(250) => Err(format!(
            "the turn after the end waited {took:?} (for the display: {for_display})"
        )),
        Ok(()) if outcome != WaitOutcome::Completed || answered > Duration::from_millis(500) => {
            Err(format!(
                "the end was answered {outcome:?} after {answered:?}"
            ))
        }
        Ok(()) => Ok(()),
    })
}

#[test]
fn a_window_end_between_settle_and_the_turn_ends_the_turns_wait_at_once() {
    let _one = one_at_a_time();
    if let Some(result) = end_between_settle_and_turn(false) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_bare_signal_before_the_turn_arms_is_lost_to_the_executors_bound() {
    let _one = one_at_a_time();
    if let Some(result) = end_between_settle_and_turn(true) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        assert!(
            why.contains("waited") && why.contains("for the display: true"),
            "refused for another reason: {why}"
        );
    }
}

/// A focused Drift stops, keeping its focus, and is started again; a key
/// pressed after the start arrives in the same batch, which carries no focus
/// record. The key reaches the started world. `inputs_first` seeds a carrier
/// that gives the mount the batch's inputs before its edges, so the key
/// reaches the stopped world, which releases it.
fn start_then_key(inputs_first: bool) -> Option<Result<(), String>> {
    let game = drift();
    let (executor, device) = vulkan_or_skip("start-key")?;
    let bundle = bundle(&game);
    let (dir, saves) = saves(&format!("start-key-{inputs_first}"));
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let options = Options {
        read: false,
        ..Options::default()
    };
    let mut run = open(&game, &bundle, host, device, options).unwrap();
    run.until(5_000, |run| run.readings.counts().0 > 0).unwrap();
    focus(&mut run);
    let (wall, now) = run.now();
    assert!(run.main.lifecycle(Lifecycle::Stop, wall, now));
    run.until(5_000, |_| reopened(&dir).read_latest().is_some())
        .unwrap();
    let tally = run.tally.clone();
    let devices = tally.devices.load(Ordering::SeqCst);
    let (wall, now) = run.now();
    assert!(run.main.lifecycle(Lifecycle::Start, wall, now));
    assert!(run.main.input(key(KEY_D, Phase::Down, now + 1)));
    let mut batch = run.frame.drain();
    let records = batch.inputs.iter();
    let focus_records = records.filter(|i| matches!(i, Input::Focus { .. })).count();
    let carried = if inputs_first {
        let edges = Batch {
            window: None,
            facts: None,
            lifecycle: std::mem::take(&mut batch.lifecycle),
            lifecycle_overflow: 0,
            inputs: Default::default(),
        };
        run.pump
            .apply(batch, &mut run.handle)
            .and_then(|_| run.pump.apply(edges, &mut run.handle))
    } else {
        run.pump.apply(batch, &mut run.handle)
    };
    let result =
        carried.and_then(|_| run.until(5_000, |_| tally.devices.load(Ordering::SeqCst) > devices));
    let stopped = tally.stopped_devices.load(Ordering::SeqCst);
    drop(run);
    let _ = std::fs::remove_dir_all(dir);
    Some(match result {
        Err(Refusal(why)) => Err(why),
        Ok(()) if focus_records != 0 => {
            Err(format!("the batch carried {focus_records} focus records"))
        }
        Ok(()) if stopped != 0 => Err(format!("{stopped} keys reached the stopped world")),
        Ok(()) => Ok(()),
    })
}

#[test]
fn a_start_and_a_key_in_one_batch_without_focus_reach_the_world_in_order() {
    let _one = one_at_a_time();
    if let Some(result) = start_then_key(false) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_key_carried_before_its_start_reaches_the_stopped_world() {
    let _one = one_at_a_time();
    if let Some(result) = start_then_key(true) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        assert!(
            why.contains("reached the stopped world"),
            "refused for another reason: {why}"
        );
    }
}

/// Where a press of `right` comes among a stop and a start in one drain.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pressed {
    No,
    AfterStart,
    BetweenStopAndStart,
}

/// How the drain reaches the mount: through the pump, or by a seeded carrier
/// that gives the mount the drain's inputs before its edges, or its edges
/// before its inputs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Carrier {
    Pump,
    InputsFirst,
    EdgesFirst,
}

/// Drift's state hash at tick 60, and the device inputs that reached it while
/// stopped, after a focused run stops at tick 10 and its stop, its start and
/// a press `pressed` reach the pump in one drain with no focus record.
fn stop_start_key(pressed: Pressed, carrier: Carrier) -> Option<Result<(u64, usize), String>> {
    const AT: u64 = 60;
    let game = drift();
    let (executor, device) = vulkan_or_skip("stop-start-key")?;
    let bundle = bundle(&game);
    let key_down = pressed != Pressed::No;
    let label = format!("stop-start-key-{}-{}", pressed as u8, carrier as u8);
    let (dir, saves) = saves(&label);
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let options = Options {
        named: (1..=AT).collect(),
        read: false,
        ..Options::default()
    };
    let mut run = open(&game, &bundle, host, device, options).unwrap();
    focus(&mut run);
    run.until(5_000, |run| run.last_tick() >= 10).unwrap();
    let stopped_at = run.last_tick();
    let (wall, now) = run.now();
    let (key_at, start_at) = match pressed {
        Pressed::BetweenStopAndStart => (1, 2),
        _ => (2, 1),
    };
    assert!(run.main.lifecycle(Lifecycle::Stop, wall, now));
    let mut posts = vec![(start_at, None)];
    if key_down {
        posts.push((key_at, Some(key(KEY_D, Phase::Down, now + key_at))));
    }
    posts.sort_by_key(|(at, _)| *at);
    for (at, input) in posts {
        match input {
            Some(input) => assert!(run.main.input(input)),
            None => assert!(run.main.lifecycle(Lifecycle::Start, wall + at, now + at)),
        }
    }
    let tally = run.tally.clone();
    let devices = tally.devices.load(Ordering::SeqCst);
    let mut batch = run.frame.drain();
    let (edges, records) = (batch.lifecycle.len(), batch.inputs.len());
    let carried = match carrier {
        Carrier::Pump => run.pump.apply(batch, &mut run.handle),
        Carrier::InputsFirst => {
            let edges = Batch {
                window: None,
                facts: None,
                lifecycle: std::mem::take(&mut batch.lifecycle),
                lifecycle_overflow: 0,
                inputs: Default::default(),
            };
            run.pump
                .apply(batch, &mut run.handle)
                .and_then(|_| run.pump.apply(edges, &mut run.handle))
        }
        Carrier::EdgesFirst => {
            let inputs = Batch {
                window: None,
                facts: None,
                lifecycle: Default::default(),
                lifecycle_overflow: 0,
                inputs: std::mem::take(&mut batch.inputs),
            };
            run.pump
                .apply(batch, &mut run.handle)
                .and_then(|_| run.pump.apply(inputs, &mut run.handle))
        }
    };
    let result = carried.and_then(|_| run.until(5_000, |run| run.hash_at(AT).is_some()));
    let admitted = tally.devices.load(Ordering::SeqCst) - devices;
    let stopped = tally.stopped_devices.load(Ordering::SeqCst);
    let hash = run.hash_at(AT);
    drop(run);
    let _ = std::fs::remove_dir_all(dir);
    Some(match (result, hash) {
        (Err(Refusal(why)), _) => Err(why),
        (Ok(()), _) if stopped_at >= AT / 2 => Err(format!("stopped at tick {stopped_at}")),
        (Ok(()), _) if (edges, records) != (2, usize::from(key_down)) => Err(format!(
            "the drain carried {edges} edges and {records} inputs"
        )),
        (Ok(()), _) if admitted != usize::from(key_down) => {
            Err(format!("the world admitted {admitted} device inputs"))
        }
        (Ok(()), None) => Err(format!("no hash at tick {AT}")),
        (Ok(()), Some(hash)) => Ok((hash, stopped)),
    })
}

/// A key after a stop and a start in one drain changes Drift's state, or
/// what is wrong with the run that pressed it.
fn the_key_after_stop_and_start_steers(carrier: Carrier) -> Option<Result<(), String>> {
    let without = stop_start_key(Pressed::No, Carrier::Pump)?;
    let with = stop_start_key(Pressed::AfterStart, carrier)?;
    Some(match (with, without) {
        (Err(why), _) => Err(why),
        (_, Err(why)) => Err(format!("the run without the key: {why}")),
        (Ok((with, _)), Ok((without, _))) if with == without => Err(format!(
            "the key left Drift's state as it was ({with:016x} at tick 60)"
        )),
        (Ok((_, stopped)), _) if stopped != 0 => {
            Err(format!("{stopped} keys reached the stopped world"))
        }
        (Ok(_), Ok(_)) => Ok(()),
    })
}

#[test]
fn a_stop_a_start_and_a_key_in_one_drain_reach_the_world_in_order_and_steer_drift() {
    let _one = one_at_a_time();
    if let Some(result) = the_key_after_stop_and_start_steers(Carrier::Pump) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_key_carried_before_its_stop_and_start_is_released_and_leaves_drift_as_it_was() {
    let _one = one_at_a_time();
    if let Some(result) = the_key_after_stop_and_start_steers(Carrier::InputsFirst) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        assert!(
            why.contains("left Drift's state as it was"),
            "refused for another reason: {why}"
        );
    }
}

/// A key pressed between a stop and a start in one drain reaches the stopped
/// world, which releases it: Drift's state at tick 60 is the run's without
/// the key. Or what is wrong with the run that pressed it.
fn the_key_between_stop_and_start_is_released(carrier: Carrier) -> Option<Result<(), String>> {
    let without = stop_start_key(Pressed::No, Carrier::Pump)?;
    let with = stop_start_key(Pressed::BetweenStopAndStart, carrier)?;
    Some(match (with, without) {
        (Err(why), _) => Err(why),
        (_, Err(why)) => Err(format!("the run without the key: {why}")),
        (Ok((with, _)), Ok((without, _))) if with != without => Err(format!(
            "the key pressed while stopped steered Drift ({with:016x}, not \
             {without:016x}, at tick 60)"
        )),
        (Ok((_, stopped)), _) if stopped != 1 => {
            Err(format!("{stopped} keys reached the stopped world, not 1"))
        }
        (Ok(_), Ok(_)) => Ok(()),
    })
}

#[test]
fn a_key_between_a_stop_and_a_start_in_one_drain_reaches_the_stopped_world_and_is_released() {
    let _one = one_at_a_time();
    if let Some(result) = the_key_between_stop_and_start_is_released(Carrier::Pump) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_start_carried_before_the_key_it_follows_lets_the_key_steer_drift() {
    let _one = one_at_a_time();
    if let Some(result) = the_key_between_stop_and_start_is_released(Carrier::EdgesFirst) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        assert!(
            why.contains("pressed while stopped steered Drift"),
            "refused for another reason: {why}"
        );
    }
}

/// Offers the held posts in order, a `None` being the stop, until the mount
/// refuses one: the carrier `backpressure_then_stop(true)` seeds.
fn offer(
    held: &mut std::collections::VecDeque<Option<Posted<DeviceEvent>>>,
    handle: &mut exact_game_mount::Handle<DeviceEvent, exact_game_android::Lease<()>>,
    wall: u64,
) {
    while let Some(front) = held.pop_front() {
        match front {
            Some(post) => {
                if let Err(unsent) = handle.input(post) {
                    held.push_front(Some(unsent.value));
                    return;
                }
            }
            None => handle.stop(exact_game_host::WallTime(wall)).unwrap(),
        }
    }
}

/// With the display withholding updates, so that no tick makes room, a
/// focused Drift is given 240 key events over six batches, past the 64 its
/// queue holds, and then stops. The inputs waiting for room stay within twice
/// the queue, and the stop saves at once, with the inputs the world had no
/// room for dropped and counted. `holding` seeds the carrier that holds every
/// input it was refused, in order, ahead of the stop.
fn backpressure_then_stop(holding: bool) -> Option<Result<(), String>> {
    use exact_game_host::MAX_INPUTS;
    let game = drift();
    let display = Display::default();
    let withheld = display.withheld.clone();
    let (executor, device) = match vulkan_with(display) {
        Ok(opened) => opened,
        Err(why) => {
            eprintln!("backpressure: not run, no Vulkan device: {why}");
            return None;
        }
    };
    let bundle = bundle(&game);
    let (dir, saves) = saves(&format!("backpressure-{holding}"));
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let options = Options {
        read: false,
        ..Options::default()
    };
    let mut run = open(&game, &bundle, host, device, options).unwrap();
    run.until(5_000, |run| run.readings.counts().0 > 0).unwrap();
    focus(&mut run);
    // No frame is drawn from here, so no tick makes room.
    withheld.store(true, Ordering::SeqCst);
    let frames = run.tally.frames.load(Ordering::SeqCst);
    let at = run.now().1;
    let mut held = std::collections::VecDeque::new();
    let mut most = 0;
    for batch in 0..6u64 {
        let stamps = (batch * 40..batch * 40 + 40).map(|n| (n % 2 == 0, at + n));
        if holding {
            for (down, at) in stamps {
                let event = DeviceEvent::Key("KeyD".into(), down);
                held.push_back(Some(Posted::Device {
                    at: HostTime(at),
                    event,
                }));
            }
            offer(&mut held, &mut run.handle, 0);
            most = most.max(held.len());
            continue;
        }
        for (down, at) in stamps {
            let phase = if down { Phase::Down } else { Phase::Up };
            assert!(run.main.input(key(KEY_D, phase, at)));
        }
        let drained = run.frame.drain();
        run.pump.apply(drained, &mut run.handle).unwrap();
        run.pump.settle(&run.handle).unwrap();
        most = most.max(run.pump.waiting());
    }
    let (wall, now) = run.now();
    let stopped = Instant::now();
    if holding {
        held.push_back(None);
    } else {
        assert!(run.main.lifecycle(Lifecycle::Stop, wall, now));
    }
    let mut saved = None;
    for _ in 0..3 {
        offer(&mut held, &mut run.handle, wall);
        if let Err(Refusal(why)) = run.turn() {
            saved = Some(Err(why));
            break;
        }
        if reopened(&dir).read_latest().is_some() {
            saved = Some(Ok(stopped.elapsed()));
            break;
        }
    }
    let (dropped, refused) = (run.pump.dropped(), run.pump.refused_presses());
    let drawn = run.tally.frames.load(Ordering::SeqCst) - frames;
    drop(run);
    let _ = std::fs::remove_dir_all(dir);
    println!(
        "{most} waited at most, {dropped} dropped, {refused} presses refused, \
         {drawn} frames drawn, saved {saved:?}"
    );
    let mut failures = vec![];
    if drawn > 1 {
        failures.push(format!("{drawn} frames drawn with the display withheld"));
    }
    if most > 2 * MAX_INPUTS {
        failures.push(format!("{most} inputs waited for room"));
    }
    match saved {
        Some(Ok(took)) if took <= Duration::from_millis(500) => {}
        other => failures.push(format!("the stop saved {other:?}")),
    }
    if !holding && dropped == 0 {
        failures.push("no input was dropped: the world's room was not exceeded".into());
    }
    Some(if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    })
}

#[test]
fn inputs_past_the_worlds_room_wait_bounded_and_a_stop_saves_at_once() {
    let _one = one_at_a_time();
    if let Some(result) = backpressure_then_stop(false) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_carrier_that_holds_every_refused_input_grows_and_blocks_the_stop() {
    let _one = one_at_a_time();
    if let Some(result) = backpressure_then_stop(true) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        assert!(
            why.contains("waited for room") && why.contains("the stop saved None"),
            "refused for another reason: {why}"
        );
    }
}
