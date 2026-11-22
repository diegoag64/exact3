use crate::{captured, entries::arm};
use captured::both::{exact_session_free, exact_session_run, fire, read_deadline, E};
use exact_apple_session::captured_session::Session;
use exact_engine_api::*;
use exact_engine_interim::Interim;
use exact_scene::Metrics;
use std::{cell::Cell, ffi::c_void, rc::Rc};
type SelectedSession = Session<E>;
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
fn list() -> (*mut c_void, Rc<Cell<f64>>) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-list/app.contract");
    let plan = contract::compile_path(&path).unwrap().encode();
    let links = Interim::required_links(&plan).unwrap();
    let engine = E::from_plan_inputs::<true>(
        &plan,
        3,
        Box::new(Measured),
        Viewport {
            width: 390.,
            height: 700.,
            font: 17.,
        },
        links,
    )
    .unwrap();
    let mut session = Session::prepared::<true>(engine).unwrap();
    let clock = Rc::new(Cell::new(10_000.));
    let now = clock.clone();
    assert_eq!(
        session
            .engine()
            .unwrap()
            .engine
            .live_clock(Box::new(move || now.get())),
        Verdict::Accepted,
    );
    (Box::into_raw(Box::new(session)).cast(), clock)
}
fn typed(raw: *mut c_void, text: &str) -> Vec<String> {
    let s = unsafe { &mut *raw.cast::<SelectedSession>() };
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
fn deadline(raw: *mut c_void, now: f64) -> Option<(ArmedDeadline, f64)> {
    let (mut at, mut leeway) = (0.0, 0.0);
    let mut arm = std::ptr::null_mut();
    if !unsafe { read_deadline(raw, now, &mut at, &mut leeway, &mut arm) } {
        return None;
    }
    let deadline = unsafe { *arm };
    assert_eq!(at, deadline.time.at_ms);
    unsafe { captured::exact_armed_deadline_release(arm) };
    Some((deadline, leeway))
}

#[test]
fn the_wake_exports_refuse_early_and_ask_once() {
    let (raw, clock) = list();
    assert_eq!(
        deadline(raw, clock.get()),
        None,
        "an idle list arms nothing"
    );
    assert_eq!(typed(raw, "a"), ["https://list.example/rows/1"]);
    clock.set(10_100.0);
    assert!(typed(raw, "ab").is_empty());
    let (arm, leeway) = deadline(raw, clock.get()).unwrap();
    assert_eq!((arm.time.at_ms, leeway), (10_400., 30.));
    let mut ran = true;
    assert!(!unsafe { fire(raw, &arm, 10_399., &mut ran) });
    assert!(!ran, "an early reading records no turn");
    assert_eq!(deadline(raw, clock.get()), Some((arm, leeway)));

    clock.set(10_412.);
    assert!(unsafe { fire(raw, &arm, clock.get(), &mut ran) });
    assert!(ran);
    let session = unsafe { &mut *raw.cast::<SelectedSession>() };
    assert_eq!(
        session
            .engine()
            .unwrap()
            .take_work()
            .into_iter()
            .map(|work| work.url)
            .collect::<Vec<_>>(),
        ["https://list.example/search/ab"],
    );
    assert_eq!(deadline(raw, clock.get()), None);
    assert!(unsafe { fire(raw, &arm, clock.get(), &mut ran) });
    assert!(!ran, "the released arm cannot fire again");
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
