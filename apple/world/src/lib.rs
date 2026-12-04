//! iOS UIKit World Host link unit (LLP 1187.000 U1–U3 & C1).
//!
//! Runs an [`exact_game_core::Game`] simulation on a dedicated world thread
//! bound to one UIKit `WorldView` (`CAMetalLayer`), coalesces plain JSON
//! surface records (`<= 65,536` bytes) into a single main-thread slot for
//! `exactSurface(<name>)`, and forwards bounded `postMessage(text, <name>)`
//! commands and monotonic-timestamp touch/action inputs without blocking UIKit.
//!
//! Holds zero process-global state; every resource is owned by [`WorldSession`].

#[allow(unsafe_code)]
pub mod ffi;
#[cfg(target_vendor = "apple")]
pub mod metal;

use exact_game_core::{
    data, Game, Identity, Inbound, InputEvent, InputKind, Player, Pointer, PointerPhase, Sim,
};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Maximum UTF-8 byte length of a single `exactSurface` JSON record or
/// `postMessage` text command across the world host boundary.
pub const MAX_RECORD_BYTES: usize = 65_536;

/// Maximum number of queued `postMessage` commands buffered before the world
/// thread drains them (matches `host/web-js/commands.js`).
pub const MAX_PENDING_POSTS: usize = 64;

/// Maximum projected 3D-to-2D world anchors carried across one frame hand-off.
pub const MAX_ANCHORS: usize = 128;

/// Maximum queued haptic cues buffered before the UIKit main thread drains them.
pub const MAX_PENDING_HAPTICS: usize = 32;

/// Haptic cue kind constants matching `ExactWorldHaptic::kind` in `exact_world.h`.
pub const HAPTIC_IMPACT_LIGHT: u8 = 0;
pub const HAPTIC_IMPACT_MEDIUM: u8 = 1;
pub const HAPTIC_IMPACT_HEAVY: u8 = 2;
pub const HAPTIC_SELECTION: u8 = 3;
pub const HAPTIC_NOTIFY_SUCCESS: u8 = 4;
pub const HAPTIC_NOTIFY_WARNING: u8 = 5;
pub const HAPTIC_NOTIFY_ERROR: u8 = 6;

/// Projected 3D world-space anchor in logical UIKit view points, carried across
/// the frame-thread boundary without triggering a Contract HUD commit.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldAnchor {
    pub id: u32,
    pub screen_x: f32,
    pub screen_y: f32,
    pub depth: f32,
    pub visible: bool,
}

/// Synchronized haptic cue emitted by a game world for public UIKit feedback
/// generators (`UIImpactFeedbackGenerator`, `UISelectionFeedbackGenerator`,
/// `UINotificationFeedbackGenerator`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldHaptic {
    pub kind: u8,
    pub intensity: f32,
    pub sharpness: f32,
}

/// Pluggable renderer seam owned by the dedicated world frame thread.
/// Constructed on the frame thread via [`WorldSession::start_with_renderer_factory`]
/// so `!Send` GPU executors (such as `MetalDevice::for_host`) never cross threads
/// or touch the UIKit main thread (LLP 1187.000 A1).
pub trait WorldRenderer: 'static {
    /// Updates backing pixel dimensions and display scale after `layoutSubviews`.
    fn resize(&mut self, _pixels: [u32; 2], _scale: f32) {}

    /// Updates surface visibility (`didMoveToWindow`).
    fn set_visible(&mut self, _visible: bool) {}

    /// Presents one frame for `sim`; returns `true` when a frame was presented.
    fn render(&mut self, _sim: &Sim) -> bool {
        true
    }
}

/// Default headless/pacing renderer used when no GPU backend is attached.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullRenderer;

impl WorldRenderer for NullRenderer {}

