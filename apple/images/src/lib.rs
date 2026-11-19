//! Image-only session and consumer exports, selected by the app's generated registry.
use exact_apple_inputs::entries::{
    exact_session_create_inputs, exact_session_create_styled_inputs,
};
/// The transport and the list and timer entries: an image app with a list, a timer or a fetch
/// reaches them through the input catalogue this one extends.
pub use exact_apple_inputs::{entries as inputs, transport};
use exact_apple_session::{
    exact_session_create, exact_session_create_styled, exact_session_run, Measure, Session,
    StyledMeasure,
};
pub use exact_core_scene::Target;
use exact_engine_api::*;
use exact_engine_images::ImageScene;
use exact_image_api::*;
use exact_scene as scene;
use scene::{Array, Header, Revision};
use std::{ffi::c_void, ptr, slice};
pub mod snapshot {
    include!(concat!(env!("OUT_DIR"), "/snapshot.rs"));
}
pub mod revision {
    include!(concat!(env!("OUT_DIR"), "/revision.rs"));
}
mod observation {
    include!(concat!(env!("OUT_DIR"), "/observation.rs"));
}
#[repr(C)]
struct ImageSession {
    base: Session,
    images: ImageScene,
    #[cfg(not(any(feature = "reports", test)))]
    pending: std::collections::VecDeque<(Target, Event)>,
    #[cfg(any(feature = "reports", test))]
    pending: std::collections::VecDeque<Pending>,
}
#[cfg(any(feature = "reports", test))]
enum Pending {
    Engine(Event),
    Shown(Target, Event),
}
impl ImageSession {
    fn record(&mut self, result: Result<(), String>) -> bool {
        let (accepted, error) = match result {
            Ok(()) => (true, String::new()),
            Err(error) => (false, error),
        };
        *self.base.image_error() = error;
        accepted
    }

