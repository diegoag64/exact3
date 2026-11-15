//! The synchronous M0 boot adapter. Boot belongs to the closed synchronous set.
//! All state and callback ownership belongs to one session (LLP 1177 §2).
use exact_kernel::{Kernel, Offer, TextMeasureRequest, TextMeasurer, TextMetrics};
use exact_plan::{Plan, Value};
use exact_runner::runner::RunnerLinks;
use exact_runner::{DataError, DataSource, Runner, Viewport};
use exact_scene::{Header, Metrics, Node, Revision};
use std::{ffi::c_void, ptr, slice};

pub type Measure = unsafe extern "C" fn(*const u8, usize, f32, f32, *mut Metrics);

struct PlatformMeasure(Measure);
impl TextMeasurer for PlatformMeasure {
    fn measure(&mut self, request: &TextMeasureRequest<'_>) -> TextMetrics {
        let text: String = request.runs.iter().map(|r| r.text.as_ref()).collect();
        let width = match request.width {
            exact_kernel::AxisOffer::Definite(w) => w,
            _ => f32::MAX,
        };
        let mut m = Metrics {
            width: f32::NAN,
            height: f32::NAN,
            baseline: f32::NAN,
        };
        // The callback is borrowed for the session's lifetime and never retained elsewhere.
        unsafe {
            (self.0)(
                text.as_ptr(),
                text.len(),
                request.runs[0].style.font_size,
                width,
                &mut m,
            )
        };
        TextMetrics {
            width: m.width,
            height: m.height,
            first_baseline: Some(m.baseline),
            pending: false,
        }
    }
}

pub struct NoData;
impl DataSource for NoData {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::Unavailable(format!(
            "M0 has no data source {name}; use a static plan"
        )))
    }
}

pub struct Session {
    runner: Option<Runner<NoData>>,
    id: u64,
    /// The sequence of the last revision the host took; a published revision follows it.
    taken: u64,
    pending: Option<Revision>,
    error: String,
}

fn metrics(width: f32, height: f32, font: f32) -> Result<(), String> {
    if [width, height, font]
        .iter()
        .all(|x| x.is_finite() && *x > 0.0)
    {
        Ok(())
    } else {
        Err("invalid viewport or body font; supply positive finite platform metrics".into())
    }
}

