//! The native host's world loop with no GPU and no window: a repaint owed until a
//! frame is presented, a covered window, the display's pace, the main thread's
//! pointer and teardown, and what a loop costs at rest. Each `seeded_` test is a
//! failure a check refuses.
mod common;

use common::*;
use exact_game_core::PointerPhase;
use exact_game_core::{Game, Registration};
use exact_game_input::PointerButton;
use exact_game_native::{shared, Display, Event, Gpu, Host, Next, Note, Renewal, Seed, Side};
use exact_game_native::{Summary, World, VIEW};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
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

const TICK: Duration = Duration::from_nanos(16_666_667);
const STILL: DriftArgs = DriftArgs {
    bodies: 64,
    rest: true,
    panic_at: 0,
};

fn world(
    args: DriftArgs,
    seed: Option<Seed>,
    display: Box<dyn Display>,
) -> Result<World<Drift>, String> {
    world_of(drift(args), seed, display)
}

fn world_of<G: Game>(
    options: exact_game_native::Options<G>,
    seed: Option<Seed>,
    display: Box<dyn Display>,
) -> Result<World<G>, String> {
    let mut host = Host::seeded_new(options.start, seed)?;
    host.attach(VIEW, [544.0, 544.0], 1.0)?;
    World::new(host, options.bindings, display)
}

/// Runs a world in simulated time until `time` closes it.
fn simulate<G: Game>(world: World<G>, time: Simulated) -> Result<Summary, String> {
    let (_events, rx) = mpsc::channel();
    match world.run_by(rx, time) {
        Note::Closed(summary) => Ok(summary),
        note => Err(format!("the world ended with {note:?}")),
    }
}

/// Turns until the world rests, at most a second of turns; the turns' answers.
fn settle(world: &mut World<Drift>, now: &mut Duration) -> Result<Vec<Next>, String> {
    let mut turns = vec![];
    for _ in 0..60 {
        *now += TICK;
        turns.push(world.turn(*now)?);
        if turns.last() == Some(&Next::Wait) {
            return Ok(turns);
        }
    }
    Err(format!("the world did not come to rest: {turns:?}"))
}

/// The same size again: the view's target is made again and a frame is wanted.
fn touch(world: &mut World<Drift>) -> Check {
    world.apply(Event::Size([544, 544], 1.0))
}

// 1 (of the fixes). A frame that did not reach the screen is owed until one does.

fn owed(seed: Option<Seed>) -> Check {
    let count = Count::default();
    let mut world = world(STILL, seed, Box::new(count.clone()))?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now)?;
    let shown = count.presented();
    count.missed.store(1, Ordering::SeqCst);
    touch(&mut world)?;
    let turns = settle(&mut world, &mut now)?;
    let paid = count.presented() - shown;
    ensure!(
        paid == 1,
        "a repaint owed after a frame that was not shown was presented {paid} times ({turns:?})"
    );
    ensure!(
        matches!(turns[0], Next::Sleep(_)),
        "a frame that was not shown was followed by {turns:?}"
    );
    let submitted = count.frames();
    for turn in 0..120 {
        world.apply(Event::Redraw)?;
        now += TICK;
        let next = world.turn(now)?;
        ensure!(
            next == Next::Wait,
            "redraw {turn} of a shown frame gave {next:?}"
        );
    }
    ensure!(
        count.frames() == submitted,
        "redraws of a shown frame submitted {} frames",
        count.frames() - submitted
    );
    Ok(())
}