    #[cfg(any(feature = "reports", test))]
    fn post(&mut self, target: Target, event: Event) -> bool {
        let engine = match self.base.engine() {
            Ok(engine) => engine,
            Err(error) => return self.record(Err(error)),
        };
        // Admit against the engine's queue before moving any of its earlier inputs.
        let verdict = engine.post(event);
        if verdict != Verdict::Queued {
            return self.record(Err(format!(
                "post {verdict:?}; retry input when the queue has room"
            )));
        }
        let posted = engine.engine.posted();
        let event = posted.pop_back().expect("queued input was appended");
        self.pending.extend(posted.drain(..).map(Pending::Engine));
        self.pending.push_back(Pending::Shown(target, event));
        true
    }
}
/// Add the image companion to a session booted by the development catalogue.
/// # Safety
/// Base transfers an owned Session exactly once; the result uses exact_images_free.
pub unsafe fn image_session(base: *mut c_void, id: u64) -> *mut c_void {
    let base = *Box::from_raw(base.cast::<Session>());
    match ImageScene::new(id) {
        Ok(images) => Box::into_raw(Box::new(ImageSession {
            base,
            images,
            pending: Default::default(),
        }))
        .cast(),
        Err(_) => ptr::null_mut(),
    }
}
macro_rules! constructor {
    ($name:ident, $core:ident, $measure:ty) => {
        /// # Safety
        /// Plan and callback follow exact_session_create; links transfers once.
        #[no_mangle]
        pub unsafe extern "C" fn $name(
            bytes: *const u8,
            len: usize,
            id: u64,
            w: f32,
            h: f32,
            font: f32,
            measure: $measure,
            links: *mut c_void,
        ) -> *mut c_void {
            image_session($core(bytes, len, id, w, h, font, measure, links), id)
        }
    };
}
constructor!(exact_images_create, exact_session_create, Option<Measure>);
constructor!(
    exact_images_create_inputs,
    exact_session_create_inputs,
    Option<Measure>
);
constructor!(
    exact_images_create_styled,
    exact_session_create_styled,
    StyledMeasure
);
constructor!(
    exact_images_create_styled_inputs,
    exact_session_create_styled_inputs,
    StyledMeasure
);
/// # Safety
/// Session is live, exclusive; release each returned revision once.
#[no_mangle]
pub unsafe extern "C" fn exact_images_take(raw: *mut c_void) -> *mut c_void {
    take(raw, None)
}
/// The image publisher with accessibility state, selected by the generated registry.
/// # Safety
/// Session is live, exclusive; release each returned revision once.
#[no_mangle]
pub unsafe extern "C" fn exact_images_take_accessible(raw: *mut c_void) -> *mut c_void {
    take(raw, Some(scene::access::read))
}
unsafe fn take(raw: *mut c_void, access: Option<scene::Access>) -> *mut c_void {
    let s = &mut *raw.cast::<ImageSession>();
    let result = s
        .base
        .engine()
        .and_then(|e| s.images.take_with_access(&mut e.engine, access));
    match result {
        Ok(r) => r.map_or(ptr::null_mut(), |r| Box::into_raw(Box::new(r)).cast()),
        Err(e) => {
            s.record(Err(e));
            ptr::null_mut()
        }
    }
}
/// # Safety
/// Session is null or live and no longer used by its host.
#[no_mangle]
pub unsafe extern "C" fn exact_images_free(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<ImageSession>()));
    }
}
/// # Safety
/// Session and acknowledgement are live, session exclusive.
#[no_mangle]
pub unsafe extern "C" fn exact_images_acknowledge(
    raw: *mut c_void,
    a: *const Acknowledgement,
) -> bool {
    let s = &mut *raw.cast::<ImageSession>();
    let v = s.images.acknowledge(*a);
    s.record(if v == Verdict::Accepted {
        Ok(())
    } else {
        Err(format!(
            "image acknowledgement {v:?}; acknowledge the presented revision"
        ))
    })
}
/// # Safety
/// Session and acknowledgement are live, session exclusive.
#[no_mangle]
pub unsafe extern "C" fn exact_images_refuse(raw: *mut c_void, a: *const Acknowledgement) -> bool {
    let s = &mut *raw.cast::<ImageSession>();
    let v = s.images.refuse(*a);
    s.record(if v == Verdict::Accepted {
        Ok(())
    } else {
        Err(format!(
            "image refusal {v:?}; refuse the revision in flight"
        ))
    })
}
/// # Safety
/// Session and target are live, session exclusive. Input is validated again when run.
#[no_mangle]
pub unsafe extern "C" fn exact_images_press(raw: *mut c_void, t: *const Target) -> bool {
    let s = &mut *raw.cast::<ImageSession>();
    if !s
        .base
        .engine()
        .ok()
        .is_some_and(|e| s.images.target(&e.engine, *t))
    {
        return true;
    }
    #[cfg(any(feature = "reports", test))]
    return s.post(*t, Event::Press { node: (*t).node });
    #[cfg(not(any(feature = "reports", test)))]
    {
        s.pending.push_back((*t, Event::Press { node: (*t).node }));
        true
    }
}
/// # Safety
/// Records and arena are readable; the session is exclusive. Called on a posted host turn.
#[no_mangle]
pub unsafe extern "C" fn exact_images_sizes(
    raw: *mut c_void,
    records: *const scene::NaturalImageSize,
    n: usize,
    arena: *const u8,
    len: usize,
) -> bool {
    let s = &mut *raw.cast::<ImageSession>();
    if n == 0 {
        return true;
    }
    // A batch of cleared sources has an empty arena, which may be null.
    if records.is_null() || (arena.is_null() && len != 0) {
        return s.record(Err(
            "image size records and source arena must be present; report the shown source".into(),
        ));
    }
    let bytes: &[u8] = if len == 0 {
        &[]
    } else {
        slice::from_raw_parts(arena, len)
    };
    let mut sizes = Vec::with_capacity(n);
    for r in slice::from_raw_parts(records, n) {
        let text = bytes
            .get(r.source_offset as usize..)
            .and_then(|b| b.get(..r.source_count as usize))
            .and_then(|b| std::str::from_utf8(b).ok());
        let Some(source) = text else {
            return s.record(Err(
                "image size source is outside its UTF-8 arena; report the shown source".into(),
            ));
        };
        sizes.push(ImageSize {
            session: r.session,
            revision: r.revision,
            node: r.node,
            generation: r.generation,
            source: source.into(),
            width: r.width,
            height: r.height,
        });
    }
    let v = s.base.engine().ok().map_or(Verdict::Ended, |e| {
        s.images.sizes::<_, 0>(&mut e.engine, &sizes)
    });
    s.record(match v {
        Verdict::Accepted | Verdict::Idle | Verdict::Dropped => Ok(()),
        v => Err(format!(
            "image size {v:?}; report positive finite dimensions for the shown source, or zero for a cleared one"
        )),
    })
}
/// # Safety
/// Image consumer and count are live; bytes last until its next apply.
#[no_mangle]
pub unsafe extern "C" fn exact_images_snapshot_source(
    raw: *const c_void,
    node: u32,
    count: *mut usize,
) -> *const u8 {
    let value = (*raw.cast::<snapshot::Held>())
        .scene
        .row::<scene::ImageSource>(node)
        .map_or("", |(_, s)| s.as_str());
    *count = value.len();
    value.as_ptr()
}