fn lay_out(runner: &mut Runner<NoData>, width: f32, height: f32) -> Result<(), String> {
    for root in runner.roots() {
        runner
            .kernel_mut()
            .compute_layout(root, Offer::definite(width, height))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

impl Session {
    pub fn boot(
        bytes: &[u8],
        id: u64,
        width: f32,
        height: f32,
        font: f32,
        measure: Box<dyn TextMeasurer>,
    ) -> Result<Self, String> {
        metrics(width, height, font)?;
        let plan =
            Plan::decode(bytes).map_err(|e| format!("plan refused: {e}; rebuild the plan"))?;
        let mut runner = Runner::boot_with_delivery_linked(
            RunnerLinks::CORE,
            plan,
            NoData,
            Kernel::new(measure),
            None,
            Vec::new(),
            Default::default(),
            Viewport::sized(width as f64, height as f64),
            "/",
        )
        .map_err(|e| format!("boot refused: {e:?}; compile a static hello plan"))?;
        runner
            .set_root_font_size(font as f64)
            .map_err(|e| format!("{e:?}"))?;
        lay_out(&mut runner, width, height)?;
        let revision = Revision::first(runner.kernel(), id)?;
        Ok(Self {
            runner: Some(runner),
            id,
            taken: 0,
            pending: Some(revision),
            error: String::new(),
        })
    }

    /// A new viewport or body size, laid out and published as the next revision. Resize is in
    /// the closed synchronous set (LLP 1172.005 E4): the platform's layout pass applies the
    /// revision in the same turn, as a hand-built screen lays out. A revision not yet taken is
    /// replaced, since each is a whole snapshot.
    pub fn resize(&mut self, width: f32, height: f32, font: f32) -> Result<(), String> {
        metrics(width, height, font)?;
        let runner = self
            .runner
            .as_mut()
            .ok_or("the session did not boot; create it again")?;
        runner
            .set_viewport(width as f64, height as f64)
            .map_err(|e| format!("viewport refused: {e:?}"))?;
        runner
            .set_root_font_size(font as f64)
            .map_err(|e| format!("body font refused: {e:?}"))?;
        lay_out(runner, width, height)?;
        self.pending = Some(Revision::after(runner.kernel(), self.id, self.taken)?);
        Ok(())
    }

    pub fn open(&mut self, location: &str) -> bool {
        // Location spelling remains provisional; no navigation state is kept in the host.
        if location != "exact3:///" {
            self.error =
                format!("unknown location {location}; open exact3:/// (the root location)");
            return false;
        }
        if self.runner.is_none() {
            return false;
        }
        self.error.clear();
        true
    }

    pub fn take(&mut self) -> Option<Revision> {
        let revision = self.pending.take()?;
        self.taken = revision.header.sequence;
        Some(revision)
    }

    pub fn site(&self, node: u32) -> Option<u32> {
        self.runner.as_ref()?.site_of(node).map(|(site, _)| site.0)
    }
}

/// # Safety
/// Bytes must be readable for len; the callback must remain callable until free.
#[no_mangle]
pub unsafe extern "C" fn exact_session_create(
    bytes: *const u8,
    len: usize,
    id: u64,
    width: f32,
    height: f32,
    font: f32,
    measure: Option<Measure>,
) -> *mut c_void {
    let result = if bytes.is_null() || len == 0 {
        Err("empty plan; embed a compiled hello plan".into())
    } else if let Some(measure) = measure {
        Session::boot(
            slice::from_raw_parts(bytes, len),
            id,
            width,
            height,
            font,
            Box::new(PlatformMeasure(measure)),
        )
    } else {
        Err("missing text measurer; supply the platform callback".into())
    };
    Box::into_raw(Box::new(result.unwrap_or_else(|error| Session {
        runner: None,
        id,
        taken: 0,
        pending: None,
        error,
    })))
    .cast()
}

/// # Safety
/// Session must be live and exclusively borrowed; URL must be readable for len.
#[no_mangle]
pub unsafe extern "C" fn exact_session_open(
    session: *mut c_void,
    url: *const u8,
    len: usize,
) -> bool {
    let Some(session) = session.cast::<Session>().as_mut() else {
        return false;
    };
    if url.is_null() {
        session.error = "missing location; open exact3:///".into();
        return false;
    }
    match std::str::from_utf8(slice::from_raw_parts(url, len)) {
        Ok(url) => session.open(url),
        Err(_) => {
            session.error = "invalid UTF-8 location; open exact3:///".into();
            false
        }
    }
}

/// # Safety
/// Session must be live and exclusively borrowed. On true, take the revision it published.
#[no_mangle]
pub unsafe extern "C" fn exact_session_resize(
    session: *mut c_void,
    width: f32,
    height: f32,
    font: f32,
) -> bool {
    let Some(session) = session.cast::<Session>().as_mut() else {
        return false;
    };
    match session.resize(width, height, font) {
        Ok(()) => true,
        Err(error) => {
            session.error = error;
            false
        }
    }
}

/// # Safety
/// Session and len must be live. Result is borrowed until the next session call.
#[no_mangle]
pub unsafe extern "C" fn exact_session_error(session: *const c_void, len: *mut usize) -> *const u8 {
    let session = &*session.cast::<Session>();
    *len = session.error.len();
    session.error.as_ptr()
}

/// # Safety
/// Session must be live and exclusively borrowed. Release each nonnull result once.
#[no_mangle]
pub unsafe extern "C" fn exact_session_take(session: *mut c_void) -> *mut c_void {
    (*session.cast::<Session>())
        .take()
        .map_or(ptr::null_mut(), |r| Box::into_raw(Box::new(r)).cast())
}

/// # Safety
/// Session must be null or an unfreed pointer returned by create.
#[no_mangle]
pub unsafe extern "C" fn exact_session_free(session: *mut c_void) {
    if !session.is_null() {
        drop(Box::from_raw(session.cast::<Session>()));
    }
}

/// # Safety
/// Revision must be live. The returned header is borrowed until release.
#[no_mangle]
pub unsafe extern "C" fn exact_revision_header(revision: *const c_void) -> *const Header {
    &(*revision.cast::<Revision>()).header
}

/// # Safety
/// Revision must be live. Read only header.node_count elements, until release.
#[no_mangle]
pub unsafe extern "C" fn exact_revision_nodes(revision: *const c_void) -> *const Node {
    (*revision.cast::<Revision>()).nodes.as_ptr()
}

/// # Safety
/// Revision must be live. Read only header.utf8_count bytes, until release.
#[no_mangle]
pub unsafe extern "C" fn exact_revision_utf8(revision: *const c_void) -> *const u8 {
    (*revision.cast::<Revision>()).utf8.as_ptr()
}

/// # Safety
/// Revision must be null or an unreleased pointer returned by take.
#[no_mangle]
pub unsafe extern "C" fn exact_revision_release(revision: *mut c_void) {
    if !revision.is_null() {
        drop(Box::from_raw(revision.cast::<Revision>()));
    }
}

/// # Safety
/// Session must be live. Zero means the node has no source site.
#[no_mangle]
pub unsafe extern "C" fn exact_session_site(session: *const c_void, node: u32) -> u32 {
    (*session.cast::<Session>()).site(node).map_or(0, |s| s + 1)
}

#[cfg(test)]
mod tests;