#[test]
fn a_repaint_is_owed_until_a_frame_is_presented_and_paid_once() {
    owed(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_frame_taken_as_shown_when_it_was_not_is_refused() {
    refused(owed(Some(Seed::PresentAssumed)), "presented 0 times");
}

fn covered(seed: Option<Seed>) -> Check {
    let count = Count::default();
    let mut world = world(STILL, seed, Box::new(count.clone()))?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now)?;
    world.apply(Event::Visible(false))?;
    touch(&mut world)?;
    let submitted = count.frames();
    for turn in 0..120 {
        world.apply(Event::Redraw)?;
        now += TICK;
        let next = world.turn(now)?;
        ensure!(next == Next::Wait, "covered turn {turn} gave {next:?}");
    }
    ensure!(
        count.frames() == submitted,
        "a covered window submitted {} frames in 120 turns",
        count.frames() - submitted
    );
    world.apply(Event::Visible(true))?;
    settle(&mut world, &mut now)?;
    ensure!(
        count.frames() == submitted + 1,
        "uncovered, the window drew {} frames, not the one owed",
        count.frames() - submitted
    );
    // A moving world, covered or minimised, ticks at the game's rate and draws nothing.
    let mut world = world_moving(seed, &count)?;
    for hide in [Event::Visible(false), zero()] {
        world.apply(hide)?;
        let (submitted, ticked) = (count.frames(), world.host.sim().tick().0);
        for _ in 0..120 {
            now += TICK / 2;
            let next = world.turn(now)?;
            ensure!(
                matches!(next, Next::Sleep(wait) if wait <= TICK),
                "a moving covered world's turn gave {next:?}"
            );
        }
        let ran = world.host.sim().tick().0 - ticked;
        ensure!(
            (59..=61).contains(&ran) && count.frames() == submitted,
            "covered for a second, a moving world ran {ran} ticks and submitted {} frames",
            count.frames() - submitted
        );
        world.apply(Event::Visible(true))?;
        touch(&mut world)?;
    }
    Ok(())
}

fn zero() -> Event {
    Event::Size([0, 0], 1.0)
}

fn world_moving(seed: Option<Seed>, count: &Count) -> Result<World<Drift>, String> {
    world(DriftArgs::default(), seed, Box::new(count.clone()))
}

#[test]
fn a_covered_or_minimised_window_submits_nothing_and_ticks_at_the_games_rate() {
    covered(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_covered_window_that_draws_is_refused() {
    refused(
        covered(Some(Seed::CoveredDraws)),
        "covered turn 0 gave Frame",
    );
}

// 11 (of the fixes). A window is paced by its display: in simulated time, a moving
// world turns at each display period that starts before the end and presents,
// so over T there are ceil(T / p) presents, and the ticks are those due at the
// last turn, floor((presents - 1) p hz). A present to a window waits for the
// display's next period; an offscreen target's timer runs at the period.

/// The fixture at 30 ticks a second.
struct Half;

impl Game for Half {
    type Args = DriftArgs;
    fn registration() -> Registration {
        Drift::registration().hz(30)
    }
    fn setup(w: &mut exact_game_core::World, args: &DriftArgs) {
        Drift::setup(w, args)
    }
    fn tick(w: &mut exact_game_core::World, input: &exact_game_core::Input, args: &DriftArgs) {
        Drift::tick(w, input, args)
    }
    fn present(
        w: &exact_game_core::Read,
        p: &mut exact_game_core::Present,
        s: &exact_game_core::Settings,
    ) {
        Drift::present(w, p, s)
    }
    fn view(w: &exact_game_core::Read, v: &mut exact_game_core::ViewTick) {
        Drift::view(w, v)
    }
}

/// A moving `G` on a display of `period` nanoseconds, a window's or offscreen, for
/// `end` nanoseconds of simulated time: its presents and its ticks.
fn paced_run<G: Game<Args = DriftArgs>>(
    seed: Option<Seed>,
    period: u64,
    window: bool,
    end: u64,
) -> Result<(u64, u64), String> {
    let time = Simulated::new(Duration::from_nanos(end), vec![]);
    let count = Count {
        now: Some(time.now.clone()),
        vsync: window.then_some(Duration::from_nanos(period)),
        ..Count::default()
    };
    let mut world = world_of(
        drift_as::<G>(DriftArgs::default()),
        seed,
        Box::new(count.clone()),
    )?;
    world.apply(Event::Period(Duration::from_nanos(period)))?;
    // One tick first, so that every turn has motion to show.
    world.host.advance(1);
    let summary = simulate(world, time)?;
    Ok((summary.frames, summary.ticks - 1))
}

fn paced(seed: Option<Seed>) -> Check {
    const SECOND: u64 = 1_000_000_000;
    let end = 2 * SECOND;
    for (hz, rate, window) in (0..12).map(|i| ([30, 60][i / 6], [60, 120, 144][i % 3], i % 6 < 3)) {
        let period = SECOND / rate;
        let presents = end.div_ceil(period);
        let ticks = (presents - 1) * period * hz / SECOND;
        let got = match hz {
            30 => paced_run::<Half>(seed, period, window, end)?,
            _ => paced_run::<Drift>(seed, period, window, end)?,
        };
        let place = ["offscreen", "a window"][usize::from(window)];
        ensure!(
            got == (presents, ticks),
            "a {hz}-tick game on {place} at {rate} Hz presented {} frames and ran {} ticks in 2 s, not {presents} and {ticks}",
            got.0,
            got.1
        );
    }
    Ok(())
}

#[test]
fn a_window_is_paced_by_its_display_not_by_the_games_rate() {
    paced(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_window_paced_at_the_tick_rate_is_refused() {
    refused(paced(Some(Seed::PacedByTicks)), "on a window at 60 Hz");
}

// 13 (of the fixes). Ordinary play keeps no growing record.

/// Ordinary play; `timing` is the seed: a world that keeps every frame's times.
fn record(timing: bool) -> Check {
    let mut world = world(DriftArgs::default(), None, Box::new(Count::default()))?;
    world.timing = timing;
    let summary = simulate(world, Simulated::new(Duration::from_millis(300), vec![]))?;
    ensure!(
        summary.frames > 5 && summary.times.is_empty(),
        "ordinary play kept {} frame times over {} frames",
        summary.times.len(),
        summary.frames
    );
    Ok(())
}

#[test]
fn ordinary_play_keeps_no_growing_record() {
    record(false).unwrap();
}

#[test]
fn seeded_play_that_keeps_every_frames_times_is_refused() {
    let error = record(true).expect_err("the seeded failure was not refused");
    assert!(
        error.contains("ordinary play kept"),
        "refused for another reason: {error}"
    );
}

// 14 (of the fixes). At rest the loop blocks: turns follow events, not time.

fn blocks(seed: Option<Seed>) -> Check {
    // The bound, stated before the run: at most one turn and one idle turn an
    // event, and four more to settle, whatever the time between them.
    for n in [15u64, 120] {
        // A redraw each millisecond from a second on, the world at rest by then.
        let redraw = |i| (Duration::from_millis(1000 + i), Event::Redraw);
        let time = Simulated::new(Duration::from_secs(2), (0..n).map(redraw).collect());
        let summary = simulate(world(STILL, seed, Box::new(Count::default()))?, time)?;
        let settled = summary.frames + 4;
        ensure!(
            summary.turns <= n + settled && summary.idle <= n + 4,
            "{n} events at rest took {} turns, {} idle",
            summary.turns,
            summary.idle
        );
    }
    Ok(())
}

#[test]
fn at_rest_the_loop_turns_once_an_event_at_two_workloads() {
    blocks(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_loop_that_polls_at_rest_is_refused() {
    refused(blocks(Some(Seed::PollsAtRest)), "events at rest took");
}

// 12 (of the fixes). A refused draw consumes nothing.

fn refused_draw(seed: Option<Seed>) -> Check {
    let mut world = world(STILL, seed, Box::new(Count::default()))?;
    let wrong = world.draw(2.0, false, &mut |_| ());
    ensure!(wrong.is_err(), "a draw at phase 2 was taken");
    world.draw(1.0, false, &mut |_| ()).map(drop)
}

#[test]
fn a_refused_draw_consumes_nothing() {
    refused_draw(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_draw_that_takes_before_it_checks_is_refused() {
    refused(refused_draw(Some(Seed::TakeBeforeCheck)), "never made");
}

// 9 (of the fixes). A world stops when nobody can reach it; the window outlives
// the surface.

fn unreachable(seed: Option<Seed>) -> Check {
    let (events, rx) = mpsc::channel::<Event>();
    drop(events);
    // Seeded, the world turns until the simulated time gives up on it.
    let world = world(DriftArgs::default(), seed, Box::new(Count::default()))?;
    let note = world.run_by(rx, Simulated::new(Duration::from_secs(10), vec![]));
    let turns = match &note {
        Note::Closed(summary) => summary.turns,
        _ => u64::MAX,
    };
    ensure!(
        turns == 1,
        "a moving world whose senders were dropped turned {turns} times and ended with {note:?}"
    );
    Ok(())
}

#[test]
fn a_moving_world_ends_when_its_last_sender_is_dropped() {
    unreachable(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_world_that_ignores_a_closed_channel_is_refused() {
    refused(unreachable(Some(Seed::IgnoresDisconnect)), "ended");
}

/// Where and in what order things were dropped.
type Log = Arc<Mutex<Vec<String>>>;

struct Mark(&'static str, Log);

impl Drop for Mark {
    fn drop(&mut self) {
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        self.1
            .lock()
            .unwrap()
            .push(format!("{} on {thread}", self.0));
    }
}

/// How the main thread's side ends: by a panic while the world runs; after a
/// world whose display could not be made; or with a surface made again and never
/// taken.
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Panic,
    Unmade,
    Queued,
}

fn teardown(end: End, seed: Option<Seed>) -> Check {
    let log = Log::default();
    let (events, rx) = mpsc::channel();
    let (mut gpu, _, _, surfaces) = panel(Mark("surface", log.clone()), seed);
    let given = surfaces.clone();
    let world = std::thread::Builder::new()
        .name("world".into())
        .spawn(move || match end {
            End::Unmade => {
                let (ask, surface) = (Box::new(|_| {}), gpu.device().surface.take().unwrap());
                let renewal = Renewal {
                    ask,
                    surfaces: given,
                    seed,
                };
                drop(gpu);
                drop(
                    Gpu::<Panel<Mark>>::window(Err(("no device".into(), surface)), renewal)
                        .map(drop),
                );
            }
            _ => drop(world(STILL, None, Box::new(gpu)).unwrap().run(rx)),
        });
    let world = world.unwrap();
    let thread = std::thread::current().name().unwrap_or("?").to_string();
    let window = Mark("window", log.clone());
    let replacement = (end == End::Queued).then(|| Mark("replacement", log.clone()));
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let mut side = Side::new(events, Some(world), surfaces, window);
        side.seed = seed;
        if let Some(replacement) = replacement {
            side.close();
            side.renewed(Ok(replacement));
        }
        side.forward(Event::Redraw);
        panic!("the event side panics");
    }));
    ensure!(panicked.is_err(), "the event side did not panic");
    let log = log.lock().unwrap().clone();
    let mut want = vec![
        format!("surface on {thread}"),
        format!("window on {thread}"),
    ];
    if end == End::Queued {
        want.insert(1, format!("replacement on {thread}"));
    }
    ensure!(
        log == want,
        "after the {end:?} end, the drops were {log:?}, not {want:?}"
    );
    Ok(())
}

#[test]
fn a_panic_on_the_event_side_stops_and_joins_the_world_and_drops_the_surface_first() {
    teardown(End::Panic, None).unwrap();
}

#[test]
fn a_world_whose_display_was_not_made_gives_its_surface_back() {
    teardown(End::Unmade, None).unwrap();
}

#[test]
fn a_surface_made_again_and_never_taken_is_dropped_before_the_window() {
    teardown(End::Queued, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_event_side_that_does_not_join_is_refused() {
    refused(teardown(End::Panic, Some(Seed::NoJoin)), "the drops were");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_surface_dropped_where_its_display_was_not_made_is_refused() {
    refused(
        teardown(End::Unmade, Some(Seed::ConstructionDrops)),
        "the drops were",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_surface_never_taken_and_kept_past_the_window_is_refused() {
    refused(
        teardown(End::Queued, Some(Seed::QueuedKept)),
        "the drops were",
    );
}

// 8 (of the fixes). Pointer state on the main thread survives the platform.

fn pointer(seed: Option<Seed>) -> Check {
    let (events, rx) = mpsc::channel();
    let mut side = Side::new(events, None, shared::<()>(), ());
    side.seed = seed;
    let left = PointerButton::parse("MouseLeft").unwrap();
    side.moved([5.0, 6.0]);
    side.button(left, true, [5.0, 6.0]);
    side.focus(false);
    side.button(left, true, [7.0, 8.0]);
    side.moved([9.0, 10.0]);
    side.button(left, false, [9.0, 10.0]);
    drop(side);
    let got: Vec<Event> = rx.try_iter().collect();
    let at = |x, y, phase| Event::Pointer([x, y], phase);
    let button = |down| Event::Button(left, down);
    let want = vec![
        at(5.0, 6.0, PointerPhase::Move),
        at(5.0, 6.0, PointerPhase::Down),
        button(true),
        Event::Focus(false),
        at(7.0, 8.0, PointerPhase::Down),
        button(true),
        at(9.0, 10.0, PointerPhase::Move),
        at(9.0, 10.0, PointerPhase::Up),
        button(false),
        Event::Close,
    ];
    ensure!(
        got == want,
        "the main thread forwarded {got:?}, not {want:?}"
    );
    Ok(())
}

#[test]
fn hover_moves_are_forwarded_and_a_focus_loss_forgets_the_buttons_down() {
    pointer(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_focus_loss_that_keeps_the_buttons_down_is_refused() {
    refused(pointer(Some(Seed::FocusKeepsButtons)), "not");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_hover_moves_dropped_are_refused() {
    refused(pointer(Some(Seed::HoverDropped)), "not");
}

// A close asked for ends the loop at the world's summary: the notes before it (a
// surface asked for, surfaces given back as the world drops) do not end it.

fn closing(seed: Option<Seed>) -> Check {
    let (events, _rx) = mpsc::channel();
    let mut side = Side::new(events, None, shared::<()>(), ());
    side.seed = seed;
    ensure!(
        !side.close(),
        "a close was answered before the world closed"
    );
    for note in [Note::Renew, Note::Retired] {
        let (_, exit) = side.note(&note);
        ensure!(
            !exit,
            "after a close, {note:?} ended the loop before the world's summary"
        );
    }
    let (_, exit) = side.note(&Note::Closed(Summary::default()));
    ensure!(exit, "the world's summary did not end the loop");
    Ok(())
}

#[test]
fn after_a_close_only_the_worlds_summary_ends_the_loop() {
    closing(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_loop_ended_by_a_note_before_the_summary_is_refused() {
    refused(
        closing(Some(Seed::ClosesEarly)),
        "ended the loop before the world's summary",
    );
}
