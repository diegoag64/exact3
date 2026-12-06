//! Drift and Grey Box on the Vulkan executor through the Android host (LLP
//! 1183.014 E3, S1): the shell's crossing hands a window to the pump, the mount
//! opens the game's `HostedWorld` on `AndroidFrameHost` and the executor's
//! surface, and the target's readback is the picture. On Linux the surface is
//! the executor's offscreen target. Each `seeded_` test is a failure the check
//! refuses. Where no Vulkan device opens, each check says it was not run.
#![cfg(target_os = "linux")]

mod hosted;

use exact_android_shell::{Input, KeySample, Lifecycle, Phase, PointerSample, WaitOutcome};
use exact_game_android::{
    detach_surface, AndroidSurfaceOps, AtomicSaveWriter, DetachDevice, FrameReading, Lease,
    VulkanSurface, SURFACE,
};
use exact_game_host::{Format, Refusal};
use exact_game_mount::{Closure, FrameHost};
use exact_gpu_device::SurfaceId;
use exact_gpu_vulkan::PacedVulkanDevice;
use hosted::*;
use std::time::{Duration, Instant};

/// Each game's first picture at 272 by 272 pixels: the SHA-256 of its RGBA8 bytes.
const DRIFT_PICTURE: &str = "c5469275d47c3375f0a53094006b706a6494abb4506ac4d5aa1311ef0492cc79";
const GREYBOX_PICTURE: &str = "aff8cd11841857f68975918f2b17883bb845a1264fabd0cdd67f7a6a60b850e6";

/// The frames each game only uploads before its first picture: none, since
/// each uploads in the frame that first draws.
const DRIFT_UPLOADS: usize = 0;
const GREYBOX_UPLOADS: usize = 0;

/// What a run saw by its first picture: the picture, the frame readings up
/// to it, and how many presents the display had taken (shown, or queued with
/// no time reported).
struct First {
    picture: Picture,
    readings: Vec<FrameReading>,
    presents: usize,
}

/// The `taken`th picture the display took in a run of `game` whose first
/// `skip` presents are skipped; none where no Vulkan device opens.
fn first_picture(
    game: &Game,
    options: Options<'_>,
    format: Option<Format>,
    taken: usize,
    skip: usize,
) -> Option<Result<First, Refusal>> {
    let (executor, device) = vulkan_or_skip(game.registered.name)?;
    let bundle = bundle(game);
    let (dir, saves) = saves(&format!("first-{}", game.registered.name));
    let skipping = Skipping {
        surface: VulkanSurface::default(),
        skip,
        asked: 0,
    };
    let host = host(executor, skipping, saves, 1);
    fn first<H: FrameHost<PacedVulkanDevice, Window = Lease<()>>>(
        mut run: Run<H>,
        taken: usize,
    ) -> Result<First, Refusal> {
        run.until(5_000, |run| run.pictures() > taken)?;
        Ok(First {
            picture: run.picture(taken),
            readings: run.readings.kept(),
            presents: run.tally.taken(),
        })
    }
    let result = match format {
        None => open(game, &bundle, host, device, options).and_then(|run| first(run, taken)),
        Some(format) => open(game, &bundle, Stating(host, format), device, options)
            .and_then(|run| first(run, taken)),
    };
    let _ = std::fs::remove_dir_all(dir);
    Some(result)
}

