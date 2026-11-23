//! The window's display with no GPU and no window: what became of each
//! submission, a lost surface made again or not, and the surfaces given back. The
//! display's own code runs over a device double that answers each submission by
//! its identity. Each `seeded_` test is a failure a check refuses.
mod common;

use common::*;
use exact_game_native::{Display, Event, Host, Next, Note, Seed, Side, World, VIEW};
use exact_gpu_device::{Command as Do, Frame, Handle, Kind, PresentTarget, SurfaceId};
use exact_gpu_wgpu::Presented;
use std::sync::{mpsc, Arc, Mutex};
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

fn frame(commands: Vec<Do>) -> Frame {
    Frame {
        commands,
        bytes: vec![],
    }
}

fn present() -> Do {
    let (surface, texture) = (SurfaceId(0), Handle::new(0, 1));
    Do::Present {
        target: PresentTarget::Surface { surface, texture },
    }
}

/// A submission that presents nothing, as one that makes the next frame's target.
fn quiet() -> Do {
    Do::Destroy(Kind::Texture, Handle::new(1, 1))
}

// A submission's outcome is that submission's.

fn outcomes(seed: Option<Seed>) -> Check {
    let (mut gpu, board, notes, surfaces) = panel(0u32, seed);
    board.lock().unwrap().outcomes.extend([Presented::Again]);
    let steps = [
        (
            "a present the window did not take",
            frame(vec![present()]),
            "Again",
        ),
        (
            "a submission with no present after it",
            frame(vec![quiet()]),
            "Done(None)",
        ),
        (
            "a present the window took",
            frame(vec![quiet(), present()]),
            "Done(None)",
        ),
    ];
    for (what, frame, want) in steps {
        let shown = format!("{:?}", gpu.show(frame, false)?);
        ensure!(shown == want, "{what} was {shown}, not {want}");
    }
    // Pixels read back from a present the window lost are not a present.
    board.lock().unwrap().outcomes.extend([Presented::Lost]);
    let shown = format!("{:?}", gpu.show(frame(vec![present()]), true)?);
    ensure!(
        shown == "Again",
        "a readback of a present to a lost surface was {shown}"
    );
    ensure!(
        notes.try_iter().any(|n| n == Note::Renew),
        "a lost surface asked for none"
    );
    surfaces.lock().unwrap().made = Some(Ok(1));
    ensure!(gpu.ready()?, "a surface made again was not taken");
    let shown = format!("{:?}", gpu.show(frame(vec![present()]), true)?);
    ensure!(
        shown == "Done(Some([0, 0, 0, 0]))",
        "a readback of a present shown was {shown}"
    );
    Ok(())
}

#[test]
fn a_submissions_outcome_is_its_own_and_pixels_are_apart_from_it() {
    outcomes(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_outcome_read_from_an_earlier_present_is_refused() {
    refused(
        outcomes(Some(Seed::StaleOutcome)),
        "a submission with no present after it was Again",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_pixels_read_back_taken_as_a_present_is_refused() {
    refused(
        outcomes(Some(Seed::ReadbackDone)),
        "to a lost surface was Done",
    );
}

// A lost surface: nothing is presented until the new one arrives, retired
// surfaces are dropped as they are retired, and one that cannot be made stops
// the world with the reason.

const TICK: Duration = Duration::from_nanos(16_666_667);

/// The fixture at rest on `display`.
fn still(
    seed: Option<Seed>,
    display: Box<dyn exact_game_native::Display>,
) -> Result<World<Drift>, String> {
    let options = drift(DriftArgs {
        rest: true,
        ..DriftArgs::default()
    });
    let mut host = Host::seeded_new(options.start, seed)?;
    host.attach(VIEW, [544.0, 544.0], 1.0)?;
    World::new(host, options.bindings, display)
}

fn settle(world: &mut World<Drift>, now: &mut Duration) -> Check {
    for _ in 0..120 {
        *now += TICK;
        if world.turn(*now)? == Next::Wait {
            return Ok(());
        }
    }
    Err("the world did not come to rest".into())
}

/// Loses the surface at the next present, and turns until the world asks for one.
fn lose(
    world: &mut World<Drift>,
    now: &mut Duration,
    board: &Arc<Mutex<Board>>,
    notes: &mpsc::Receiver<Note>,
) -> Check {
    world.apply(Event::Size([544, 544], 1.0))?;
    settle(world, now)?;
    let asked = notes.try_iter().filter(|n| *n == Note::Renew).count();
    ensure!(
        asked == 1 && board.lock().unwrap().lost,
        "a lost surface asked for {asked} surfaces"
    );
    Ok(())
}

fn renewals(seed: Option<Seed>) -> Check {
    let surface = Arc::new(());
    let (gpu, board, notes, surfaces) = panel(surface.clone(), seed);
    let (events, rx) = mpsc::channel();
    let mut side = Side::new(events, None, surfaces, ());
    side.seed = seed;
    let mut world = still(seed, Box::new(gpu))?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now)?;
    for renewal in 1..=3 {
        board.lock().unwrap().outcomes.push_back(Presented::Lost);
        lose(&mut world, &mut now, &board, &notes)?;
        // An input between the loss and the new surface presents nothing.
        let presents = board.lock().unwrap().presents;
        world.apply(Event::Key("KeyD".into(), true))?;
        world.apply(Event::Key("KeyD".into(), false))?;
        settle(&mut world, &mut now)?;
        let after = board.lock().unwrap().presents;
        ensure!(
            after == presents,
            "{} frames were presented while the surface was made again",
            after - presents
        );
        // The main thread makes one; the frame owed is presented once.
        side.renewed(Ok(surface.clone()));
        for event in rx.try_iter() {
            world.apply(event)?;
        }
        let shown = board.lock().unwrap().shown;
        settle(&mut world, &mut now)?;
        let paid = board.lock().unwrap().shown - shown;
        ensure!(
            paid == 1,
            "a frame owed to a renewed surface was presented {paid} times"
        );
        for note in notes.try_iter() {
            side.note(&note);
        }
        // The panel's surface, this check's and the shared one's: no surface retired is kept.
        let held = Arc::strong_count(&surface) - 1;
        ensure!(
            held == 1,
            "after {renewal} renewals the main thread holds {held} surfaces"
        );
    }
    board.lock().unwrap().outcomes.push_back(Presented::Lost);
    lose(&mut world, &mut now, &board, &notes)?;
    side.renewed(Err("the window is gone; fix: open it again".into()));
    for event in rx.try_iter() {
        world.apply(event)?;
    }
    now += TICK;
    let stopped = world.turn(now);
    ensure!(
        stopped
            .as_ref()
            .is_err_and(|e| e.contains("the window is gone")),
        "a surface that could not be made left the world at {stopped:?}"
    );
    Ok(())
}

#[test]
fn a_lost_surface_presents_nothing_until_renewed_and_one_never_made_stops_the_world() {
    renewals(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_renewal_cleared_by_an_input_is_refused() {
    refused(
        renewals(Some(Seed::RenewsUnasked)),
        "a present to a surface being replaced",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_failed_renewal_kept_on_the_main_thread_is_refused() {
    refused(
        renewals(Some(Seed::RenewalFailureKept)),
        "could not be made left the world at Ok",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_retired_surfaces_kept_until_teardown_are_refused() {
    refused(
        renewals(Some(Seed::RetiredKept)),
        "after 1 renewals the main thread holds 2",
    );
}
