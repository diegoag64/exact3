//! The frame thread's wake and the reading of a presentation's outcome, each
//! with the wrong forms its check refuses.
use exact_gpu_device::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::SeqCst},
};
use std::time::{Duration, Instant};

/// Every form a reply takes, with each outcome a presentation has.
fn forms() -> Vec<ReplyBody> {
    vec![
        ReplyBody::Committed,
        ReplyBody::Fault {
            command_index: Some(3),
            reason: "fault".into(),
        },
        ReplyBody::Readback {
            id: 1,
            width: 1,
            height: 1,
            format: Format::Rgba8Unorm,
            bytes: vec![0; 4],
        },
        ReplyBody::PipelineReady(Handle::new(0, 1)),
        ReplyBody::PassTime {
            pass: 1,
            nanos: None,
        },
        ReplyBody::DeviceLost { generation: 1 },
        ReplyBody::Refused(Refusal {
            command_index: 0,
            reason: "refused".into(),
        }),
        #[cfg(not(target_arch = "wasm32"))]
        ReplyBody::PresentSkipped {
            surface: SurfaceId(7),
        },
        ReplyBody::Presentation(Presentation::Presented { at: 9 }),
        ReplyBody::Presentation(Presentation::PresentSkipped),
        ReplyBody::Presentation(Presentation::NotReported),
        ReplyBody::BufferReadback {
            id: 2,
            bytes: vec![1, 2, 3, 4],
        },
    ]
}

/// The outcome each form carries, with no form left to a default: a reply added
/// to the device does not compile here until it is placed.
fn carried(body: &ReplyBody) -> Option<Presentation> {
    match body {
        ReplyBody::Committed
        | ReplyBody::Fault { .. }
        | ReplyBody::Readback { .. }
        | ReplyBody::PipelineReady(_)
        | ReplyBody::PassTime { .. }
        | ReplyBody::DeviceLost { .. }
        | ReplyBody::Refused(_)
        | ReplyBody::BufferReadback { .. } => None,
        #[cfg(not(target_arch = "wasm32"))]
        ReplyBody::PresentSkipped { .. } => Some(Presentation::PresentSkipped),
        ReplyBody::Presentation(outcome) => Some(outcome.clone()),
    }
}

fn reads_every_form(read: impl Fn(&ReplyBody) -> Option<Presentation>) -> Result<(), String> {
    let forms = forms();
    for body in &forms {
        if read(body) != carried(body) {
            return Err(format!("{body:?} read as {:?}", read(body)));
        }
    }
    let skips = forms
        .iter()
        .filter(|body| read(body) == Some(Presentation::PresentSkipped))
        .count();
    // The surface form of a skip exists on native targets alone.
    let forms_of_a_skip = if cfg!(target_arch = "wasm32") { 1 } else { 2 };
    match skips == forms_of_a_skip {
        true => Ok(()),
        false => Err(format!(
            "{skips} forms read as a skipped present, not {forms_of_a_skip}"
        )),
    }
}

