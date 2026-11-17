//! What a list and a timer need from UIKit (LLP 1172.005 E1, E6, E11): a scroll view's offset
//! enters as an observation through the session's queue, and the session clock's deadline is
//! one native wake. List policy stays in the engine; time is the host's clock, read at a wake.
//! Reached only from the scroll reports and the wake the build selects; an image or input
//! catalogue carries them, and the session and transport catalogues do not.
use exact_apple_session::{exact_session_run, Session};
use exact_engine_api::*;
use exact_scene::Target;
use exact_scene::{Observation, Observed, Phase};
use std::ffi::c_void;

// A session whose plan has a list, a scroll view or a timer boots with the engine's input
// part; only this catalogue reaches it.
exact_apple_session::input_constructors!(exact_session_create_inputs, true);
exact_apple_session::styled_input_constructors!(exact_session_create_styled_inputs, true);

/// The host's monotonic clock, in milliseconds.
pub type Now = unsafe extern "C" fn() -> f64;

/// # Safety
/// Session is live and exclusive; target is readable. Posts the offset a scroll view shows
/// along its main axis, aimed at the node as presented, and runs its turn. The caller
/// coalesces: one report a frame for each scroller, its newest offset.
#[no_mangle]
pub unsafe extern "C" fn exact_session_scrolled(
    raw: *mut c_void,
    session: u64,
    target: *const Target,
    offset: f64,
) -> bool {
    let s = &mut *raw.cast::<Session>();
    let t = *target;
    let value = offset.to_string().into_bytes();
    let record = Observation {
        session,
        revision: t.revision,
        generation: 1,
        node: t.node,
        node_generation: t.generation,
        interaction: 0,
        kind: Observed::Scroll as u32,
        phase: Phase::Changed as u32,
        value_offset: 0,
        value_count: value.len() as u32,
    };
    s.post(Event::Observed { record, value }) && exact_session_run(raw)
}

/// # Safety
/// Session is live and exclusive; `now` stays callable until the session is freed. From here
/// every turn reads the host's clock (a release host's; the development host keeps a seek clock).
#[no_mangle]
pub unsafe extern "C" fn exact_session_live_clock(raw: *mut c_void, now: Now) -> bool {
    let s = &mut *raw.cast::<Session>();
    let r = s
        .engine()
        .and_then(|e| match e.engine.live_clock(Box::new(move || now())) {
            Verdict::Accepted => Ok(()),
            v => Err(format!(
                "live clock {v:?}; lend the clock after the session opens"
            )),
        });
    s.record(r)
}

/// The wake to arm for a deadline read at `now`: when, on the host's clock, and how late it
/// may come. The leeway is the timers' declared tolerance, or a tenth of the wait (the
/// platform's guidance for timer tolerance), whichever is larger.
pub fn arm(deadline: Option<Deadline>, now: f64) -> Option<(f64, f64)> {
    let d = deadline?;
    let wait = (d.at_ms - now).max(0.0);
    Some((d.at_ms, d.tolerance_ms.max(wait / 10.0)))
}

/// # Safety
/// Session is live and exclusive; `at` and `leeway` are writable. Reads the deadline after the
/// last turn: true with when to wake and its leeway, false when no wake may be armed.
#[no_mangle]
pub unsafe extern "C" fn exact_session_deadline(
    raw: *mut c_void,
    now: f64,
    at: *mut f64,
    leeway: *mut f64,
) -> bool {
    let s = &mut *raw.cast::<Session>();
    let Some((when, late)) = s.engine().ok().and_then(|e| arm(e.engine.deadline(), now)) else {
        return false;
    };
    (*at, *leeway) = (when, late);
    true
}

/// # Safety
/// Session is live and exclusive. A wake: the clock's reading `now` enters through the
/// session's queue as a `Clock` interval from where the last turn left the session clock, and
/// runs as its own turn. A wake that comes early moves the clock and fires nothing.
#[no_mangle]
pub unsafe extern "C" fn exact_session_wake(raw: *mut c_void, now: f64) -> bool {
    let s = &mut *raw.cast::<Session>();
    let Some(from) = s
        .engine()
        .ok()
        .and_then(|e| e.engine.deadline())
        .map(|d| d.now_ms)
    else {
        // Nothing is due: the wake outlived its deadline, and nothing enters.
        return true;
    };
    s.post(Event::Clock {
        by_ms: Some((now - from).max(0.0)),
    }) && exact_session_run(raw)
}
