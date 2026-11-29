//! The native host's checks drawn on this machine's GPU with no window (items 2,
//! 3, 7 and 8 of its acceptance). Where the machine has no adapter, each test says
//! it is not run, by name. Each `seeded_` test is a failure a check refuses.
#![cfg(not(target_arch = "wasm32"))]
mod common;

use common::*;
use exact_game_core::Game;
use exact_game_native::{
    held, Command, Display, Event, Gpu, Next, Options, Seed, Shown, World, VIEW,
};
use exact_gpu_device::Frame;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Check = Result<(), String>;

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

#[cfg(debug_assertions)]
fn refused(check: Check, why: &str) {
    let error = check.expect_err("the seeded failure was not refused");
    assert!(error.contains(why), "refused for another reason: {error}");
}

/// The tolerance, stated before the run: for each sprite colour, the pixels read
/// back are within 2 % of the pixels the report gives it, plus half its
/// rectangles' perimeter, plus 8.
fn agrees(picture: &[u8], drawn: &held::Drawn, colours: &[[u8; 4]]) -> Check {
    let [width, height] = drawn.report.pixels;
    ensure!(
        picture.len() == (width * height * 4) as usize,
        "the picture is not the view's size {width}x{height}"
    );
    let mut counts = BTreeMap::new();
    for pixel in picture.chunks_exact(4) {
        *counts
            .entry([pixel[0], pixel[1], pixel[2], pixel[3]])
            .or_insert(0i64) += 1;
    }
    let areas = common::areas(&drawn.report);
    let mut seen = 0;
    for colour in colours {
        let (reported, perimeter) = areas.get(colour).map_or((0, 0.0), |(p, q)| (*p as i64, *q));
        let read = counts.get(colour).copied().unwrap_or(0);
        let band = 0.02 * reported as f32 + perimeter / 2.0 + 8.0;
        let within = ((read - reported).abs() as f32) <= band;
        ensure!(
            within,
            "colour {colour:?}: {read} pixels drawn, the report gives {reported} (band {band})"
        );
        seen += i64::from(reported > 0);
    }
    ensure!(seen >= 1, "the report shows {seen} of the sprite colours");
    Ok(())
}

/// Runs a held command, then writes its screenshot, and reads both back.
fn picture<G: Game>(
    options: &Options<G>,
    command: &Command,
    colours: &[[u8; 4]],
) -> Result<held::Drawn, String> {
    let (mut world, drawn) = held::run(options, command)?;
    held::write(command, &mut world, &drawn)?;
    let picture = drawn.picture.clone().ok_or("no picture was read back")?;
    agrees(&picture, &drawn, colours)?;
    let (size, shot) = unpng(&std::fs::read(command.screenshot.as_ref().unwrap()).unwrap());
    ensure!(
        size == drawn.report.pixels && shot == picture,
        "the screenshot is not the picture"
    );
    Ok(drawn)
}

fn drift_picture(seed: Option<Seed>) -> Check {
    let screenshot = Some(scratch(&format!("drift-{seed:?}.png")));
    let command = Command {
        screenshot,
        size: Some([272.0, 272.0]),
        scale: Some(2.0),
        seed,
        ..held(60)
    };
    picture(
        &drift(DriftArgs::default()),
        &command,
        &exact_game_drift::COLOURS,
    )
    .map(drop)
}

/// The report's painter bounds a layer's depth as the GPU does: a look on the near
/// plane stays on it, tied with the layers above, and every layer ties on the far one.
#[test]
fn the_report_paints_a_layer_on_a_plane_where_the_gpu_draws_it() {
    for layer in [1, 5, 127, 200] {
        assert_eq!(depth_2d(1.0, layer), 1.0, "layer {layer} on the near plane");
        assert_eq!(depth_2d(0.0, layer), 0.0, "layer {layer} on the far plane");
        assert!(depth_2d(0.5, layer) > depth_2d(0.5, layer - 1).min(0.5));
    }
    assert!(
        depth_2d(1.0, -1) < 1.0,
        "a negative layer leaves the near plane"
    );
    assert!(
        depth_2d(1.5, 1) > 1.5,
        "a look past the near plane stays past it"
    );
}

