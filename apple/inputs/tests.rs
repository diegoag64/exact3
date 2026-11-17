use crate::entries::*;
use exact_apple_session::{exact_session_free, exact_session_run, Session};
use exact_engine_api::*;
use exact_engine_interim::Interim;
use exact_scene::Metrics;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
struct Measured;
impl Platform for Measured {
    fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
        let w = text.chars().count() as f32 * size * 0.5;
        Metrics {
            width: w,
            height: size * 1.2,
            baseline: size * 0.8,
        }
    }
}
/// The host clock this test lends, in f64 bits; one test reads it.
static NOW: AtomicU64 = AtomicU64::new(0x40C3_8800_0000_0000); // 10,000.0
unsafe extern "C" fn now() -> f64 {
    f64::from_bits(NOW.load(Ordering::Relaxed))
}
fn set(ms: f64) {
    NOW.store(ms.to_bits(), Ordering::Relaxed);
}
fn list() -> *mut c_void {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-list/app.contract");
    let plan = contract::compile_path(&path).unwrap().encode();
    let links = Interim::required_links(&plan).unwrap();
    let s =
        Session::boot_inputs::<true, true>(&plan, 3, 390., 700., 17., Box::new(Measured), links);
    Box::into_raw(Box::new(s.unwrap())).cast()
}
fn typed(raw: *mut c_void, text: &str) -> Vec<String> {
    let s = unsafe { &mut *raw.cast::<Session>() };
    let field = match s.engine().unwrap().sync(Question::Find {
        test_id: "search".into(),
    }) {
        Ok(Answered::Node(Some(n))) => n,
        other => panic!("{other:?}"),
    };
    assert!(s.post(Event::Text {
        node: field,
        text: text.into()
    }));
    assert!(unsafe { exact_session_run(raw) });
    s.engine()
        .unwrap()
        .take_work()
        .into_iter()
        .map(|w| w.url)
        .collect()
}
fn deadline(raw: *mut c_void) -> Option<(f64, f64)> {
    let (mut at, mut leeway) = (0.0, 0.0);
    let armed = unsafe { exact_session_deadline(raw, now(), &mut at, &mut leeway) };
    armed.then_some((at, leeway))
}
fn wake(raw: *mut c_void, at: f64) -> Vec<String> {
    set(at);
    assert!(unsafe { exact_session_wake(raw, now()) });
    let s = unsafe { &mut *raw.cast::<Session>() };
    s.engine()
        .unwrap()
        .take_work()
        .into_iter()
        .map(|w| w.url)
        .collect()
}

/// Through the exports a host calls: nothing to arm until a keystroke; a deadline 300 ms after
/// the last keystroke with a tenth of the wait as leeway; an early wake asks nothing; the wake
/// at the deadline asks once; then nothing is left to arm.
#[test]
fn the_wake_exports_arm_once_and_ask_once() {
    let raw = list();
    assert!(unsafe { exact_session_live_clock(raw, now) });
    assert_eq!(deadline(raw), None, "an idle list arms nothing");
    assert_eq!(typed(raw, "a"), ["https://list.example/rows/1"]);
    set(10_100.0);
    assert!(typed(raw, "ab").is_empty());
    assert_eq!(deadline(raw), Some((10_400.0, 30.0)));
    assert!(wake(raw, 10_399.0).is_empty(), "an early wake asks nothing");
    assert_eq!(deadline(raw).map(|d| d.0), Some(10_400.0));
    assert_eq!(wake(raw, 10_412.0), ["https://list.example/search/ab"]);
    assert_eq!(deadline(raw), None);
    assert!(
        unsafe { exact_session_wake(raw, now()) },
        "a wake past its deadline is a no-op"
    );
    unsafe { exact_session_free(raw) };
}

#[test]
fn the_leeway_is_a_tenth_of_the_wait_or_the_declared_tolerance() {
    let d = |at_ms, tolerance_ms| {
        Some(Deadline {
            at_ms,
            now_ms: 0.0,
            tolerance_ms,
        })
    };
    assert_eq!(arm(d(1_300.0, 0.0), 1_000.0), Some((1_300.0, 30.0)));
    assert_eq!(arm(d(1_300.0, 50.0), 1_000.0), Some((1_300.0, 50.0)));
    assert_eq!(
        arm(d(900.0, 0.0), 1_000.0),
        Some((900.0, 0.0)),
        "a past deadline wakes now"
    );
    assert_eq!(arm(None, 1_000.0), None);
}
