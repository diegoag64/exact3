//! The world's display on a GPU: a window, or an offscreen target.
use crate::world::{Display, Note, Shown, VIEW};
use crate::Seed;
use exact_gpu_device::{Command, Device, Frame, PresentTarget, ReplyBody, Size, SubmissionId};
use exact_gpu_wgpu::{Presented, WgpuDevice, WindowSurface};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

/// Native futures of wgpu are ready when made; this never waits.
fn ready<T>(future: impl std::future::Future<Output = T>) -> Result<T, String> {
    match std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => Ok(value),
        Poll::Pending => Err("a device request is pending; fix: run on a native backend".into()),
    }
}

/// What the main thread, which alone makes and drops a window's surfaces, and the
/// world's display hand each other: a surface made again (or why none could be),
/// and the surfaces the display is done with. The main thread holds it until the
/// world has ended, so whatever is left in it is dropped there.
pub struct Surfaces<S> {
    pub made: Option<Result<S, String>>,
    pub retired: Vec<S>,
}

pub type Shared<S> = Arc<Mutex<Surfaces<S>>>;

pub fn shared<S>() -> Shared<S> {
    let (made, retired) = (None, vec![]);
    Arc::new(Mutex::new(Surfaces { made, retired }))
}

pub(crate) fn lock<S>(shared: &Shared<S>) -> MutexGuard<'_, Surfaces<S>> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// How a window's display reaches the main thread: a note asks for a surface, or
/// tells it to drop those retired.
pub struct Renewal<S = WindowSurface> {
    pub ask: Box<dyn Fn(Note) + Send>,
    pub surfaces: Shared<S>,
    #[doc(hidden)]
    pub seed: Option<Seed>,
}

impl<S> Renewal<S> {
    /// Gives a surface back to the main thread, which drops it at once.
    fn retire(&self, surface: S) {
        lock(&self.surfaces).retired.push(surface);
        (self.ask)(Note::Retired);
    }
}

/// A device as a display drives it: this machine's GPU, or a check's double.
pub trait Screen: Device {
    type Surface: Send + 'static;
    /// The window's last present: the submission that made it, and what became of it.
    fn presented(&self) -> Option<(SubmissionId, Presented)>;
    /// Puts a surface made again in the lost one's place and gives back the one it
    /// replaces; a refusal gives back the one it was given.
    fn renew(
        &mut self,
        surface: Self::Surface,
    ) -> Result<Option<Self::Surface>, (String, Self::Surface)>;
    /// Takes the window's surface out, to be given back.
    fn take_window(&mut self) -> Option<Self::Surface>;
    /// Recovers a lost device: one a check lost, or (`physical`) one a driver lost.
    fn restore(&mut self, physical: bool) -> Result<(), String>;
    fn resize(&mut self, pixels: [u32; 2]) -> Result<(), String>;
    fn describe(&self) -> String;
}

const SURFACE: exact_gpu_device::SurfaceId = exact_gpu_device::SurfaceId(VIEW.0);

impl Screen for WgpuDevice {
    type Surface = WindowSurface;
    fn presented(&self) -> Option<(SubmissionId, Presented)> {
        self.window_presented(SURFACE)
    }
    fn renew(
        &mut self,
        surface: WindowSurface,
    ) -> Result<Option<WindowSurface>, (String, WindowSurface)> {
        WgpuDevice::renew(self, SURFACE, surface).map_err(|(e, surface)| (e, *surface))
    }
    fn take_window(&mut self) -> Option<WindowSurface> {
        WgpuDevice::take_window(self, SURFACE)
    }
    fn restore(&mut self, physical: bool) -> Result<(), String> {
        match !physical && self.recover().is_ok() {
            true => Ok(()),
            false => ready(self.recover_device())?,
        }
    }
    fn resize(&mut self, [width, height]: [u32; 2]) -> Result<(), String> {
        WgpuDevice::resize(self, SURFACE, Size { width, height })
    }
    fn describe(&self) -> String {
        let (name, backend) = (&self.adapter().name, self.adapter().backend);
        let format = self.window_format(SURFACE);
        let format = format.unwrap_or_else(|| "Rgba8Unorm (offscreen)".into());
        format!("adapter {name} ({backend:?}), surface {format}")
    }
}

