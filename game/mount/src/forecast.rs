//! A forecast sleeps to its estimated target. It has no source of shown times.
use super::*;
use exact_gpu_device::{Capabilities, Recorder};
use std::num::NonZeroU64;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// A portable clock for first readings, and a complete recording host for tests.
pub struct Forecast {
    elapsed: Box<dyn Fn() -> u64>,
    park: Box<dyn Fn(Option<Duration>)>,
    asking: bool,
    epoch: WallTime,
    interval: NonZeroU64,
    minimum: u64,
    pub last_picture: Option<Reading>,
    pub saved: Option<Vec<u8>>,
    pub aside: Option<Vec<u8>>,
    pub last_refusal: Option<Refusal>,
}
impl Forecast {
    pub fn new(period: NonZeroU64) -> Result<Self, Refusal> {
        let origin = Instant::now();
        let epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| d.as_nanos().try_into().ok())
            .ok_or_else(|| Refusal("supply a wall clock in epoch nanoseconds".into()))?;
        Ok(Self::with_clock(
            period,
            WallTime(epoch),
            move || origin.elapsed().as_nanos().try_into().unwrap_or(u64::MAX),
            |duration| match duration {
                Some(d) => thread::park_timeout(d),
                None => thread::park(),
            },
        ))
    }
    /// Use the supplied elapsed clock and interruptible park in the same time domain.
    pub fn with_clock(
        period: NonZeroU64,
        epoch: WallTime,
        elapsed: impl Fn() -> u64 + 'static,
        park: impl Fn(Option<Duration>) + 'static,
    ) -> Self {
        Self {
            epoch,
            elapsed: Box::new(elapsed),
            park: Box::new(park),
            asking: false,
            interval: period,
            minimum: 0,
            last_picture: None,
            saved: None,
            aside: None,
            last_refusal: None,
        }
    }
    pub fn target_kind(&self) -> TargetKind {
        TargetKind::Forecast
    }
    pub fn now(&self) -> HostTime {
        HostTime((self.elapsed)())
    }
    pub fn wall_time(&self) -> WallTime {
        WallTime(self.epoch.0.saturating_add(self.now().0))
    }
    pub fn cap(&mut self, hz: NonZeroU32) {
        self.minimum = 1_000_000_000u64.div_ceil(u64::from(hz.get()));
    }
}
impl FrameExecutor<Recorder> for Forecast {
    type Binding = ();
    fn wait(
        &mut self,
        wake: &NoticeWake,
        deadline: Option<u64>,
        bound_ns: u64,
    ) -> Result<Wait<()>, String> {
        let start = self.now().0;
        let period = self.interval.get().max(self.minimum);
        let update = self
            .asking
            .then(|| start.saturating_add(period.min(bound_ns)));
        let due = update.into_iter().chain(deadline).min();
        loop {
            if wake.interrupted() {
                return Ok(Wait::Wake);
            }
            let now = self.now().0;
            if deadline.is_some_and(|d| d <= now) {
                return Ok(Wait::Deadline);
            }
            if update.is_some_and(|d| d <= now) {
                return Ok(if period <= bound_ns {
                    Wait::Update {
                        target: update.unwrap(),
                        period,
                        kind: TargetKind::Forecast,
                        binding: (),
                    }
                } else {
                    Wait::Rest
                });
            }
            (self.park)(due.map(|d| Duration::from_nanos(d - now)));
        }
    }
    fn updates(&mut self, enabled: bool) -> Result<(), String> {
        self.asking = enabled;
        Ok(())
    }
    fn poll_by(&self, d: &Recorder) -> Option<u64> {
        d.has_replies().then_some(0)
    }
    fn expires(&self, _: &Recorder, _: SubmissionId, began: u64) -> u64 {
        began
    }
    fn register(&mut self, _: &mut Recorder, _: &[u8]) -> Result<(), String> {
        Err("supply a bundle-capable device for this world".into())
    }
    fn visible(&mut self, d: &mut Recorder, shown: bool) -> Result<(), String> {
        d.set_visible(shown);
        Ok(())
    }
    fn rate(&mut self, _: &mut Recorder, _: SurfaceId, hz: NonZeroU32) -> Result<(), String> {
        self.cap(hz);
        Ok(())
    }
    fn end_generation(&mut self, device: &mut Recorder) -> Vec<Reply> {
        device.poll()
    }
    fn close_retained_generation(&mut self) -> Vec<Reply> {
        Vec::new()
    }
    fn recover(&mut self, _: Option<Recorder>, generation: u32) -> Result<Recorder, String> {
        Ok(Recorder::new(generation, Capabilities(0)))
    }
}
impl FrameHost<Recorder> for Forecast {
    type Executor = Self;
    type Window = ();
    fn executor(&mut self) -> &mut Self {
        self
    }
    fn format(&self) -> Format {
        Format::Rgba8Unorm
    }
    fn monotonic(&self) -> HostTime {
        self.now()
    }
    fn wall(&self) -> WallTime {
        self.wall_time()
    }
    fn attach(&mut self, d: &mut Recorder, _: &(), _: [u32; 2]) -> Result<SurfaceId, Refusal> {
        d.attach(SurfaceId(1));
        Ok(SurfaceId(1))
    }
    fn resize(&mut self, _: &mut Recorder, _: [u32; 2]) -> Result<(), Refusal> {
        Ok(())
    }
    fn fits(&mut self, _: &mut Recorder, _: [u32; 2]) -> bool {
        true
    }
    fn detach(&mut self, _: &mut Recorder) -> Result<Closure, Refusal> {
        Ok(Closure::Released)
    }
    fn close_lost(&mut self, _: &mut Recorder) {}
    fn envelope(&mut self, b: &[u8], aside: Option<&Refusal>) -> Result<(), Refusal> {
        if let Some(why) = aside {
            self.aside = Some(b.to_vec());
            self.last_refusal = Some(why.clone());
        } else {
            self.saved = Some(b.to_vec());
        }
        Ok(())
    }
    fn output(&mut self, v: Output) {
        match v {
            Output::Reading(r @ Reading::Picture { .. }) => self.last_picture = Some(r),
            Output::Refused(r) => self.last_refusal = Some(r),
            _ => {}
        }
    }
}
