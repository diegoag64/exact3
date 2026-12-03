use super::signal::poll_deadline;
use super::{ScopedRt, State, Watchdog};
#[cfg(debug_assertions)]
use crate::{BundleInput, HermesEngine, JsEngine, Value};
use crate::{CallHostState, EngineConfig, SessionCrypto};
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
#[cfg(debug_assertions)]
use std::time::Instant;

#[test]
fn disarm_revokes_the_deadline_on_return_and_unwind() {
    let config = EngineConfig::default();
    let mut crypto = SessionCrypto::new(config.agent_seed);
    let mut host = CallHostState {
        crypto: &mut crypto,
        entropy_draws: 0,
        console_lines: Vec::new(),
    };
    let count = Cell::new(0);
    let rt = ScopedRt::new(&config, &mut host, false, &count).unwrap();
    let mut watchdog = Watchdog::new(
        60_000,
        #[cfg(debug_assertions)]
        &Cell::new(0),
    )
    .unwrap();
    let signal = Arc::clone(&watchdog.worker.as_ref().unwrap().signal);
    assert_eq!(watchdog.guard(&rt, 60_000, || 7).unwrap(), (7, false));
    assert!(
        matches!(*signal.0.lock().unwrap(), State::Idle),
        "completed call left a live watchdog deadline"
    );

    let abort = catch_unwind(AssertUnwindSafe(|| {
        watchdog.guard(&rt, 60_000, || panic!("abort the guarded call"))
    }));
    assert!(abort.is_err());
    assert!(
        matches!(*signal.0.lock().unwrap(), State::Idle),
        "aborted call left a live watchdog deadline"
    );
}

#[test]
fn old_deadline_cannot_signal_the_next_runtime() {
    let config = EngineConfig::default();
    let count = Cell::new(0);
    let (mut first_crypto, mut second_crypto) = (
        SessionCrypto::new(config.agent_seed),
        SessionCrypto::new(config.agent_seed),
    );
    let mut first_host = CallHostState {
        crypto: &mut first_crypto,
        entropy_draws: 0,
        console_lines: Vec::new(),
    };
    let mut second_host = CallHostState {
        crypto: &mut second_crypto,
        entropy_draws: 0,
        console_lines: Vec::new(),
    };
    let first = ScopedRt::new(&config, &mut first_host, false, &count).unwrap();
    let second = ScopedRt::new(&config, &mut second_host, false, &count).unwrap();
    let mut watchdog = Watchdog::new(
        60_000,
        #[cfg(debug_assertions)]
        &Cell::new(0),
    )
    .unwrap();
    let signal = Arc::clone(&watchdog.worker.as_ref().unwrap().signal);
    let deadline = |state: &State| match state {
        State::Armed(arm) => arm.deadline,
        _ => panic!("guard did not arm a runtime"),
    };
    let (old, timed_out) = watchdog
        .guard(&first, 60_000, || deadline(&signal.0.lock().unwrap()))
        .unwrap();
    assert!(!timed_out);
    assert!(
        matches!(*signal.0.lock().unwrap(), State::Idle),
        "first call left its deadline armed"
    );
    let (_, timed_out) = watchdog
        .guard(&second, 120_000, || {
            let (current, wait) = {
                let mut state = signal.0.lock().unwrap();
                (deadline(&state), poll_deadline(&mut state, old))
            };
            assert_eq!(
                wait,
                Some(current - old),
                "old deadline signaled the next runtime"
            );
            let state = {
                let mut state = signal.0.lock().unwrap();
                poll_deadline(&mut state, current);
                *state
            };
            match state {
                State::TimedOut(signal) => assert_eq!(
                    signal.runtime, second.0 as usize,
                    "timeout went to the wrong runtime"
                ),
                _ => panic!("current deadline did not signal"),
            }
        })
        .unwrap();
    assert!(timed_out);
}

#[cfg(debug_assertions)]
fn check_stateless_threads(calls: usize, start_extra: bool) {
    let mut engine = HermesEngine::new(EngineConfig::default()).unwrap();
    let source = "const ok = () => 7;\nexport { ok };";
    let range = "const ok = () => 7;\n".len()..source.len();
    let bindings = [("ok".into(), "ok".into())];
    let input = BundleInput::admit(source, range.clone(), &bindings).unwrap();
    let module = engine
        .compile_bundle("calls.mjs", &input, Some(range))
        .unwrap();
    assert_eq!(engine.watchdog_thread_starts(), 1);
    let start = Instant::now();
    for _ in 0..calls {
        let _extra = start_extra.then(|| Watchdog::new(2_000, &engine.watchdog_starts).unwrap());
        let reply = engine.call_stateless(&module, "ok", &[], None).unwrap();
        assert_eq!(
            Value::from_bytes(&reply.value_bytes).unwrap(),
            Value::Number(7.0)
        );
    }
    let starts = engine.watchdog_thread_starts();
    println!(
        "{calls} calls: {starts} total watchdog starts in {:?}",
        start.elapsed()
    );
    assert_eq!(
        starts, 1,
        "{calls} stateless calls spawned extra watchdog threads"
    );
}

#[cfg(debug_assertions)]
#[test]
fn watchdog_starts_once_and_never_spawns_during_calls() {
    for calls in [10, 100] {
        check_stateless_threads(calls, false);
    }
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "10 stateless calls spawned extra watchdog threads")]
fn seeded_per_call_watchdog_construction_is_counted() {
    check_stateless_threads(10, true);
}