#[test]
fn two_the_fixtures_picture_is_its_report_and_the_screenshot_is_that_picture() {
    if adapter("two_the_fixtures_picture_is_its_report_and_the_screenshot_is_that_picture") {
        drift_picture(None).unwrap();
        let screenshot = Some(scratch("lantern.png"));
        let colours = [
            [90, 170, 220, 255],
            [255, 205, 75, 255],
            [65, 58, 72, 255],
            [205, 190, 215, 255],
        ];
        let drawn = picture(
            &lantern(),
            &Command {
                screenshot,
                ..held(600)
            },
            &colours,
        )
        .unwrap();
        assert_eq!(drawn.hash, LANTERN_PIN);
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_two_a_target_made_in_points_is_refused() {
    if adapter("seeded_two_a_target_made_in_points_is_refused") {
        drift_picture(Some(Seed::TargetInPoints)).unwrap_err();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_two_a_screenshot_upside_down_is_refused() {
    if adapter("seeded_two_a_screenshot_upside_down_is_refused") {
        refused(
            drift_picture(Some(Seed::ScreenshotFlipped)),
            "not the picture",
        );
    }
}

// 3. Pictures repeat; 7. the picture follows a resize and a scale change.

const SCRIPT: &str = "0 draw 0.5
10 key KeyD down
20 pointer 100 80 down
22 pointer 100 80 up
25 key KeyD up
30 size 400x300 1
30 draw 0.25
40 size 400x300 2
45 draw 0.75
";

fn repeats(seed: Option<Seed>) -> Check {
    let input = scratch("repeat.txt");
    std::fs::write(&input, SCRIPT).unwrap();
    let mut runs = vec![];
    for run in 0..2 {
        let screenshot = scratch(&format!("repeat-{run}-{seed:?}.png"));
        let command = Command {
            input: Some(input.clone()),
            screenshot: Some(screenshot.clone()),
            seed,
            ..held(60)
        };
        let drawn = picture(
            &drift(DriftArgs::default()),
            &command,
            &exact_game_drift::COLOURS,
        )?;
        ensure!(
            drawn.report.pixels == [800, 600],
            "after the script the view is {:?} pixels",
            drawn.report.pixels
        );
        runs.push((drawn.frames, std::fs::read(screenshot).unwrap()));
    }
    ensure!(
        runs[0].0 == runs[1].0,
        "two runs of one script drew different frames: {:?} and {:?}",
        runs[0].0,
        runs[1].0
    );
    ensure!(
        runs[0].1 == runs[1].1,
        "two runs of one script wrote different screenshots"
    );
    Ok(())
}

#[test]
fn three_two_held_runs_of_one_script_draw_the_same_frames_and_screenshots() {
    if adapter("three_two_held_runs_of_one_script_draw_the_same_frames_and_screenshots") {
        repeats(None).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_three_a_phase_from_the_wall_clock_is_refused() {
    if adapter("seeded_three_a_phase_from_the_wall_clock_is_refused") {
        refused(repeats(Some(Seed::WallPhase)), "different frames");
    }
}

// 8. Loss and recovery; a lost surface; a recovery that fails once.

/// What goes wrong at the next present.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Trouble {
    Nothing,
    /// The device is lost, as a test can lose it.
    Loss,
    /// The device is lost as a driver loses it, and the first recovery fails.
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    LossFailingOnce,
}

/// The GPU display, with every presented picture read back and trouble on request.
struct Lossy {
    gpu: Gpu,
    trouble: Arc<Mutex<Trouble>>,
    pictures: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Display for Lossy {
    fn compiles_source(&self) -> bool {
        self.gpu.compiles_source()
    }
    fn show(&mut self, frame: Frame, _: bool) -> Result<Shown, String> {
        let presents = frame
            .commands
            .iter()
            .any(|c| matches!(c, exact_gpu_device::Command::Present { .. }));
        let mut trouble = self.trouble.lock().unwrap();
        let trouble = match presents {
            true => std::mem::replace(&mut *trouble, Trouble::Nothing),
            false => Trouble::Nothing,
        };
        match trouble {
            Trouble::Loss => self.gpu.device().simulate_loss(),
            Trouble::LossFailingOnce => {
                self.gpu.lose_physically();
                #[cfg(debug_assertions)]
                self.gpu.device().fail_recovery_once();
            }
            _ => {}
        }
        let shown = self.gpu.show(frame, true)?;
        match shown {
            Shown::Done(Some(picture)) => {
                self.pictures.lock().unwrap().push(picture);
                Ok(Shown::Done(None))
            }
            shown => Ok(shown),
        }
    }
    fn resize(&mut self, pixels: [u32; 2]) -> Result<(), String> {
        self.gpu.resize(pixels)
    }
    fn paced(&self) -> bool {
        false
    }
    fn describe(&self) -> String {
        self.gpu.describe()
    }
}

fn loss(trouble: Trouble, seed: Option<Seed>) -> Check {
    let options = drift(DriftArgs {
        rest: true,
        ..DriftArgs::default()
    });
    let mut session = options.start.session(seed)?;
    session.attach(VIEW, [544.0, 544.0], 1.0)?;
    let (cause, pictures) = (
        Arc::new(Mutex::new(Trouble::Nothing)),
        Arc::new(Mutex::new(vec![])),
    );
    let mut gpu = Gpu::offscreen([544, 544])?;
    gpu.seed = seed;
    let display = Lossy {
        gpu,
        trouble: cause.clone(),
        pictures: pictures.clone(),
    };
    let mut world = World::new(session, options.bindings, Box::new(display))?.seeded(seed);
    let (mut now, step) = (Duration::ZERO, Duration::from_nanos(16_666_667));
    let mut settle = |world: &mut World| -> Check {
        for _ in 0..60 {
            now += step;
            if world.turn(now)? == Next::Wait {
                return Ok(());
            }
        }
        Err("the world did not come to rest".into())
    };
    settle(&mut world)?;
    let before = pictures
        .lock()
        .unwrap()
        .last()
        .cloned()
        .ok_or("nothing was drawn")?;
    *cause.lock().unwrap() = trouble;
    world.apply(Event::Size([544, 544], 1.0))?;
    let drawn = pictures.lock().unwrap().len();
    settle(&mut world)?;
    let after = pictures.lock().unwrap();
    ensure!(
        after.len() > drawn,
        "no picture returned after the {trouble:?}"
    );
    ensure!(
        after.last() == Some(&before),
        "the picture after the {trouble:?} differs from the one before"
    );
    Ok(())
}

#[test]
fn eight_a_lost_device_recovers_and_draws_the_same_picture() {
    if adapter("eight_a_lost_device_recovers_and_draws_the_same_picture") {
        loss(Trouble::Loss, None).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_eight_a_recovery_without_a_rebuild_is_refused() {
    if adapter("seeded_eight_a_recovery_without_a_rebuild_is_refused") {
        refused(
            loss(Trouble::Loss, Some(Seed::RebuildSkipped)),
            "stale generation",
        );
    }
}

/// A forced recovery failure is a development build's alone.
#[cfg(debug_assertions)]
#[test]
fn a_recovery_that_fails_once_is_tried_again_and_draws_the_same_picture() {
    let test = "a_recovery_that_fails_once_is_tried_again_and_draws_the_same_picture";
    if adapter(test) {
        loss(Trouble::LossFailingOnce, None).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_recovery_that_gives_up_at_its_first_failure_is_refused() {
    if adapter("seeded_a_recovery_that_gives_up_at_its_first_failure_is_refused") {
        refused(
            loss(Trouble::LossFailingOnce, Some(Seed::RecoveryGivesUp)),
            "forced recovery failure",
        );
    }
}

// A device lost at a wait for the display, before the turn reads input, is
// recovered by the turn's draw, and the picture after it is the one an unbroken
// run shows at the same time, shown once.

/// Each picture shown, and when.
type Pictures = Vec<(Duration, Vec<u8>)>;

/// The GPU display, read back at every present, whose device is lost at the
/// `lose_at`-th acquire.
struct AtAcquire {
    gpu: Gpu,
    lose_at: u32,
    now: Now,
    pictures: Arc<Mutex<Pictures>>,
}

impl Display for AtAcquire {
    fn compiles_source(&self) -> bool {
        self.gpu.compiles_source()
    }
    fn show(&mut self, frame: Frame, _: bool) -> Result<Shown, String> {
        match self.gpu.show(frame, true)? {
            Shown::Done(Some(picture)) => {
                let now = *self.now.lock().unwrap();
                self.pictures.lock().unwrap().push((now, picture));
                Ok(Shown::Done(None))
            }
            shown => Ok(shown),
        }
    }
    fn ready(&mut self) -> Result<bool, String> {
        self.gpu.ready()
    }
    fn resize(&mut self, pixels: [u32; 2]) -> Result<(), String> {
        self.gpu.resize(pixels)
    }
    fn paced(&self) -> bool {
        false
    }
    fn acquire(&mut self) -> Result<exact_gpu_wgpu::Presented, String> {
        self.lose_at = self.lose_at.saturating_sub(1);
        if self.lose_at == 1 {
            self.gpu.device().simulate_loss();
        }
        self.gpu.acquire()
    }
    fn release(&mut self) -> Result<(), String> {
        self.gpu.release()
    }
    fn configured(&self) -> u64 {
        self.gpu.configured()
    }
    fn describe(&self) -> String {
        self.gpu.describe()
    }
}

/// The pictures a world shows in 0.4 s at 50 frames a second, its device lost
/// at the `lose_at`-th acquire (none at 0).
fn pictures(rest: bool, lose_at: u32, seed: Option<Seed>) -> Result<Pictures, String> {
    let options = drift(DriftArgs {
        rest,
        ..DriftArgs::default()
    });
    let mut session = options.start.session(seed)?;
    session.attach(VIEW, [544.0, 544.0], 1.0)?;
    let time = Simulated::new(Duration::from_millis(400), vec![]);
    let mut gpu = Gpu::offscreen([544, 544])?;
    gpu.seed = seed;
    let pictures = Arc::new(Mutex::new(vec![]));
    let display = AtAcquire {
        gpu,
        lose_at: lose_at + 1,
        now: time.now.clone(),
        pictures: pictures.clone(),
    };
    let mut world = World::new(session, options.bindings, Box::new(display))?.seeded(seed);
    world.apply(Event::Period(Duration::from_millis(20)))?;
    world.session.advance(1)?;
    let (_events, rx) = std::sync::mpsc::channel();
    match world.run_by(rx, time) {
        exact_game_native::Note::Closed(_) => {}
        note => return Err(format!("the world ended with {note:?}")),
    }
    let pictures = std::mem::take(&mut *pictures.lock().unwrap());
    Ok(pictures)
}

/// At rest, the run lost shows its first picture and the same repaint, once;
/// moving, it shows the unbroken run's pictures at the same times, less the one
/// its recovering turn did not show.
fn lost_at_acquire(rest: bool, seed: Option<Seed>) -> Check {
    let unbroken = pictures(rest, 0, seed)?;
    let lost = pictures(rest, [6, 2][usize::from(rest)], seed)?;
    let (shown, want) = (lost.len(), [unbroken.len() - 1, 2][usize::from(rest)]);
    ensure!(
        shown == want,
        "the run whose device was lost at an acquire showed {shown} pictures, not {want}"
    );
    for (at, picture) in &lost {
        let same = match rest {
            true => Some(&unbroken[0]),
            false => unbroken.iter().find(|u| u.0 == *at),
        };
        ensure!(
            same.is_some_and(|u| u.1 == *picture),
            "the picture shown at {at:?} after the device was lost differs from the unbroken run's"
        );
    }
    Ok(())
}

#[test]
fn a_device_lost_at_the_acquire_draws_the_same_picture_once() {
    if adapter("a_device_lost_at_the_acquire_draws_the_same_picture_once") {
        lost_at_acquire(true, None).unwrap();
        lost_at_acquire(false, None).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_device_lost_at_the_acquire_that_stops_the_world_or_skips_the_rebuild_is_refused() {
    let test =
        "seeded_a_device_lost_at_the_acquire_that_stops_the_world_or_skips_the_rebuild_is_refused";
    if adapter(test) {
        let seed = Some(Seed::AcquireLossStops);
        refused(lost_at_acquire(true, seed), "the device is lost");
        refused(lost_at_acquire(false, seed), "the device is lost");
        let seed = Some(Seed::RebuildSkipped);
        refused(lost_at_acquire(true, seed), "stale generation");
    }
}

// 15 (of the fixes). Only a missing adapter skips a GPU test.

#[test]
fn a_device_that_cannot_be_made_where_an_adapter_is_fails_rather_than_skips() {
    let test = "a_device_that_cannot_be_made_where_an_adapter_is_fails_rather_than_skips";
    if gpu_adapter().is_none() {
        return eprintln!("NOT RUN: {test}: this machine has no adapter");
    }
    let made = std::panic::catch_unwind(|| {
        gpu_or_skip(test, || {
            Err("device request refused; fix: lower requirements".into())
        })
    });
    assert!(
        made.is_err(),
        "a device error was taken for a missing adapter"
    );
}
