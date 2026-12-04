//! `exact_game_mount::FrameHost<D>` implementation for Android standalone Vulkan
//! (LLP 1183.014 N4, N8, N9, N10; LLP 1183.026 A1, A2, A5).

use crate::save::{AtomicSaveWriter, SaveSeq};
use exact_game_host::{Format, HostTime, Refusal, WallTime};
use exact_game_mount::{Closure, FrameExecutor, FrameHost, Output};
use exact_gpu_device::{Device, SurfaceId};

/// Mandatory Android surface format (`LLP 1183.014` N9, `LLP 1187.001` B1).
pub const ANDROID_FORMAT: Format = Format::Rgba8Unorm;

/// Separate Android clock domains (`LLP 1183.014` N8, `LLP 1187.001` B4/B5):
/// - `monotonic_ns()` -> `CLOCK_MONOTONIC` (excludes deep sleep; matches `AChoreographer`/`AMotionEvent`)
/// - `wall_ns()` -> launch Unix epoch + `CLOCK_BOOTTIME` delta (includes deep sleep for absence)
pub trait AndroidClocks {
    fn monotonic_ns(&self) -> u64;
    fn wall_ns(&self) -> u64;
}

/// Pluggable Vulkan / test surface operations invoked strictly on the frame thread.
pub trait AndroidSurfaceOps<D: Device> {
    type Window: Send;
    fn attach(
        &mut self,
        d: &mut D,
        window: &Self::Window,
        pixels: [u32; 2],
    ) -> Result<SurfaceId, Refusal>;
    fn resize(&mut self, d: &mut D, pixels: [u32; 2]) -> Result<(), Refusal>;
    fn fits(&mut self, d: &mut D, pixels: [u32; 2]) -> bool;
    fn detach(&mut self, d: &mut D) -> Result<Closure, Refusal>;
    fn close_lost(&mut self, d: &mut D);
}

/// Tracks the main-thread `SurfaceHolder` lifecycle to prevent waiting on a
/// `WindowId` that was never handed to the frame thread (`surfaceDestroyed`
/// arriving between `surfaceCreated` and the first positive `surfaceChanged`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SurfaceStage<W> {
    Empty,
    CreatedAwaitingSize(W),
    HandedToFrameThread,
}

impl<W> SurfaceStage<W> {
    pub fn on_created(&mut self, window: W) {
        *self = Self::CreatedAwaitingSize(window);
    }

    /// Returns `Some(window)` on the first positive `(width, height)` size, transitioning to
    /// `HandedToFrameThread`.
    pub fn on_changed(&mut self, width_px: u32, height_px: u32) -> Option<W> {
        if width_px == 0 || height_px == 0 {
            return None;
        }
        match std::mem::replace(self, Self::HandedToFrameThread) {
            Self::CreatedAwaitingSize(w) => Some(w),
            other => {
                *self = other;
                None
            }
        }
    }

    /// Returns `true` iff the frame thread owns the window and `Handle::end_window`
    /// must be awaited; returns `false` when `surfaceDestroyed` arrived before the
    /// first `surfaceChanged` (releasing the staged window locally without waiting!).
    pub fn on_destroyed(&mut self) -> bool {
        match std::mem::replace(self, Self::Empty) {
            Self::HandedToFrameThread => true,
            Self::CreatedAwaitingSize(_) | Self::Empty => false,
        }
    }
}

/// Frame-thread host adapter bridging `exact-game-mount` to Android's Vulkan
/// surface, dual clock domains, and atomic monotonic save writer.
pub struct AndroidFrameHost<
    D: Device,
    E: FrameExecutor<D>,
    S: AndroidSurfaceOps<D>,
    C: AndroidClocks,
> {
    executor: E,
    surface: S,
    clocks: C,
    saves: AtomicSaveWriter,
    mount_id: u64,
    next_seq: u64,
    outputs: Vec<Output>,
    _device: std::marker::PhantomData<D>,
}

impl<D: Device, E: FrameExecutor<D>, S: AndroidSurfaceOps<D>, C: AndroidClocks>
    AndroidFrameHost<D, E, S, C>
{
    pub fn new(executor: E, surface: S, clocks: C, saves: AtomicSaveWriter, mount_id: u64) -> Self {
        let next_seq = saves.last_written().seq.saturating_add(1);
        Self {
            executor,
            surface,
            clocks,
            saves,
            mount_id,
            next_seq,
            outputs: Vec::new(),
            _device: std::marker::PhantomData,
        }
    }

    pub fn take_outputs(&mut self) -> Vec<Output> {
        std::mem::take(&mut self.outputs)
    }

    pub fn saves(&self) -> &AtomicSaveWriter {
        &self.saves
    }
}

impl<D: Device, E: FrameExecutor<D>, S: AndroidSurfaceOps<D>, C: AndroidClocks> FrameHost<D>
    for AndroidFrameHost<D, E, S, C>
{
    type Executor = E;
    type Window = S::Window;

    fn executor(&mut self) -> &mut Self::Executor {
        &mut self.executor
    }

    fn format(&self) -> Format {
        ANDROID_FORMAT
    }

    fn monotonic(&self) -> HostTime {
        HostTime(self.clocks.monotonic_ns())
    }

    fn wall(&self) -> WallTime {
        WallTime(self.clocks.wall_ns())
    }

    fn attach(
        &mut self,
        d: &mut D,
        window: &Self::Window,
        pixels: [u32; 2],
    ) -> Result<SurfaceId, Refusal> {
        self.surface.attach(d, window, pixels)
    }

    fn resize(&mut self, d: &mut D, pixels: [u32; 2]) -> Result<(), Refusal> {
        self.surface.resize(d, pixels)
    }

    fn fits(&mut self, d: &mut D, pixels: [u32; 2]) -> bool {
        self.surface.fits(d, pixels)
    }

    fn detach(&mut self, d: &mut D) -> Result<Closure, Refusal> {
        self.surface.detach(d)
    }

    fn close_lost(&mut self, device: &mut D) {
        self.surface.close_lost(device);
    }

    fn envelope(&mut self, bytes: &[u8], aside: Option<&Refusal>) -> Result<(), Refusal> {
        let seq = SaveSeq {
            mount_id: self.mount_id,
            seq: self.next_seq,
        };
        self.next_seq += 1;
        self.saves.write_envelope(seq, bytes, aside)
    }

    fn output(&mut self, value: Output) {
        self.outputs.push(value);
    }
}
