//! C ABI bridge for `WorldView.swift` (`apple/world/include/exact_world.h`, LLP 1187.000).
//!
//! Zero process-global state: every handle is heap-allocated and owned exclusively
//! by the mounting `WorldView` until `exact_world_close` reclaims it.

use crate::{
    WorldAnchor, WorldHaptic, WorldSession, WorldSurface, HAPTIC_IMPACT_LIGHT, MAX_RECORD_BYTES,
};
use exact_game_core::{
    components, Data, Game, Identity, Input, Player, PointerPhase, Registration, Sim, World,
};
use std::ffi::c_void;
use std::slice;
use std::sync::Arc;

type WakeFn = Option<extern "C" fn(usize)>;

struct WakeCallback {
    context: usize,
    signal: WakeFn,
    release: WakeFn,
}

impl WakeCallback {
    fn fire(&self) {
        if let Some(f) = self.signal {
            f(self.context);
        }
    }
}

impl Drop for WakeCallback {
    fn drop(&mut self) {
        if let Some(f) = self.release {
            f(self.context);
        }
    }
}

/// Opaque handle returned by [`exact_world_mount`] and freed by [`exact_world_close`].
pub struct ExactWorldHandle {
    session: WorldSession,
    #[cfg(target_vendor = "apple")]
    host_layer: Option<exact_gpu_metal::HostLayer>,
}

// Built-in minimal deterministic world used when no external game crate is linked
// into the thin static archive (exercises the complete frame thread + exactSurface
// + postMessage + touch pipeline on iOS Simulator & device).
const BRIDGE_IDENTITY: Identity = Identity {
    logic: 0x1187_0001,
    content: 1,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
struct BridgeState {
    taps: u32,
    messages: u32,
    width_px: u32,
    height_px: u32,
}

components! {
    saved: [BridgeState],
}

struct BridgeWorld;

impl Game for BridgeWorld {
    type Args = [u32; 2];

    fn registration() -> Registration {
        Registration::new().list(list())
    }

    fn setup(world: &mut World, size: &[u32; 2]) {
        world.spawn(BridgeState {
            taps: 0,
            messages: 0,
            width_px: size[0],
            height_px: size[1],
        });
    }

    fn tick(world: &mut World, input: &Input, _: &[u32; 2]) {
        let msgs = input
            .messages()
            .iter()
            .filter(|m| m.topic == "world.say")
            .count() as u32;
        let taps = input
            .player(Player(0))
            .pointers()
            .filter(|p| p.phase == PointerPhase::Down)
            .count() as u32;
        if msgs == 0 && taps == 0 {
            return;
        }
        world.query::<&mut BridgeState>().for_each(|mut st| {
            st.messages = st.messages.saturating_add(msgs);
            st.taps = st.taps.saturating_add(taps);
        });
    }
}

struct BridgeSurface {
    last: Option<(u32, u32, u32, u32)>,
    last_haptic_taps: u32,
}

impl WorldSurface for BridgeSurface {
    fn command_topic(&self) -> &str {
        "world.say"
    }

    fn record(&mut self, sim: &Sim) -> Option<String> {
        let mut st = BridgeState::default();
        sim.world().query::<&BridgeState>().for_each(|r| st = *r);
        let key = (st.taps, st.messages, st.width_px, st.height_px);
        if self.last == Some(key) {
            return None;
        }
        self.last = Some(key);
        Some(format!(
            "{{\"presented\":true,\"taps\":{},\"messages\":{},\"width\":{},\"height\":{}}}",
            st.taps, st.messages, st.width_px, st.height_px
        ))
    }

    fn anchors(&mut self, sim: &Sim, view_points: [f64; 2]) -> Vec<WorldAnchor> {
        let mut taps = 0u32;
        sim.world()
            .query::<&BridgeState>()
            .for_each(|r| taps = r.taps);
        vec![WorldAnchor {
            id: 1,
            screen_x: (view_points[0] as f32) * 0.5 + (taps as f32) * 4.0,
            screen_y: (view_points[1] as f32) * 0.5,
            depth: 2.0,
            visible: true,
        }]
    }

    fn take_haptics(&mut self, sim: &Sim) -> Vec<WorldHaptic> {
        let mut taps = 0u32;
        sim.world()
            .query::<&BridgeState>()
            .for_each(|r| taps = r.taps);
        if taps <= self.last_haptic_taps {
            return Vec::new();
        }
        let count = taps - self.last_haptic_taps;
        self.last_haptic_taps = taps;
        (0..count)
            .map(|_| WorldHaptic {
                kind: HAPTIC_IMPACT_LIGHT,
                intensity: 0.7,
                sharpness: 0.5,
            })
            .collect()
    }
}

fn decode_utf8<'a>(ptr: *const u8, len: usize) -> Option<&'a str> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: Caller passes a valid UTF-8 byte buffer of length `len` for the call duration.
    let bytes = unsafe { slice::from_raw_parts(ptr, len) };
    std::str::from_utf8(bytes).ok()
}