/// # Safety
/// Session, target and UTF-8 bytes are live, session exclusive.
#[no_mangle]
pub unsafe extern "C" fn exact_images_text(
    raw: *mut c_void,
    t: *const Target,
    bytes: *const u8,
    len: usize,
) -> bool {
    let s = &mut *raw.cast::<ImageSession>();
    match read(bytes, len) {
        #[cfg(any(feature = "reports", test))]
        Ok(text) => s.post(
            *t,
            Event::Text {
                node: (*t).node,
                text: text.into(),
            },
        ),
        #[cfg(not(any(feature = "reports", test)))]
        Ok(text) => {
            s.pending.push_back((
                *t,
                Event::Text {
                    node: (*t).node,
                    text: text.into(),
                },
            ));
            true
        }
        Err(e) => s.record(Err(e)),
    }
}
/// # Safety
/// Session is live, exclusive; queued targets are checked against the current kernel.
#[no_mangle]
#[cfg(not(any(feature = "reports", test)))]
pub unsafe extern "C" fn exact_images_run(raw: *mut c_void) -> bool {
    let s = &mut *raw.cast::<ImageSession>();
    if let Some((target, event)) = s.pending.pop_front() {
        if s.base
            .engine()
            .ok()
            .is_some_and(|e| s.images.target(&e.engine, target))
        {
            let result = s.base.engine().and_then(|e| {
                let v = e.post(event);
                if v == Verdict::Queued {
                    Ok(())
                } else {
                    Err(format!("post {v:?}; retry input when the queue has room"))
                }
            });
            if !s.record(result) {
                return false;
            }
        }
    }
    exact_session_run(raw)
}

/// # Safety
/// Session is live and exclusive.
#[no_mangle]
#[cfg(any(feature = "reports", test))]
pub unsafe extern "C" fn exact_images_run(raw: *mut c_void) -> bool {
    run_pending::<0>(raw)
}

#[cfg(any(feature = "reports", test))]
unsafe fn run_pending<const SEED: u8>(raw: *mut c_void) -> bool {
    let s = &mut *raw.cast::<ImageSession>();
    let Some(pending) = s.pending.front() else {
        return exact_session_run(raw);
    };
    let engine = match s.base.engine() {
        Ok(engine) => engine,
        Err(error) => return s.record(Err(error)),
    };
    let event = match pending {
        Pending::Engine(event) => event,
        Pending::Shown(target, event) if s.images.target(&engine.engine, *target) => event,
        Pending::Shown(..) => {
            s.pending.pop_front();
            return true;
        }
    };
    // Posting a companion input captures the engine events ahead of it. Park any arrivals
    // since then while transferring and running this front entry.
    let ordered = !cfg!(test) || SEED != POP_THEN_POST;
    let later = (ordered && !engine.engine.posted().is_empty())
        .then(|| std::mem::take(engine.engine.posted()));
    let verdict = engine.post(event.clone());
    #[cfg(test)]
    if SEED == DUPLICATE_INPUT && verdict == Verdict::Queued {
        assert_eq!(engine.post(event.clone()), Verdict::Queued);
    }
    if verdict == Verdict::Queued || !ordered {
        s.pending.pop_front();
    }
    let accepted = if verdict == Verdict::Queued {
        exact_session_run(ptr::from_mut(&mut s.base).cast())
    } else {
        s.record(Err(format!(
            "post {verdict:?}; retry input when the queue has room"
        )))
    };
    if let Some(mut later) = later {
        let posted = s
            .base
            .engine()
            .expect("a posted turn retains its engine")
            .engine
            .posted();
        later.append(posted);
        *posted = later;
    }
    accepted
}

