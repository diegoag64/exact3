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
    pending: std::collections::VecDeque<(Target, Event)>,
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
    s.pending.push_back((*t, Event::Press { node: (*t).node }));
    true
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

unsafe fn read<'a>(bytes: *const u8, len: usize) -> Result<&'a str, String> {
    if bytes.is_null() {
        return Err("text bytes are absent; supply UTF-8 input".into());
    }
    std::str::from_utf8(slice::from_raw_parts(bytes, len)).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "../export.rs"]
mod export;

/// The development catalogue admits a scroll against the image publication, whose
/// revision is independent of the core publication. The generic is instantiated only
/// by that catalogue, so released image products gain no optional input entry.
/// # Safety
/// The session is live and exclusive, with earlier commands settled; target is readable.
pub unsafe fn development_scroll<const DEVELOPMENT: bool>(
    raw: *mut c_void,
    session: u64,
    target: *const Target,
    offset: f64,
) -> bool {
    let s = &mut *raw.cast::<ImageSession>();
    let t = *target;
    let held = s.images.producer.snapshot();
    let shown = held
        .item(t.node)
        .is_some_and(|n| n.node.generation == t.generation);
    let current = s
        .base
        .engine()
        .ok()
        .and_then(|e| {
            e.engine.image_read(|k, _, _| {
                k.node(t.node)
                    .is_some_and(|n| n.key.generation == t.generation)
            })
        })
        .unwrap_or(false);
    if !DEVELOPMENT
        || session != held.header.session
        || t.revision != held.header.revision
        || !shown
        || !current
        || !offset.is_finite()
    {
        return s.record(Err(
            "scroll target is stale; inspect the current image publication before scrolling".into(),
        ));
    }
    let event = Event::Scroll {
        node: t.node,
        motion: ScrollMotion::Offset(offset),
        position: None,
    };
    s.base.post(event) && exact_session_run(raw)
}