/// Mounts a world surface onto `metal_layer` and returns its owned handle.
///
/// # Safety
/// `surface_name` must point to `surface_name_len` valid UTF-8 bytes.
/// `wake_signal` and `wake_release`, if non-null, must be thread-safe C callbacks.
#[no_mangle]
pub unsafe extern "C" fn exact_world_mount(
    surface_name: *const u8,
    surface_name_len: usize,
    metal_layer: *mut c_void,
    width_px: u32,
    height_px: u32,
    scale: f32,
    wake_context: usize,
    wake_signal: WakeFn,
    wake_release: WakeFn,
) -> *mut ExactWorldHandle {
    let wake = Arc::new(WakeCallback {
        context: wake_context,
        signal: wake_signal,
        release: wake_release,
    });
    let Some(name) = decode_utf8(surface_name, surface_name_len) else {
        return std::ptr::null_mut();
    };
    let wake_fn: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake.fire());
    let pixels = [width_px.max(1), height_px.max(1)];
    #[cfg(target_vendor = "apple")]
    let host_layer = if !metal_layer.is_null() {
        objc2::MainThreadMarker::new().and_then(|main| {
            // SAFETY: `WorldView.swift` passes an unretained live `CAMetalLayer` pointer on main.
            let layer = unsafe { &*(metal_layer as *const objc2_quartz_core::CAMetalLayer) };
            exact_gpu_metal::HostLayer::new(layer, main).ok()
        })
    } else {
        None
    };

    #[cfg(target_vendor = "apple")]
    let started = if let Some(ref layer) = host_layer {
        let thread_layer = layer.clone();
        WorldSession::start_with_renderer_factory::<BridgeWorld, _, _, _>(
            name,
            pixels,
            1,
            BRIDGE_IDENTITY,
            BridgeSurface {
                last: None,
                last_haptic_taps: 0,
            },
            move || crate::metal::MetalHostRenderer::attach(&thread_layer, pixels),
            wake_fn,
        )
    } else {
        WorldSession::start::<BridgeWorld, _>(
            name,
            pixels,
            1,
            BRIDGE_IDENTITY,
            BridgeSurface {
                last: None,
                last_haptic_taps: 0,
            },
            wake_fn,
        )
    };

    #[cfg(not(target_vendor = "apple"))]
    let started = WorldSession::start::<BridgeWorld, _>(
        name,
        pixels,
        1,
        BRIDGE_IDENTITY,
        BridgeSurface {
            last: None,
            last_haptic_taps: 0,
        },
        wake_fn,
    );

    let Ok(session) = started else {
        return std::ptr::null_mut();
    };
    session.resize(pixels, scale.max(1.0));
    let handle = Box::new(ExactWorldHandle {
        session,
        #[cfg(target_vendor = "apple")]
        host_layer,
    });
    Box::into_raw(handle)
}

/// Updates the world's drawable size and backing scale.
///
/// # Safety
/// `handle` must be null or a live pointer returned by [`exact_world_mount`].
#[no_mangle]
pub unsafe extern "C" fn exact_world_resize(
    handle: *mut ExactWorldHandle,
    width_px: u32,
    height_px: u32,
    scale: f32,
) {
    let Some(h) = (unsafe { handle.as_ref() }) else {
        return;
    };
    let pixels = [width_px.max(1), height_px.max(1)];
    #[cfg(target_vendor = "apple")]
    if let Some(ref layer) = h.host_layer {
        if let Some(main) = objc2::MainThreadMarker::new() {
            let _ = layer.set_pixel_size(pixels, main);
        }
    }
    h.session.resize(pixels, scale.max(1.0));
}

/// Forwards a monotonic-timestamp touch/pointer event to the world thread.
///
/// # Safety
/// `handle` must be null or a live pointer returned by [`exact_world_mount`].
#[no_mangle]
pub unsafe extern "C" fn exact_world_pointer(
    handle: *mut ExactWorldHandle,
    phase: u8,
    x: f64,
    y: f64,
    timestamp_s: f64,
) {
    let Some(h) = (unsafe { handle.as_ref() }) else {
        return;
    };
    let phase = match phase {
        0 => PointerPhase::Down,
        1 => PointerPhase::Move,
        2 => PointerPhase::Up,
        _ => PointerPhase::Cancel,
    };
    h.session.pointer(phase, [x, y], timestamp_s);
}

/// Forwards a hardware key press/release to the world thread.
///
/// # Safety
/// `handle` must be null or live; `code` must point to `code_len` UTF-8 bytes.
#[no_mangle]
pub unsafe extern "C" fn exact_world_key(
    handle: *mut ExactWorldHandle,
    code: *const u8,
    code_len: usize,
    down: bool,
    timestamp_s: f64,
) {
    let Some(h) = (unsafe { handle.as_ref() }) else {
        return;
    };
    let Some(name) = decode_utf8(code, code_len) else {
        return;
    };
    h.session.action(name, down, timestamp_s);
}