#[test]
fn a_presentation_outcome_is_read_from_every_reply_form() {
    reads_every_form(ReplyBody::presentation_outcome).unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn seeded_the_surface_form_of_a_skip_left_unread_is_refused() {
    let seeded = |body: &ReplyBody| match body {
        ReplyBody::PresentSkipped { .. } => None,
        other => other.presentation_outcome(),
    };
    let refusal = reads_every_form(seeded).unwrap_err();
    assert!(refusal.contains("PresentSkipped { surface"), "{refusal}");
}

#[test]
fn seeded_an_unreported_picture_read_as_skipped_is_refused() {
    let seeded = |body: &ReplyBody| {
        body.presentation_outcome()
            .map(|_| Presentation::PresentSkipped)
    };
    let refusal = reads_every_form(seeded).unwrap_err();
    assert!(refusal.contains("Presented { at: 9 }"), "{refusal}");
}

#[test]
fn seeded_a_commit_read_as_an_outcome_is_refused() {
    let seeded = |body: &ReplyBody| {
        body.presentation_outcome()
            .or(Some(Presentation::NotReported))
    };
    let refusal = reads_every_form(seeded).unwrap_err();
    assert!(refusal.contains("Committed read as"), "{refusal}");
}

/// The longest a park may run after a signal that should have ended it.
const PROMPT: Duration = Duration::from_millis(250);
/// How long a park with nothing to end it is left to run.
const LEFT: Duration = Duration::from_millis(500);

/// The wake's law, on a frame thread of its own: `make` gives the wake, `arm`
/// the copy a wait reads, and `ready` says a poll would return a reply.
fn wakes(
    make: impl Fn() -> NoticeWake + Send + 'static,
    arm: impl Fn(&NoticeWake) -> NoticeWake + Send + 'static,
    ready: impl Fn(&NoticeWake) + Send + 'static,
) -> Result<(), String> {
    std::thread::spawn(move || {
        let wake = make();
        // A signal before a copy is armed is not that copy's.
        wake.signal();
        let armed = arm(&wake);
        if armed.interrupted() {
            return Err("a signal before the arm reads as interrupted".to_string());
        }
        // The token that signal left ends one park at most.
        std::thread::park_timeout(Duration::ZERO);
        // A signal after the check is read, and ends a park begun after it.
        wake.signal();
        let began = Instant::now();
        std::thread::park_timeout(LEFT);
        if began.elapsed() > PROMPT {
            return Err(format!(
                "a park begun after a signal ran {:?}",
                began.elapsed()
            ));
        }
        if !armed.interrupted() {
            return Err("a signal after the arm is not read".into());
        }
        // The next copy starts clear: one signal is one wake.
        if arm(&wake).interrupted() {
            return Err("a signal is read again by the next armed copy".into());
        }
        // A signal from another thread ends a park already begun.
        let (posted, far) = (arm(&wake), wake.clone());
        let poster = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            far.signal();
        });
        let began = Instant::now();
        while !posted.interrupted() && began.elapsed() < LEFT {
            std::thread::park_timeout(LEFT - began.elapsed());
        }
        poster.join().unwrap();
        if began.elapsed() >= LEFT {
            return Err("a signal from another thread ended no park".into());
        }
        // A reply's request is taken once, and wakes as a signal does.
        if wake.take_feedback() {
            return Err("a signal alone asks for a poll".into());
        }
        let replied = arm(&wake);
        ready(&wake);
        match (
            replied.interrupted(),
            wake.take_feedback(),
            wake.take_feedback(),
        ) {
            (true, true, false) => Ok(()),
            other => Err(format!(
                "a ready reply read as (woken, asked, asked again) {other:?}"
            )),
        }
    })
    .join()
    .unwrap()
}

fn bound() -> NoticeWake {
    let wake = NoticeWake::default();
    wake.bind();
    wake
}

#[test]
fn a_signal_is_read_once_and_ends_the_frame_threads_park() {
    wakes(bound, NoticeWake::arm, NoticeWake::replies_ready).unwrap();
}

#[test]
fn seeded_a_wake_with_no_frame_thread_bound_is_refused() {
    let refusal = wakes(
        NoticeWake::default,
        NoticeWake::arm,
        NoticeWake::replies_ready,
    );
    let refusal = refusal.unwrap_err();
    assert!(
        refusal.contains("a park begun after a signal ran"),
        "{refusal}"
    );
}

#[test]
fn seeded_a_copy_that_is_not_armed_is_refused() {
    let refusal = wakes(bound, NoticeWake::clone, NoticeWake::replies_ready).unwrap_err();
    assert!(refusal.contains("before the arm"), "{refusal}");
}

#[test]
fn seeded_a_ready_reply_posted_as_a_plain_signal_is_refused() {
    let refusal = wakes(bound, NoticeWake::arm, NoticeWake::signal).unwrap_err();
    assert!(refusal.contains("(true, false, false)"), "{refusal}");
}

/// An executor's own interrupt runs at every signal, before the signal returns,
/// on a wake that has no frame thread bound yet.
#[test]
fn a_given_interrupt_runs_at_every_signal() {
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    let wake = NoticeWake::with_signal(move || {
        seen.fetch_add(1, SeqCst);
    });
    let armed = wake.arm();
    wake.signal();
    wake.arm().replies_ready();
    assert_eq!(count.load(SeqCst), 2);
    assert!(armed.interrupted() && wake.take_feedback());
}

/// The interface's types as an executor with no display states them: the
/// generic form takes a binding of any type, and a target's kind is plain data.
#[test]
fn a_wait_names_which_of_the_four_ended_it() {
    let answers: [Wait<()>; 4] = [
        Wait::Update {
            target: 3,
            period: 2,
            kind: TargetKind::Forecast,
            binding: (),
        },
        Wait::Wake,
        Wait::Deadline,
        Wait::Rest,
    ];
    let named: Vec<String> = answers.iter().map(|a| format!("{a:?}")).collect();
    assert_eq!(
        named,
        [
            "Update { target: 3, period: 2, kind: Forecast, binding: () }",
            "Wake",
            "Deadline",
            "Rest"
        ]
    );
    assert_ne!(TargetKind::Display, TargetKind::Forecast);
}