/// # Safety
/// Session is live and exclusive. Runs the posted inputs that precede the caller's input.
#[cfg(any(feature = "reports", test))]
pub unsafe fn drain_input(raw: *mut c_void) -> bool {
    drain_checked::<0>(raw)
}

#[cfg(any(feature = "reports", test))]
unsafe fn drain_checked<const SEED: u8>(raw: *mut c_void) -> bool {
    while {
        let s = &mut *raw.cast::<ImageSession>();
        !s.pending.is_empty() || s.base.engine().is_ok_and(|e| !e.engine.posted().is_empty())
    } {
        if !run_pending::<SEED>(raw) {
            return false;
        }
    }
    true
}

/// # Safety
/// Session is live and exclusive. The clock reading follows earlier posted inputs.
#[no_mangle]
#[cfg(any(feature = "reports", test))]
pub unsafe extern "C" fn exact_images_wake(raw: *mut c_void, now: f64) -> bool {
    drain_input(raw) && inputs::exact_session_wake(raw, now)
}

unsafe fn read<'a>(bytes: *const u8, len: usize) -> Result<&'a str, String> {
    if bytes.is_null() {
        return Err("text bytes are absent; supply UTF-8 input".into());
    }
    std::str::from_utf8(slice::from_raw_parts(bytes, len)).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "../export.rs"]
mod export;

/// Admit a scroll against the image publication, which has its own revision sequence.
/// The standalone companion report archive and the resident host select this entry.
/// # Safety
/// The session is live and exclusive; target is readable.
#[cfg(any(feature = "reports", test))]
pub unsafe fn scroll(raw: *mut c_void, session: u64, target: *const Target, offset: f64) -> bool {
    scroll_checked::<0>(raw, session, target, offset)
}

#[cfg(any(feature = "reports", test))]
const SKIP_EARLIER_INPUT: u8 = 1;
#[cfg(any(feature = "reports", test))]
const KERNEL_SLOT_ONLY: u8 = 2;
#[cfg(any(feature = "reports", test))]
const REFUSE_DROPPED_SCROLL: u8 = 3;
#[cfg(any(feature = "reports", test))]
const ALLOW_OLD_SCROLL: u8 = 4;
#[cfg(any(feature = "reports", test))]
const POP_THEN_POST: u8 = 5;
#[cfg(test)]
const DUPLICATE_INPUT: u8 = 6;

#[cfg(any(feature = "reports", test))]
unsafe fn scroll_checked<const SEED: u8>(
    raw: *mut c_void,
    session: u64,
    target: *const Target,
    offset: f64,
) -> bool {
    let t = *target;
    let s = &mut *raw.cast::<ImageSession>();
    let header = s.images.producer.snapshot().header;
    if session != header.session || !offset.is_finite() {
        return s.record(Err(
            "invalid image scroll; report a finite offset from the current session".into(),
        ));
    }
    if SEED != SKIP_EARLIER_INPUT && !drain_checked::<SEED>(raw) {
        return false;
    }
    let s = &mut *raw.cast::<ImageSession>();
    let result = s.base.engine().and_then(|e| {
        let resolved = if SEED == KERNEL_SLOT_ONLY {
            e.engine
                .image_read(|k, _, _| {
                    k.node(t.node)
                        .is_some_and(|n| n.key.generation == t.generation)
                })
                .unwrap_or(false)
        } else {
            if SEED == ALLOW_OLD_SCROLL {
                s.images.scroll_target::<_, true>(&e.engine, t)?
            } else {
                s.images.scroll_target::<_, false>(&e.engine, t)?
            }
        };
        let value = offset.to_string().into_bytes();
        let record = Observation {
            session,
            generation: header.generation,
            revision: t.revision,
            node: t.node,
            node_generation: t.generation,
            kind: scene::Observed::Scroll as u32,
            phase: scene::Phase::Changed as u32,
            value_count: value.len() as u32,
            ..Observation::default()
        };
        Ok(e.engine.image_scroll(record, value, offset, resolved))
    });
    match result {
        Ok(Verdict::Accepted | Verdict::Idle) => exact_session_run(raw),
        Ok(Verdict::Dropped) if SEED != REFUSE_DROPPED_SCROLL => true,
        Ok(v) => s.record(Err(format!("scroll {v:?}; inspect the engine record"))),
        Err(error) => s.record(Err(error)),
    }
}

#[cfg(test)]
#[path = "../tests/scroll/check.rs"]
mod scroll_tests;