/// The picture is the pinned one, in the mount's format at the view's pixels,
/// and the readings count it: exactly `uploads` frames only uploaded before the
/// first that drew, every frame after drew, the display took at most as many
/// presents as frames drew, and each frame's time through its submission
/// covers the frame's own. `taken` is the index of the kept picture taken as
/// the first: zero but in a seed.
fn check_first_picture(
    game: &Game,
    pinned: &str,
    uploads: usize,
    options: Options<'_>,
    format: Option<Format>,
    (taken, skip): (usize, usize),
) -> Option<Result<(), String>> {
    let First {
        picture,
        readings,
        presents,
    } = match first_picture(game, options, format, taken, skip)? {
        Ok(found) => found,
        Err(Refusal(why)) => return Some(Err(why)),
    };
    let check = || {
        if picture.format != exact_gpu_device::Format::Rgba8Unorm {
            return Err(format!("the picture is {:?}, not RGBA8", picture.format));
        }
        if [picture.width, picture.height] != [WIDTH, HEIGHT] {
            return Err(format!(
                "the picture is {}x{}",
                picture.width, picture.height
            ));
        }
        if picture.digest != pinned {
            return Err(format!("the picture's digest is {}", picture.digest));
        }
        let drew = readings.iter().filter(|r| r.picture).count();
        let uploaded = readings.len() - drew;
        println!("{uploaded} uploads, {drew} drawn, {presents} presents taken");
        if readings.iter().take(uploads).any(|r| r.picture) || uploaded != uploads {
            return Err(format!(
                "{uploaded} frames only uploaded, not the first {uploads}: {readings:?}"
            ));
        }
        if presents == 0 || presents > drew {
            return Err(format!("{presents} presents taken of {drew} drawn"));
        }
        if readings.iter().any(|r| r.through_submit_ns < r.frame_ns) {
            return Err(format!("a submission ended before its frame: {readings:?}"));
        }
        Ok(())
    };
    Some(check())
}

#[test]
fn drifts_first_picture_through_the_android_host_is_its_pin() {
    let _one = one_at_a_time();
    if let Some(result) = check_first_picture(
        &drift(),
        DRIFT_PICTURE,
        DRIFT_UPLOADS,
        Options::default(),
        None,
        (0, 0),
    ) {
        result.unwrap();
    }
}