/// A device and the surface view zero presents to. A window's present blocks for
/// a drawable while it is visible, which paces the world; an offscreen target is
/// paced by a timer. A lost device is recovered, and a failed recovery is tried
/// again at the next frame, three times. A lost window surface is asked of the
/// main thread, and no frame is presented until it arrives; one that cannot be
/// made stops the world with the reason.
///
/// The device is dropped on the world thread, which made it and alone may hold it,
/// after its window surface is given back: the main thread drops the surface,
/// as the platform requires of what it made from the window, and does so before
/// the window. The surface keeps what it needs of the device alive by reference.
pub struct Gpu<D: Screen = WgpuDevice> {
    device: D,
    submission: u64,
    /// The window's renewal, and whether a surface has been asked for.
    window: Option<(Renewal<D::Surface>, bool)>,
    /// The device is lost; it was lost as a driver loses it; recoveries failed.
    lost: (bool, bool, u32),
    #[doc(hidden)]
    pub seed: Option<Seed>,
}

impl Gpu {
    /// An offscreen target of `pixels`.
    pub fn offscreen([width, height]: [u32; 2]) -> Result<Gpu, String> {
        let mut device = ready(WgpuDevice::new(Default::default()))??;
        let target = exact_gpu_device::Handle::new(0, device.generation());
        device.attach(SURFACE, target, Size { width, height })?;
        Ok(Gpu::on(device, None))
    }

    /// A device for the window's surface, at `pixels`.
    pub fn for_window(
        surface: WindowSurface,
        [width, height]: [u32; 2],
    ) -> Result<Result<WgpuDevice, (String, WindowSurface)>, String> {
        let (size, wants) = (Size { width, height }, Default::default());
        let made = ready(WgpuDevice::for_window(surface, SURFACE, size, wants))?;
        Ok(made.map_err(|(e, surface)| (e, *surface)))
    }

    /// Loses the device as a driver would, so recovery makes a new one.
    #[doc(hidden)]
    pub fn lose_physically(&mut self) {
        self.device.simulate_loss();
        self.lost.1 = true;
    }
}

impl<D: Screen> Gpu<D> {
    fn on(device: D, window: Option<Renewal<D::Surface>>) -> Self {
        let window = window.map(|renewal| (renewal, false));
        let (submission, lost, seed) = (0, (false, false, 0), None);
        Gpu {
            device,
            submission,
            window,
            lost,
            seed,
        }
    }

    /// The window's display on the device `made` from its surface; a device that
    /// could not be made gives the surface back to the main thread.
    pub fn window(
        made: Result<D, (String, D::Surface)>,
        renewal: Renewal<D::Surface>,
    ) -> Result<Self, String> {
        match made {
            Ok(device) => Ok(Gpu::on(device, Some(renewal))),
            Err((error, surface)) => {
                if !(cfg!(debug_assertions) && renewal.seed == Some(Seed::ConstructionDrops)) {
                    renewal.retire(surface);
                }
                Err(error)
            }
        }
    }