/// Touch/pointer/action/lifecycle event delivered from the UIKit main thread to
/// the dedicated world frame thread.
#[derive(Clone, Debug, PartialEq)]
pub enum WorldInput {
    /// Touch or pointer contact phase at logical points `(x, y)` with UIKit
    /// monotonic event timestamp in seconds.
    Pointer {
        phase: PointerPhase,
        at: [f64; 2],
        timestamp_s: f64,
    },
    /// Logical action pressed or released with monotonic timestamp.
    Action {
        name: String,
        down: bool,
        timestamp_s: f64,
    },
    /// Text command released from Contract UI via `postMessage(text, surface)`.
    Message(String),
    /// Drawable pixel dimensions and backing scale updated by `layoutSubviews`.
    Resize { pixels: [u32; 2], scale: f32 },
    /// View visibility changed (`didMoveToWindow`).
    Visible(bool),
    /// App lifecycle suspension (`willResignActive` / `didBecomeActive`).
    Suspend(bool),
    /// Advance `n` simulation ticks immediately (used by display-link pacing or tests).
    Step(u64),
    /// Shut down the world thread cleanly.
    Close,
}

/// Producer implemented by a mounted game world to supply plain JSON surface
/// records for `exactSurface(<name>)`, optional projected 3D world anchors,
/// optional haptic cues, and its inbound message topic.
pub trait WorldSurface: Send + 'static {
    /// Topic used when delivering `postMessage(text, surface)` into `Sim`.
    fn command_topic(&self) -> &str;

    /// Returns a newer plain JSON object string (`<= MAX_RECORD_BYTES`) when
    /// the surface record changed since the previous frame, or `None`.
    fn record(&mut self, sim: &Sim) -> Option<String>;

    /// Projects world-space callout anchors into logical UIKit view points.
    /// Updating anchors never triggers an `exactSurface` JSON commit.
    fn anchors(&mut self, _sim: &Sim, _view_points: [f64; 2]) -> Vec<WorldAnchor> {
        Vec::new()
    }

    /// Drains any synchronized haptic cues produced by the latest ticks.
    fn take_haptics(&mut self, _sim: &Sim) -> Vec<WorldHaptic> {
        Vec::new()
    }
}

/// Single-slot coalescing record mailbox shared between the world thread and
/// the UIKit main thread.
pub type SurfaceSlot = Arc<Mutex<Option<String>>>;

/// Single-slot coalescing anchor mailbox shared between the world thread and
/// the UIKit main thread.
pub type AnchorSlot = Arc<Mutex<Option<Vec<WorldAnchor>>>>;

/// Bounded FIFO haptic queue drained by the UIKit main thread on wakeup.
pub type HapticQueue = Arc<Mutex<Vec<WorldHaptic>>>;

/// Session-owned handle to one running UIKit world on its dedicated thread.
/// Dropping [`WorldSession`] asks the world thread to exit and joins it.
pub struct WorldSession {
    surface_name: String,
    tx: Sender<WorldInput>,
    slot: SurfaceSlot,
    anchors: AnchorSlot,
    haptics: HapticQueue,
    frames_presented: Arc<AtomicU64>,
    queued_posts: Arc<AtomicUsize>,
    thread: Option<JoinHandle<()>>,
}

