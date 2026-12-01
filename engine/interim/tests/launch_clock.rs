use exact_engine_api::{Cause, Deadlines, Engine, Turn, Verdict};
use exact_engine_interim::{Answering, CapturedInputs, Interim};
use std::{cell::Cell, rc::Rc};

fn session<const CLOCK: bool>() -> Interim<CapturedInputs<CLOCK, false>>
where
    CapturedInputs<CLOCK, false>: Answering,
{
    session_with(
        r#"source readClock(tag: string) as shape string
  url "https://fixture.example/clock/{tag}"
component Clock
  resource answer = readClock(performanceNow() > 0 ? "live" : "zero") as shape string else empty()
  view
    text answer
"#,
    )
}

fn session_with<const CLOCK: bool>(source: &str) -> Interim<CapturedInputs<CLOCK, false>>
where
    CapturedInputs<CLOCK, false>: Answering,
{
    let app = tempfile::tempdir().unwrap();
    let path = app.path().join("app.contract");
    std::fs::write(&path, source).unwrap();
    Interim::from_captured_app(&path, 1).unwrap()
}

fn timer_session() -> Interim<CapturedInputs<true, false>> {
    session_with(
        r#"component Clock
  state count = 0
  action tick
    count = count + 1
  task alarm mount
    after(10, tick)
  view
    text `${count}`
"#,
    )
}

#[test]
fn open_arms_a_live_deadline_against_the_lent_clock() {
    let mut engine = timer_session();
    let host = Rc::new(Cell::new(250.));
    let sample = host.clone();
    assert_eq!(
        engine.live_clock(Box::new(move || sample.get())),
        Verdict::Accepted
    );
    engine.open("/").unwrap();
    let deadline = engine.deadline().expect("Open starts the timer");
    assert_eq!((deadline.now_ms, deadline.at_ms), (250., 260.));
    let arm = engine.armed_deadline().expect("the host can read the arm");
    assert_eq!(arm.time, deadline);
    assert_eq!(engine.armed_deadline(), Some(arm));
    host.set(deadline.at_ms);
    assert_eq!(engine.post_deadline(arm, host.get()), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.state(&["count".into()]).unwrap(), ["1"]);
}

fn invalid_launch_sample_boots_and_records_zero(sample: f64) {
    let mut engine = timer_session();
    let _host = lend(&mut engine, sample);
    engine.open("/").unwrap();
    let deadline = engine.deadline().expect("Open starts the timer");
    assert_eq!((deadline.now_ms, deadline.at_ms), (0., 10.));
    let arm = engine.armed_deadline().expect("the host can read the arm");
    assert_eq!(engine.post_deadline(arm, deadline.at_ms), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let turns = engine.turns(1);
    let [Turn {
        cause: Cause::ClockFired(firing),
        ..
    }] = turns.as_slice()
    else {
        panic!("one wake records one firing");
    };
    let tape = firing.live.as_ref().expect("the live wake records samples");
    assert_eq!(tape.samples.first(), Some(&deadline.now_ms));
}

#[test]
fn an_infinite_launch_sample_boots_and_records_zero() {
    invalid_launch_sample_boots_and_records_zero(f64::INFINITY);
}

#[test]
fn an_above_maximum_launch_sample_boots_and_records_zero() {
    invalid_launch_sample_boots_and_records_zero(exact_runner::MAX_CLOCK_MS + 1.);
}

#[test]
fn first_open_asks_with_the_lent_clock() {
    let mut engine = session::<true>();
    let lend = engine.live_clock(Box::new(|| 250.0));
    engine.open("/").unwrap();
    let [work] = engine.take_work().try_into().expect("one Open request");
    assert_eq!(work.url, "https://fixture.example/clock/live");
    assert_eq!(lend, Verdict::Accepted);
}

#[test]
fn a_refused_open_leaves_one_lend_for_the_fallback() {
    let mut engine = session::<true>();
    let reads = Rc::new(Cell::new(0));
    let host = reads.clone();
    let sample = move || {
        host.set(host.get() + 1);
        250.0
    };
    assert_eq!(engine.live_clock(Box::new(sample)), Verdict::Accepted);
    assert!(engine.open("/missing").is_err());
    assert_eq!(reads.get(), 0);
    assert!(engine.take_work().is_empty());
    engine.open("/").unwrap();
    engine.open("/").unwrap();
    assert_eq!(reads.get(), 1);
    assert_eq!(engine.take_work().len(), 1);
}

#[test]
fn an_unselected_clock_refuses_early_and_late_lends() {
    let mut engine = session::<false>();
    let sample = || panic!("unselected clock");
    assert_eq!(engine.live_clock(Box::new(sample)), Verdict::AppRefused);
    engine.open("/").unwrap();
    assert_eq!(engine.live_clock(Box::new(sample)), Verdict::AppRefused);
}

fn lend(engine: &mut Interim<CapturedInputs<true, false>>, time: f64) -> Rc<f64> {
    let time = Rc::new(time);
    let host = time.clone();
    assert_eq!(
        engine.live_clock(Box::new(move || *host)),
        Verdict::Accepted
    );
    time
}

#[test]
fn dropping_unopened_session_releases_its_lent_clock() {
    let mut engine = session::<true>();
    let time = lend(&mut engine, 0.0);
    assert_eq!(Rc::strong_count(&time), 2);
    drop(engine);
    assert_eq!(Rc::strong_count(&time), 1);
}

#[test]
fn a_second_early_lend_releases_and_replaces_the_first() {
    let mut engine = session::<true>();
    let first = lend(&mut engine, 0.0);
    let _second = lend(&mut engine, 250.0);
    assert_eq!(Rc::strong_count(&first), 1);
    engine.open("/").unwrap();
    let [work] = engine.take_work().try_into().expect("one Open request");
    assert_eq!(work.url, "https://fixture.example/clock/live");
}