    fn seeded(&self, seed: Seed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    pub fn device(&mut self) -> &mut D {
        &mut self.device
    }

    fn recover(&mut self) -> Result<Shown, String> {
        let gives_up = self.seeded(Seed::RecoveryGivesUp);
        let (_, physical, tries) = std::mem::replace(&mut self.lost, (true, false, 0));
        match self.device.restore(physical) {
            Ok(()) => self.lost = (false, false, 0),
            Err(e) if tries < 3 && !gives_up => {
                eprintln!("the device was not recovered ({e}); it is tried again");
                self.lost = (true, true, tries + 1);
                return Ok(Shown::Again);
            }
            Err(e) => {
                return Err(format!(
                    "the device was not recovered: {e}; fix: restart the game"
                ))
            }
        }
        Ok(Shown::Lost(self.device.generation()))
    }
}

impl<D: Screen> Display for Gpu<D> {
    /// Submits a frame and waits for its own replies: its commit, its pixels when
    /// `read`, and what its present became.
    fn show(&mut self, mut frame: Frame, read: bool) -> Result<Shown, String> {
        if self.lost.0 {
            return self.recover();
        }
        let presents = |c: &Command| matches!(c, Command::Present { .. });
        let last = frame.commands.iter().rposition(presents);
        let texture = match last.map(|at| &frame.commands[at]) {
            Some(Command::Present {
                target: PresentTarget::Surface { texture, .. },
            }) if read => Some(*texture),
            _ => None,
        };
        if let (Some(texture), Some(at)) = (texture, last) {
            let read = Command::ReadTexture { texture, into: 1 };
            frame.commands.insert(at, read);
        }
        self.submission += 1;
        let id = SubmissionId(self.submission);
        self.device.submit(id, &frame);
        let (reads, mut pixels, mut committed) = (texture.is_some(), None, false);
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !(committed && (pixels.is_some() || !reads)) {
            for reply in self.device.poll() {
                match reply.body {
                    ReplyBody::DeviceLost { .. } => return self.recover(),
                    _ if reply.submission != id => {}
                    ReplyBody::Committed => committed = true,
                    ReplyBody::Readback { bytes, .. } => pixels = Some(bytes),
                    ReplyBody::Refused(r) if r.reason.contains("device lost") => {
                        return self.recover()
                    }
                    ReplyBody::Refused(r) => {
                        let (at, why) = (r.command_index, r.reason);
                        return Err(format!("the device refuses command {at}: {why}"));
                    }
                    ReplyBody::Fault { reason, .. } => {
                        return Err(format!("the device faults: {reason}"))
                    }
                    _ => {}
                }
            }
            std::thread::yield_now();
        }
        if !(committed && (pixels.is_some() || !reads)) {
            return Err("the device did not answer in ten seconds; fix: recover the device".into());
        }
        // Only this submission's present says what became of it.
        let stale = self.seeded(Seed::StaleOutcome);
        let presented = self.device.presented().filter(|(at, _)| *at == id || stale);
        if pixels.is_some() && self.seeded(Seed::ReadbackDone) {
            return Ok(Shown::Done(pixels));
        }
        Ok(match (presented.map(|p| p.1), &mut self.window) {
            (Some(Presented::Lost), Some((renewal, asked))) => {
                if !std::mem::replace(asked, true) {
                    (renewal.ask)(Note::Renew);
                }
                Shown::Again
            }
            (Some(Presented::Again | Presented::Lost), _) => Shown::Again,
            _ => Shown::Done(pixels),
        })
    }

    /// Whether a frame may be presented: not while a surface asked for is being
    /// made. Takes the one the main thread made; refuses when it could make none.
    fn ready(&mut self) -> Result<bool, String> {
        let unasked = self.seeded(Seed::RenewsUnasked);
        let Some((renewal, asked)) = self.window.as_mut().filter(|w| w.1 && !unasked) else {
            return Ok(true);
        };
        let made = lock(&renewal.surfaces).made.take();
        let renewed = match made {
            None => return Ok(false),
            Some(Err(e)) => return Err(format!("the window's surface was not made again: {e}")),
            Some(Ok(surface)) => self.device.renew(surface),
        };
        *asked = false;
        match renewed {
            Ok(old) => old.into_iter().for_each(|old| renewal.retire(old)),
            Err((e, surface)) => {
                renewal.retire(surface);
                return Err(e);
            }
        }
        Ok(true)
    }

    fn resize(&mut self, pixels: [u32; 2]) -> Result<(), String> {
        self.device.resize(pixels)
    }

    fn paced(&self) -> bool {
        self.window.is_some()
    }

    fn describe(&self) -> String {
        self.device.describe()
    }
}

impl<D: Screen> Drop for Gpu<D> {
    /// Gives the window's surface back to the main thread, to be dropped there
    /// before the window.
    fn drop(&mut self) {
        if let (Some(surface), Some((renewal, _))) = (self.device.take_window(), &self.window) {
            renewal.retire(surface);
        }
    }
}