/// Releases a Contract `postMessage(text, surface)` command to the world thread.
///
/// # Safety
/// `handle` must be null or live; `text` must point to `text_len` UTF-8 bytes.
#[no_mangle]
pub unsafe extern "C" fn exact_world_post_message(
    handle: *mut ExactWorldHandle,
    text: *const u8,
    text_len: usize,
) -> bool {
    let Some(h) = (unsafe { handle.as_ref() }) else {
        return false;
    };
    let Some(msg) = decode_utf8(text, text_len) else {
        return false;
    };
    h.session.post_message(msg).is_ok()
}

/// Copies the newest coalesced `exactSurface` JSON record into `out_buf` and
/// returns the UTF-8 byte length written (0 if no fresher record is waiting or
/// if `out_cap` is too small).
///
/// # Safety
/// `handle` must be null or live; `out_buf` must be writable for `out_cap` bytes.
#[no_mangle]
pub unsafe extern "C" fn exact_world_take_record(
    handle: *mut ExactWorldHandle,
    out_buf: *mut u8,
    out_cap: usize,
) -> usize {
    let Some(h) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    if out_buf.is_null() || out_cap == 0 {
        return 0;
    }
    let Some(json) = h.session.take_record() else {
        return 0;
    };
    let bytes = json.as_bytes();
    if bytes.len() > out_cap || bytes.len() > MAX_RECORD_BYTES {
        return 0;
    }
    // SAFETY: Caller guarantees `out_buf` is valid for `out_cap >= bytes.len()` bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, bytes.len());
    }
    bytes.len()
}

/// Copies the newest coalesced projected 3D anchors into `out_buf` and returns
/// the number of anchors written (0 if no fresher anchor set is waiting).
///
/// # Safety
/// `handle` must be null or live; `out_buf` must be writable for `out_cap` elements.
#[no_mangle]
pub unsafe extern "C" fn exact_world_take_anchors(
    handle: *mut ExactWorldHandle,
    out_buf: *mut WorldAnchor,
    out_cap: usize,
) -> usize {
    let Some(h) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    if out_buf.is_null() || out_cap == 0 {
        return 0;
    }
    let Some(anchors) = h.session.take_anchors() else {
        return 0;
    };
    let count = anchors.len().min(out_cap);
    // SAFETY: Caller guarantees `out_buf` is writable for `out_cap >= count` elements.
    unsafe {
        std::ptr::copy_nonoverlapping(anchors.as_ptr(), out_buf, count);
    }
    count
}

/// Drains queued haptic cues into `out_buf` and returns the number written.
///
/// # Safety
/// `handle` must be null or live; `out_buf` must be writable for `out_cap` elements.
#[no_mangle]
pub unsafe extern "C" fn exact_world_take_haptics(
    handle: *mut ExactWorldHandle,
    out_buf: *mut WorldHaptic,
    out_cap: usize,
) -> usize {
    let Some(h) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    if out_buf.is_null() || out_cap == 0 {
        return 0;
    }
    let haptics = h.session.take_haptics();
    let count = haptics.len().min(out_cap);
    // SAFETY: Caller guarantees `out_buf` is writable for `out_cap >= count` elements.
    unsafe {
        std::ptr::copy_nonoverlapping(haptics.as_ptr(), out_buf, count);
    }
    count
}

/// Returns the cumulative number of frames presented while visible.
///
/// # Safety
/// `handle` must be null or a live pointer returned by [`exact_world_mount`].
#[no_mangle]
pub unsafe extern "C" fn exact_world_frame_count(handle: *mut ExactWorldHandle) -> u64 {
    unsafe { handle.as_ref() }
        .map(|h| h.session.frame_count())
        .unwrap_or(0)
}

/// Sets view visibility (`didMoveToWindow`).
///
/// # Safety
/// `handle` must be null or a live pointer returned by [`exact_world_mount`].
#[no_mangle]
pub unsafe extern "C" fn exact_world_set_visible(handle: *mut ExactWorldHandle, visible: bool) {
    if let Some(h) = unsafe { handle.as_ref() } {
        h.session.set_visible(visible);
    }
}

/// Sets lifecycle suspension (`willResignActive` / `didBecomeActive`).
///
/// # Safety
/// `handle` must be null or a live pointer returned by [`exact_world_mount`].
#[no_mangle]
pub unsafe extern "C" fn exact_world_set_suspended(handle: *mut ExactWorldHandle, suspended: bool) {
    if let Some(h) = unsafe { handle.as_ref() } {
        h.session.set_suspended(suspended);
    }
}

/// Stops and joins the world thread and releases the handle and wake context.
///
/// # Safety
/// `handle` must be null or a pointer returned by [`exact_world_mount`] that
/// has not already been closed.
#[no_mangle]
pub unsafe extern "C" fn exact_world_close(handle: *mut ExactWorldHandle) {
    if handle.is_null() {
        return;
    }
    // SAFETY: Ownership transfers back from the host to Rust exactly once.
    let boxed = unsafe { Box::from_raw(handle) };
    boxed.session.close();
    #[cfg(target_vendor = "apple")]
    if let Some(layer) = boxed.host_layer {
        let _ = layer.release();
    }
}