impl WorldSession {
    /// Spawns a dedicated frame thread owning `Sim` and `surface` with the
    /// default [`NullRenderer`], invoking `wake` whenever a fresher record,
    /// projected anchor set, or haptic cue is ready.
    pub fn start<G, S>(
        surface_name: impl Into<String>,
        args: G::Args,
        seed: u64,
        identity: Identity,
        surface: S,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String>
    where
        G: Game,
        G::Args: Send + 'static,
        S: WorldSurface,
    {
        Self::start_with_renderer::<G, S, NullRenderer>(
            surface_name,
            args,
            seed,
            identity,
            surface,
            NullRenderer,
            wake,
        )
    }

    /// Spawns a dedicated frame thread owning `Sim`, `surface`, and `renderer`.
    pub fn start_with_renderer<G, S, R>(
        surface_name: impl Into<String>,
        args: G::Args,
        seed: u64,
        identity: Identity,
        surface: S,
        renderer: R,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String>
    where
        G: Game,
        G::Args: Send + 'static,
        S: WorldSurface,
        R: WorldRenderer + Send,
    {
        Self::start_with_renderer_factory::<G, S, R, _>(
            surface_name,
            args,
            seed,
            identity,
            surface,
            move || Ok(renderer),
            wake,
        )
    }

    /// Spawns a dedicated frame thread that constructs its (`!Send`) renderer
    /// via `make_renderer` on the frame thread itself (LLP 1187.000 A1).
    pub fn start_with_renderer_factory<G, S, R, F>(
        surface_name: impl Into<String>,
        args: G::Args,
        seed: u64,
        identity: Identity,
        mut surface: S,
        make_renderer: F,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String>
    where
        G: Game,
        G::Args: Send + 'static,
        S: WorldSurface,
        R: WorldRenderer,
        F: FnOnce() -> Result<R, String> + Send + 'static,
    {
        let surface_name = surface_name.into();
        if surface_name.trim().is_empty() {
            return Err("world surface name must not be empty".into());
        }
        let (tx, rx) = mpsc::channel();
        let slot: SurfaceSlot = Arc::new(Mutex::new(None));
        let anchors: AnchorSlot = Arc::new(Mutex::new(None));
        let haptics: HapticQueue = Arc::new(Mutex::new(Vec::new()));
        let frames_presented = Arc::new(AtomicU64::new(0));
        let queued_posts = Arc::new(AtomicUsize::new(0));
        let (boot_tx, boot_rx) = mpsc::sync_channel::<Result<(), String>>(1);

        let thread_slot = slot.clone();
        let thread_anchors = anchors.clone();
        let thread_haptics = haptics.clone();
        let thread_frames = frames_presented.clone();
        let thread_posts = queued_posts.clone();
        let thread_name = format!("exact-world-{surface_name}");
        let handle = thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                let mut renderer = match make_renderer() {
                    Ok(renderer) => renderer,
                    Err(err) => {
                        let _ = boot_tx.send(Err(format!("world renderer refused: {err}")));
                        return;
                    }
                };
                let mut sim = match Sim::new::<G>(args, seed, identity) {
                    Ok(sim) => sim,
                    Err(err) => {
                        let _ = boot_tx.send(Err(format!("world boot refused: {err:?}")));
                        return;
                    }
                };
                let mut last_anchors = Vec::new();
                let initial_view = [390.0_f64, 844.0_f64];
                // Publish initial frame outputs before signaling boot ready so callers
                // observe deterministic first state immediately after `start`.
                sim.step(1);
                if renderer.render(&sim) {
                    thread_frames.fetch_add(1, Ordering::Relaxed);
                }
                publish_outputs(
                    &mut surface,
                    &sim,
                    initial_view,
                    &mut last_anchors,
                    &thread_slot,
                    &thread_anchors,
                    &thread_haptics,
                    &wake,
                );
                let _ = boot_tx.send(Ok(()));
                run_world_loop(
                    sim,
                    surface,
                    renderer,
                    rx,
                    initial_view,
                    last_anchors,
                    thread_slot,
                    thread_anchors,
                    thread_haptics,
                    thread_frames,
                    thread_posts,
                    wake,
                );
            })
            .map_err(|e| format!("failed to spawn world thread: {e}"))?;

        match boot_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                surface_name,
                tx,
                slot,
                anchors,
                haptics,
                frames_presented,
                queued_posts,
                thread: Some(handle),
            }),
            Ok(Err(err)) => {
                let _ = handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = handle.join();
                Err("world thread exited before boot completed".into())
            }
        }
    }

    /// Surface name bound to `exactSurface(<name>)`.
    pub fn surface_name(&self) -> &str {
        &self.surface_name
    }

    /// Enqueues a touch/pointer event with its monotonic UIKit timestamp.
    pub fn pointer(&self, phase: PointerPhase, at: [f64; 2], timestamp_s: f64) -> bool {
        self.tx
            .send(WorldInput::Pointer {
                phase,
                at,
                timestamp_s,
            })
            .is_ok()
    }

    /// Enqueues a logical action press/release with its monotonic UIKit timestamp.
    pub fn action(&self, name: impl Into<String>, down: bool, timestamp_s: f64) -> bool {
        self.tx
            .send(WorldInput::Action {
                name: name.into(),
                down,
                timestamp_s,
            })
            .is_ok()
    }

    /// Updates drawable pixel size and display scale from `layoutSubviews`.
    pub fn resize(&self, pixels: [u32; 2], scale: f32) -> bool {
        self.tx.send(WorldInput::Resize { pixels, scale }).is_ok()
    }

    /// Updates visibility from `didMoveToWindow`.
    pub fn set_visible(&self, visible: bool) -> bool {
        self.tx.send(WorldInput::Visible(visible)).is_ok()
    }

    /// Suspends or resumes simulation stepping on app lifecycle edges.
    pub fn set_suspended(&self, suspended: bool) -> bool {
        self.tx.send(WorldInput::Suspend(suspended)).is_ok()
    }

    /// Requests `ticks` simulation steps immediately.
    pub fn step(&self, ticks: u64) -> bool {
        self.tx.send(WorldInput::Step(ticks)).is_ok()
    }

    /// Releases a `postMessage(text, surface)` command to the world thread in
    /// FIFO order, enforcing the 65,536-byte limit and 64-command queue cap.
    pub fn post_message(&self, text: impl Into<String>) -> Result<(), String> {
        let text = text.into();
        if text.len() > MAX_RECORD_BYTES {
            return Err(format!(
                "postMessage exceeds {MAX_RECORD_BYTES} bytes ({})",
                text.len()
            ));
        }
        let prev = self.queued_posts.fetch_add(1, Ordering::AcqRel);
        if prev >= MAX_PENDING_POSTS {
            self.queued_posts.fetch_sub(1, Ordering::AcqRel);
            return Err(format!(
                "postMessage dropped: {MAX_PENDING_POSTS} posts already wait for surface \"{}\"",
                self.surface_name
            ));
        }
        if self.tx.send(WorldInput::Message(text)).is_err() {
            self.queued_posts.fetch_sub(1, Ordering::AcqRel);
            return Err("world thread is closed".into());
        }
        Ok(())
    }

    /// Takes the newest coalesced `exactSurface` JSON record published by the
    /// world thread, if one arrived since the previous take.
    pub fn take_record(&self) -> Option<String> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Takes the newest coalesced projected 3D anchor list, if updated since
    /// the previous take.
    pub fn take_anchors(&self) -> Option<Vec<WorldAnchor>> {
        self.anchors
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// Drains all queued synchronized haptic cues in FIFO order.
    pub fn take_haptics(&self) -> Vec<WorldHaptic> {
        let mut queue = self.haptics.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *queue)
    }

    /// Total frames presented by the world's [`WorldRenderer`] while visible.
    pub fn frame_count(&self) -> u64 {
        self.frames_presented.load(Ordering::Relaxed)
    }

    /// Stops and joins the world thread cleanly.
    pub fn close(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        let _ = self.tx.send(WorldInput::Close);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WorldSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[allow(clippy::too_many_arguments)]
fn publish_outputs<S: WorldSurface>(
    surface: &mut S,
    sim: &Sim,
    view_points: [f64; 2],
    last_anchors: &mut Vec<WorldAnchor>,
    slot: &SurfaceSlot,
    anchors_slot: &AnchorSlot,
    haptics_queue: &HapticQueue,
    wake: &Arc<dyn Fn() + Send + Sync>,
) {
    let mut woke = false;

    if let Some(json) = surface.record(sim) {
        let trimmed = json.trim();
        if json.len() <= MAX_RECORD_BYTES && trimmed.starts_with('{') && trimmed.ends_with('}') {
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(json);
            woke = true;
        }
    }

    let mut next_anchors = surface.anchors(sim, view_points);
    if next_anchors.len() > MAX_ANCHORS {
        next_anchors.truncate(MAX_ANCHORS);
    }
    if next_anchors != *last_anchors {
        *last_anchors = next_anchors.clone();
        *anchors_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(next_anchors);
        woke = true;
    }

    let cues = surface.take_haptics(sim);
    if !cues.is_empty() {
        let mut queue = haptics_queue.lock().unwrap_or_else(|e| e.into_inner());
        for mut cue in cues {
            if queue.len() >= MAX_PENDING_HAPTICS {
                break;
            }
            cue.intensity = if cue.intensity.is_finite() {
                cue.intensity.clamp(0.0, 1.0)
            } else {
                0.5
            };
            cue.sharpness = if cue.sharpness.is_finite() {
                cue.sharpness.clamp(0.0, 1.0)
            } else {
                0.5
            };
            queue.push(cue);
        }
        woke = true;
    }

    if woke {
        wake();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_world_loop<S: WorldSurface, R: WorldRenderer>(
    mut sim: Sim,
    mut surface: S,
    mut renderer: R,
    rx: Receiver<WorldInput>,
    mut view_points: [f64; 2],
    mut last_anchors: Vec<WorldAnchor>,
    slot: SurfaceSlot,
    anchors_slot: AnchorSlot,
    haptics_queue: HapticQueue,
    frames_presented: Arc<AtomicU64>,
    queued_posts: Arc<AtomicUsize>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    let mut visible = true;
    let mut suspended = false;
    let mut last_timestamp_s = 0.0_f64;

    loop {
        let first = match rx.recv_timeout(Duration::from_millis(16)) {
            Ok(ev) => Some(ev),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };

        let mut dirty = false;
        let mut requested_steps = 0u64;
        let mut iter_events = Vec::new();
        if let Some(ev) = first {
            iter_events.push(ev);
        }
        while let Ok(ev) = rx.try_recv() {
            iter_events.push(ev);
        }

        for ev in iter_events {
            match ev {
                WorldInput::Close => return,
                WorldInput::Visible(v) => {
                    visible = v;
                    renderer.set_visible(v);
                }
                WorldInput::Suspend(s) => suspended = s,
                WorldInput::Resize { pixels, scale } => {
                    let s = f64::from(scale.max(1.0));
                    view_points = [f64::from(pixels[0]) / s, f64::from(pixels[1]) / s];
                    renderer.resize(pixels, scale.max(1.0));
                    dirty = true;
                }
                WorldInput::Step(n) => {
                    requested_steps = requested_steps.saturating_add(n);
                }
                WorldInput::Pointer {
                    phase,
                    at,
                    timestamp_s,
                } => {
                    if timestamp_s.is_finite() && timestamp_s >= last_timestamp_s {
                        last_timestamp_s = timestamp_s;
                    }
                    let pointer = Pointer {
                        position: [(at[0] * 64.0).round() as i32, (at[1] * 64.0).round() as i32],
                        view_size: [
                            (view_points[0] * 64.0).round().max(1.0) as u32,
                            (view_points[1] * 64.0).round().max(1.0) as u32,
                        ],
                        view: 0,
                        phase,
                        ray: None,
                    };
                    let _ = sim.input(InputEvent {
                        at: sim.tick(),
                        player: Player(0),
                        kind: InputKind::Pointer(pointer),
                    });
                    dirty = true;
                }
                WorldInput::Action {
                    name,
                    down,
                    timestamp_s,
                } => {
                    if timestamp_s.is_finite() && timestamp_s >= last_timestamp_s {
                        last_timestamp_s = timestamp_s;
                    }
                    let kind = if down {
                        InputKind::Pressed(name)
                    } else {
                        InputKind::Released(name)
                    };
                    let _ = sim.input(InputEvent {
                        at: sim.tick(),
                        player: Player(0),
                        kind,
                    });
                    dirty = true;
                }
                WorldInput::Message(text) => {
                    queued_posts.fetch_sub(1, Ordering::AcqRel);
                    let _ = sim.input(InputEvent {
                        at: sim.tick(),
                        player: Player(0),
                        kind: InputKind::Message(Inbound {
                            topic: surface.command_topic().into(),
                            payload: data::encode(&text),
                        }),
                    });
                    dirty = true;
                }
            }
        }

        if !suspended && (visible || requested_steps > 0) {
            let steps = requested_steps.max(u64::from(dirty));
            if steps > 0 {
                sim.step(steps);
                if visible && renderer.render(&sim) {
                    frames_presented.fetch_add(1, Ordering::Relaxed);
                }
                publish_outputs(
                    &mut surface,
                    &sim,
                    view_points,
                    &mut last_anchors,
                    &slot,
                    &anchors_slot,
                    &haptics_queue,
                    &wake,
                );
            }
        }
    }
}