#[test]
fn grey_boxs_first_picture_through_the_android_host_is_its_pin() {
    let _one = one_at_a_time();
    let game = greybox();
    if let Some(result) = check_first_picture(
        &game,
        GREYBOX_PICTURE,
        GREYBOX_UPLOADS,
        Options::default(),
        None,
        (0, 0),
    ) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_host_stating_bgra_instead_of_the_android_format_is_refused() {
    let _one = one_at_a_time();
    let format = Some(Format::Bgra8Unorm);
    let Some(result) = check_first_picture(
        &drift(),
        DRIFT_PICTURE,
        DRIFT_UPLOADS,
        Options::default(),
        format,
        (0, 0),
    ) else {
        return;
    };
    let why = result.unwrap_err();
    assert!(
        why.contains("surface format or extent differs"),
        "refused for another reason: {why}"
    );
}

#[test]
fn seeded_a_later_drift_picture_taken_for_the_first_is_refused() {
    let _one = one_at_a_time();
    let options = Options::default();
    let Some(result) = check_first_picture(
        &drift(),
        DRIFT_PICTURE,
        DRIFT_UPLOADS,
        options,
        None,
        (2, 0),
    ) else {
        return;
    };
    assert!(result.unwrap_err().contains("digest"));
}

#[test]
fn seeded_a_skipped_first_present_is_not_taken_for_the_first_picture() {
    let _one = one_at_a_time();
    let options = Options::default();
    let Some(result) = check_first_picture(
        &drift(),
        DRIFT_PICTURE,
        DRIFT_UPLOADS,
        options,
        None,
        (0, 1),
    ) else {
        return;
    };
    let why = result.unwrap_err();
    assert!(why.contains("digest"), "refused for another reason: {why}");
}

#[test]
fn seeded_another_grey_box_is_refused_by_its_pin() {
    let _one = one_at_a_time();
    let options = Options {
        args: r#"{"more": 32}"#,
        ..Options::default()
    };
    let Some(result) = check_first_picture(
        &greybox(),
        GREYBOX_PICTURE,
        GREYBOX_UPLOADS,
        options,
        None,
        (0, 0),
    ) else {
        return;
    };
    assert!(result.unwrap_err().contains("digest"));
}

/// `AKEYCODE_D`, which the host's table names `KeyD`, bound to Drift's `right`.
const KEY_D: i32 = 32;
/// `AKEYCODE_W`, `KeyW`, which walks Grey box's capsule forward.
const KEY_W: i32 = 51;
/// A key code the host's table does not name, which the adapter drops.
const UNNAMED: i32 = 1_000;

fn key(code: i32) -> impl Fn(u64) -> Input {
    move |at_ns| {
        Input::Key(KeySample {
            device: 1,
            code,
            scan_code: 40,
            phase: Phase::Down,
            at_ns,
            repeat_count: 0,
        })
    }
}

/// A finger down at a point of the view; `primary` when it begins its gesture.
fn touch(primary: bool) -> impl Fn(u64) -> Input {
    move |at_ns| {
        Input::Pointer(PointerSample {
            id: if primary { 0 } else { 1 },
            phase: Phase::Down,
            at_ns,
            x_px: 100.0,
            y_px: 80.0,
            density: 1.0,
            primary,
        })
    }
}

/// The state hash at tick `at` of a run of `game` given focus and then
/// `input` from its first frame; none inside when the world rests before
/// that tick (no tick for a second), as Grey box does with nothing to do.
fn hash_with(game: &Game, input: Option<&dyn Fn(u64) -> Input>, at: u64) -> Option<Option<u64>> {
    let (executor, device) = vulkan_or_skip("input")?;
    let bundle = bundle(game);
    let (dir, saves) = saves(&format!(
        "input-{}-{}",
        game.registered.name,
        input.is_some()
    ));
    let options = Options {
        named: vec![at],
        read: false,
        ..Options::default()
    };
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let mut run = open(game, &bundle, host, device, options).unwrap();
    run.until(5_000, |run| run.readings.counts().0 > 0).unwrap();
    let (wall, now) = run.now();
    assert!(run.main.lifecycle(Lifecycle::Resume, wall, now));
    assert!(run.main.lifecycle(Lifecycle::WindowFocus(true), wall, now));
    if let Some(input) = input {
        assert!(run.main.input(input(run.now().1)));
    }
    let (mut last, mut since) = (run.last_tick(), Instant::now());
    while run.hash_at(at).is_none() && since.elapsed() < Duration::from_secs(1) {
        run.turn().unwrap();
        if run.last_tick() != last {
            (last, since) = (run.last_tick(), Instant::now());
        }
    }
    let hash = run.hash_at(at);
    // Each tick is read on its own (N14): numbered from one with none
    // skipped, timed, and hashed only where named.
    for (index, tick) in run.ticks.borrow().iter().enumerate() {
        assert_eq!(tick.tick_index, index as u64 + 1, "a tick was not read");
        assert!(tick.duration_ns > 0, "tick {} has no time", tick.tick_index);
        assert_eq!(tick.hash.is_some(), tick.tick_index == at);
    }
    drop(run);
    let _ = std::fs::remove_dir_all(dir);
    Some(hash)
}

/// An input the shell admits reaches the world through the adapter and the
/// translation to device events: at tick 40 the game's state differs from a
/// run without it, or the input carried a world that rests without it there.
fn check_input_reaches_the_world(
    game: Game,
    input: impl Fn(u64) -> Input,
) -> Option<Result<(), String>> {
    let with = hash_with(&game, Some(&input), 40)?;
    let without = hash_with(&game, None, 40)?;
    Some(match (with, without) {
        (Some(with), Some(without)) if with != without => Ok(()),
        (Some(_), None) => Ok(()),
        _ => Err(format!(
            "the input left the state as it was ({with:x?}, {without:x?})"
        )),
    })
}

#[test]
fn a_held_key_steers_drift_through_the_android_input_path() {
    let _one = one_at_a_time();
    if let Some(result) = check_input_reaches_the_world(drift(), key(KEY_D)) {
        result.unwrap();
    }
}

#[test]
fn a_held_key_walks_grey_box_through_the_android_input_path() {
    let _one = one_at_a_time();
    if let Some(result) = check_input_reaches_the_world(greybox(), key(KEY_W)) {
        result.unwrap();
    }
}

#[test]
fn a_touch_reaches_drifts_pointer_receipt_through_the_android_input_path() {
    let _one = one_at_a_time();
    if let Some(result) = check_input_reaches_the_world(drift(), touch(true)) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_key_the_host_cannot_name_never_reaches_the_world() {
    let _one = one_at_a_time();
    if let Some(result) = check_input_reaches_the_world(drift(), key(UNNAMED)) {
        assert!(result.unwrap_err().contains("left the state"));
    }
}

#[test]
fn seeded_a_key_the_host_cannot_name_leaves_grey_box_resting() {
    let _one = one_at_a_time();
    if let Some(result) = check_input_reaches_the_world(greybox(), key(UNNAMED)) {
        assert!(result.unwrap_err().contains("left the state"));
    }
}

#[test]
fn seeded_a_further_finger_with_no_gesture_never_reaches_the_world() {
    let _one = one_at_a_time();
    if let Some(result) = check_input_reaches_the_world(drift(), touch(false)) {
        assert!(result.unwrap_err().contains("left the state"));
    }
}

/// Resize, stop (a save), start, a window's end answered within its bound,
/// and a second mount restored from the envelope, which continues at the tick
/// after the save. `restore` gives the second mount its envelope.
fn lives_through_the_lifecycle(game: Game, restore: bool) -> Option<Result<(), String>> {
    let (executor, device) = vulkan_or_skip("lifecycle")?;
    let bundle = bundle(&game);
    let name = game.registered.name;
    let (dir, writer) = saves(&format!("life-{name}-{restore}"));
    let first = host(executor, VulkanSurface::default(), writer, 1);
    let mut run = open(&game, &bundle, first, device, Options::default()).unwrap();
    run.until(5_000, |run| run.pictures() > 0).unwrap();

    // The view's new size reaches the target before its next picture.
    assert!(run.main.update_facts(&run.window, raw(320, 240)));
    run.until(5_000, |run| {
        let pictures = run.pictures.borrow();
        pictures.iter().any(|p| [p.width, p.height] == [320, 240])
    })
    .unwrap();

    // Stop saves through the frame host's numbered envelope.
    let (wall, input) = run.now();
    assert!(run.main.lifecycle(Lifecycle::Stop, wall, input));
    let reopened = |dir: &std::path::Path| AtomicSaveWriter::open(dir, "game").unwrap();
    run.until(5_000, |_| reopened(&dir).read_latest().is_some())
        .unwrap();
    let saved_at = run.last_tick();
    let (wall, input) = run.now();
    assert!(run.main.lifecycle(Lifecycle::Start, wall, input));
    let before = run.pictures();
    run.until(5_000, |run| run.pictures() > before).unwrap();

    // The holder's end is answered once the mount has detached, within its bound.
    let main = run.main.clone();
    let window = run.window.clone();
    let holder = std::thread::spawn(move || {
        let began = Instant::now();
        let outcome = main.surface_destroyed(&window, 0);
        (outcome, began.elapsed())
    });
    while !holder.is_finished() {
        run.turn().unwrap();
    }
    let (outcome, waited) = holder.join().unwrap();
    assert_eq!(outcome, WaitOutcome::Completed);
    assert!(waited <= Duration::from_secs(1), "waited {waited:?}");
    assert_eq!(run.pump.held(), 0, "the shell's window is still held");
    drop(run);

    // A second mount opens on what the first saved.
    let kept = reopened(&dir).read_latest().unwrap();
    assert_eq!(reopened(&dir).last_written().mount_id, 1);
    let (executor, device) = vulkan().unwrap();
    let (dir2, writer) = saves(&format!("life-second-{name}-{restore}"));
    let next = host(executor, VulkanSurface::default(), writer, 2);
    let options = Options {
        kept: restore.then_some(&kept[..]),
        ..Options::default()
    };
    let mut second = open(&game, &bundle, next, device, options).unwrap();
    second.until(5_000, |run| run.last_tick() > 0).unwrap();
    let resumed = second.ticks.borrow()[0].tick_index;
    drop(second);
    for dir in [dir, dir2] {
        let _ = std::fs::remove_dir_all(dir);
    }
    Some(if resumed == saved_at + 1 {
        Ok(())
    } else {
        Err(format!(
            "the second mount began at tick {resumed}, not after the save at {saved_at}"
        ))
    })
}

#[test]
fn drift_lives_through_resize_stop_start_a_window_end_and_a_restore() {
    let _one = one_at_a_time();
    if let Some(result) = lives_through_the_lifecycle(drift(), true) {
        result.unwrap();
    }
}

#[test]
fn grey_box_lives_through_resize_stop_start_a_window_end_and_a_restore() {
    let _one = one_at_a_time();
    if let Some(result) = lives_through_the_lifecycle(greybox(), true) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_mount_that_loses_its_envelope_starts_over() {
    let _one = one_at_a_time();
    if let Some(result) = lives_through_the_lifecycle(drift(), false) {
        assert!(result.unwrap_err().contains("began at tick 1"));
    }
}

/// The device's generation ends at the third frame; the mount recovers on a
/// device of the next generation and draws again, unless `refuse` makes every
/// attach after the loss fail.
fn recovers_from_a_lost_device(refuse: bool) -> Option<Result<(), String>> {
    let game = drift();
    let (executor, device) = vulkan_or_skip("drift loss")?;
    let bundle = bundle(&game);
    let (dir, saves) = saves(&format!("loss-{refuse}"));
    let losing = Losing {
        surface: VulkanSurface::default(),
        at: 3,
        asked: 0,
        refuse_after: refuse,
    };
    let host = host(executor, losing, saves, 1);
    let result = open(&game, &bundle, host, device, Options::default())
        .and_then(|mut run| run.until(5_000, |run| run.pictures() >= 6));
    let _ = std::fs::remove_dir_all(dir);
    Some(result.map_err(|Refusal(why)| why))
}

#[test]
fn drift_draws_again_after_its_device_is_lost() {
    let _one = one_at_a_time();
    if let Some(result) = recovers_from_a_lost_device(false) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_surface_that_cannot_attach_after_a_loss_is_refused() {
    let _one = one_at_a_time();
    if let Some(result) = recovers_from_a_lost_device(true) {
        result.unwrap_err();
    }
}

/// The library's own loop (`Pump::drive`) on the frame thread, with the shell's
/// wake registered as the product registers it (`open`): Drift's first picture is
/// reported, and the Activity's end, posted from another thread, saves and
/// ends the loop.
#[test]
fn the_librarys_loop_draws_drift_and_ends_with_a_save_at_the_activitys_end() {
    let _one = one_at_a_time();
    let game = drift();
    let Some((executor, device)) = vulkan_or_skip("drive") else {
        return;
    };
    let bundle = bundle(&game);
    let (dir, saves) = saves("drive");
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let Run {
        mut mount,
        mut handle,
        main,
        mut frame,
        mut pump,
        ..
    } = open(&game, &bundle, host, device, Options::default()).unwrap();
    let pictured = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = pictured.clone();
    let activity = std::thread::spawn(move || {
        let began = Instant::now();
        while !seen.load(std::sync::atomic::Ordering::Acquire) {
            assert!(began.elapsed() < Duration::from_secs(10), "no picture");
            std::thread::sleep(Duration::from_millis(5));
        }
        let at = exact_gpu_vulkan::monotonic_ns();
        assert!(main.lifecycle(Lifecycle::Destroy, 1_000_000 + at, at));
    });
    let report = pictured.clone();
    let reported = move |_| report.store(true, std::sync::atomic::Ordering::Release);
    pump.drive(&mut mount, &mut frame, &mut handle, reported)
        .unwrap();
    activity.join().unwrap();
    assert!(pictured.load(std::sync::atomic::Ordering::Acquire));
    let kept = AtomicSaveWriter::open(&dir, "game").unwrap().read_latest();
    assert!(kept.is_some(), "the Activity's end saved nothing");
    drop(mount);
    let _ = std::fs::remove_dir_all(dir);
}

/// The executor's device, lost at the host's request when the surface's
/// detach is asked, so that the detach itself fails on a lost device.
struct LostInside<'a>(&'a mut PacedVulkanDevice);

impl DetachDevice for LostInside<'_> {
    fn is_lost(&self) -> bool {
        self.0.is_lost()
    }

    fn detach_surface(&mut self, id: SurfaceId) -> Result<(), String> {
        self.0.lose_device();
        self.0.detach_surface(id)
    }
}

/// The executor's surface, whose device is lost inside its detach. `seeded`
/// refuses the failed detach whatever the device's state after it.
struct DetachLoses {
    surface: VulkanSurface,
    attached: bool,
    seeded: bool,
}

impl AndroidSurfaceOps<PacedVulkanDevice> for DetachLoses {
    type Window = Lease<()>;
    fn attach(
        &mut self,
        d: &mut PacedVulkanDevice,
        w: &Self::Window,
        pixels: [u32; 2],
    ) -> Result<SurfaceId, Refusal> {
        let id = self.surface.attach(d, w, pixels)?;
        self.attached = true;
        Ok(id)
    }
    fn resize(&mut self, d: &mut PacedVulkanDevice, pixels: [u32; 2]) -> Result<(), Refusal> {
        self.surface.resize(d, pixels)
    }
    fn fits(&mut self, d: &mut PacedVulkanDevice, pixels: [u32; 2]) -> bool {
        self.surface.fits(d, pixels)
    }
    fn detach(&mut self, d: &mut PacedVulkanDevice) -> Result<Closure, Refusal> {
        if self.seeded {
            d.lose_device();
            d.detach_surface(SURFACE).map_err(Refusal)?;
            self.attached = false;
            return Ok(Closure::Released);
        }
        detach_surface(&mut self.attached, &mut LostInside(d))
    }
    fn close_lost(&mut self, d: &mut PacedVulkanDevice) {
        self.attached = false;
        self.surface.close_lost(d)
    }
}

/// Drift's device is lost inside the detach the view's end asks for: the end
/// is answered, the mount closes the lost generation, and on the view's next
/// window it draws again, on a device of the next generation. `seeded`
/// refuses the failed detach instead, which the check refuses.
fn a_loss_inside_the_detach(seeded: bool) -> Option<Result<(), String>> {
    let game = drift();
    let (executor, device) = vulkan_or_skip("detach loss")?;
    let bundle = bundle(&game);
    let (dir, saves) = saves(&format!("detach-loss-{seeded}"));
    let surface = DetachLoses {
        surface: VulkanSurface::default(),
        attached: false,
        seeded,
    };
    let host = host(executor, surface, saves, 1);
    let options = Options {
        read: false,
        ..Options::default()
    };
    let mut run = open(&game, &bundle, host, device, options).unwrap();
    let mut ended = || -> Result<(), Refusal> {
        run.until(5_000, |run| run.tally.taken() > 0)?;
        let (main, window) = (run.main.clone(), run.window.clone());
        let holder = std::thread::spawn(move || main.surface_destroyed(&window, 0));
        while !holder.is_finished() {
            run.turn()?;
        }
        let outcome = holder.join().unwrap();
        if outcome != WaitOutcome::Completed {
            return Err(Refusal(format!("the end was answered {outcome:?}")));
        }
        let taken = run.tally.taken();
        let now = exact_gpu_vulkan::monotonic_ns();
        run.main
            .open_window((), raw(WIDTH, HEIGHT), now, now)
            .ok_or_else(|| Refusal("the crossing refused the next window".into()))?;
        run.until(5_000, |run| run.tally.taken() > taken)
    };
    let result = ended();
    drop(run);
    let _ = std::fs::remove_dir_all(dir);
    Some(result.map_err(|Refusal(why)| why))
}

#[test]
fn a_device_lost_inside_the_detach_closes_its_generation_and_draws_again() {
    let _one = one_at_a_time();
    if let Some(result) = a_loss_inside_the_detach(false) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_detach_that_refuses_a_loss_inside_it_fails_the_mount() {
    let _one = one_at_a_time();
    if let Some(result) = a_loss_inside_the_detach(true) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        // The failed detach's own error reaches the mount as a refusal.
        assert!(
            why.contains("released this Vulkan generation"),
            "refused for another reason: {why}"
        );
    }
}
