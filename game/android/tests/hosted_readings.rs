//! What a reading of the Android host keeps (LLP 1183.014 N14): a ring of each
//! frame's cost, bounded and written once a frame whatever its history, and
//! a heap the host does not grow across warm frames, counted by this binary's
//! allocator, which charges each allocation to the host or to the world that
//! made it. Each `seeded_` test is a failure the check refuses.
#![cfg(target_os = "linux")]

mod hosted;

use exact_game_android::{Readings, VulkanSurface};
use exact_game_host::{
    Event, Failed, Format, Frame, FrameAnswer, FrameClock, HostTime, Input, Level, RecordAnswer,
    Refusal, RegisterBundle, Reply, ViewFacts, WallTime, World,
};
use exact_game_hosted::DeviceEvent;
use exact_game_mount::{Closure, FrameHost, Output};
use exact_gpu_device::SurfaceId;
use exact_gpu_vulkan::PacedVulkanDevice;
use hosted::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicI64, Ordering};

/// Who an allocation is charged to: nobody (another thread, or this one
/// outside a measurement), the host, or the world.
const NOBODY: u8 = 0;
const HOST: u8 = 1;
const WORLD: u8 = 2;

thread_local! {
    static CHARGE: Cell<u8> = const { Cell::new(NOBODY) };
}

/// Live bytes by charge.
static LIVE: [AtomicI64; 3] = [AtomicI64::new(0), AtomicI64::new(0), AtomicI64::new(0)];

/// Each allocation carries its charge in the byte before it, in a prefix
/// of at least 16 bytes and its alignment.
struct Charging;

fn prefix(layout: Layout) -> usize {
    layout.align().max(16)
}

fn padded(layout: Layout) -> Layout {
    Layout::from_size_align(layout.size() + prefix(layout), layout.align()).unwrap()
}

unsafe impl GlobalAlloc for Charging {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let base = unsafe { System.alloc(padded(layout)) };
        if base.is_null() {
            return base;
        }
        let charge = CHARGE.with(Cell::get);
        LIVE[charge as usize].fetch_add(layout.size() as i64, Ordering::Relaxed);
        unsafe {
            let at = base.add(prefix(layout));
            at.sub(1).write(charge);
            at
        }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        unsafe {
            let charge = at.sub(1).read();
            LIVE[charge as usize].fetch_sub(layout.size() as i64, Ordering::Relaxed);
            System.dealloc(at.sub(prefix(layout)), padded(layout))
        }
    }
}

#[global_allocator]
static ALLOCATOR: Charging = Charging;

/// Runs `f` with this thread's allocations charged to `charge`.
fn charged<T>(charge: u8, f: impl FnOnce() -> T) -> T {
    let before = CHARGE.with(|c| c.replace(charge));
    let value = f();
    CHARGE.with(|c| c.set(before));
    value
}

/// The game's world, whose every call is charged to the world.
struct Charged(Box<dyn World<DeviceEvent>>);

impl World<DeviceEvent> for Charged {
    fn shaders(&mut self, f: Format, g: u32, r: &mut RegisterBundle<'_>) -> Result<(), Refusal> {
        charged(WORLD, || self.0.shaders(f, g, r))
    }
    fn view(&mut self, facts: ViewFacts) -> Result<[u32; 2], Refusal> {
        charged(WORLD, || self.0.view(facts))
    }
    fn admit(&mut self, input: Input<'_, DeviceEvent>) -> Result<(), Refusal> {
        charged(WORLD, || self.0.admit(input))
    }
    fn frame(&mut self, c: FrameClock, out: &mut Frame) -> Result<FrameAnswer, Failed> {
        charged(WORLD, || self.0.frame(c, out))
    }
    fn record(&mut self, out: &mut String) -> Result<RecordAnswer, Refusal> {
        charged(WORLD, || self.0.record(out))
    }
    fn state(&mut self, event: Event, at: WallTime) -> Result<(), Refusal> {
        charged(WORLD, || self.0.state(event, at))
    }
    fn pressure(&mut self, memory: Level, thermal: Level) {
        charged(WORLD, || self.0.pressure(memory, thermal))
    }
    fn replies(&mut self, replies: &[Reply]) {
        charged(WORLD, || self.0.replies(replies))
    }
    fn save(&mut self, at: WallTime) -> Result<Vec<u8>, Refusal> {
        charged(WORLD, || self.0.save(at))
    }
}

fn charge_the_world(world: Box<dyn World<DeviceEvent>>) -> Box<dyn World<DeviceEvent>> {
    Box::new(Charged(world))
}

/// The ring's capacity in every run here.
const KEPT: usize = 8;

/// What a seeded frame host retains of each output the mount gives it.
#[derive(Clone, Copy, Debug)]
enum Keeps {
    Nothing,
    /// Every output, as one with no bound would.
    Everything,
    /// Sixteen bytes an output, never freed.
    Sixteen,
}

/// A frame host that retains what `Keeps` says of each output; every other
/// call is the host's.
struct Keeping<H>(H, Keeps, Vec<String>);

impl<H: FrameHost<PacedVulkanDevice>> FrameHost<PacedVulkanDevice> for Keeping<H> {
    type Executor = H::Executor;
    type Window = H::Window;
    fn executor(&mut self) -> &mut Self::Executor {
        self.0.executor()
    }
    fn format(&self) -> Format {
        self.0.format()
    }
    fn monotonic(&self) -> HostTime {
        self.0.monotonic()
    }
    fn wall(&self) -> WallTime {
        self.0.wall()
    }
    fn attach(
        &mut self,
        d: &mut PacedVulkanDevice,
        w: &Self::Window,
        pixels: [u32; 2],
    ) -> Result<SurfaceId, Refusal> {
        self.0.attach(d, w, pixels)
    }
    fn resize(&mut self, d: &mut PacedVulkanDevice, pixels: [u32; 2]) -> Result<(), Refusal> {
        self.0.resize(d, pixels)
    }
    fn fits(&mut self, d: &mut PacedVulkanDevice, pixels: [u32; 2]) -> bool {
        self.0.fits(d, pixels)
    }
    fn detach(&mut self, d: &mut PacedVulkanDevice) -> Result<Closure, Refusal> {
        self.0.detach(d)
    }
    fn close_lost(&mut self, d: &mut PacedVulkanDevice) {
        self.0.close_lost(d)
    }
    fn envelope(&mut self, bytes: &[u8], aside: Option<&Refusal>) -> Result<(), Refusal> {
        self.0.envelope(bytes, aside)
    }
    fn output(&mut self, value: Output) {
        match self.1 {
            Keeps::Nothing => {}
            Keeps::Everything => self.2.push(format!("{value:?}")),
            Keeps::Sixteen => {
                Box::leak(Box::new([0u8; 16]));
            }
        }
        self.0.output(value)
    }
}

/// Runs Drift until `frames` frames are read into `readings`, then gives the
/// bytes the host holds after each of the last `warm` frames. `keeps` seeds a
/// frame host that retains its outputs.
fn run_drift(
    readings_capacity: usize,
    frames: u64,
    warm: u64,
    keeps: Keeps,
) -> Option<(Readings, Vec<(u64, i64)>)> {
    let game = drift();
    let (executor, device) = vulkan_or_skip("drift readings")?;
    let bundle = bundle(&game);
    let (dir, saves) = saves(&format!("readings-{readings_capacity}-{frames}-{keeps:?}"));
    let host = host(executor, VulkanSurface::default(), saves, 1);
    let options = Options {
        read: false,
        capacity: readings_capacity,
        observe: false,
        inner: Some(charge_the_world),
        ..Options::default()
    };
    let keeping = Keeping(host, keeps, vec![]);
    let run = open(&game, &bundle, keeping, device, options).unwrap();
    Some(warm_frames(run, frames, warm, dir))
}

fn warm_frames<H: FrameHost<PacedVulkanDevice, Window = exact_game_android::Lease<()>>>(
    mut run: Run<H>,
    frames: u64,
    warm: u64,
    dir: std::path::PathBuf,
) -> (Readings, Vec<(u64, i64)>) {
    let mut live = Vec::with_capacity(warm as usize);
    charged(HOST, || {
        for frame in 1..=frames {
            run.until(10_000, |run| run.readings.counts().0 >= frame)
                .unwrap();
            // A sample counts only when every frame's present has been
            // answered: nothing is in flight in the executor.
            let tally = &run.tally;
            let settled = tally.answered() == tally.frames.load(Ordering::SeqCst);
            if frame > frames - warm && settled {
                live.push((frame, LIVE[HOST as usize].load(Ordering::Relaxed)));
            }
        }
    });
    let readings = run.readings.clone();
    drop(run);
    let _ = std::fs::remove_dir_all(dir);
    (readings, live)
}

/// The ring's law at each size: one slot written per frame read (counted in
/// a development build), at most its capacity kept, the rest counted as
/// overwritten, and the kept ones the last frames, in order.
fn check_ring(capacity: usize) -> Option<Result<(), String>> {
    for frames in [16, 128] {
        let (readings, _) = run_drift(capacity, frames, 1, Keeps::Nothing)?;
        let (read, overwritten) = readings.counts();
        let kept = readings.kept();
        println!(
            "{frames} frames: {read} read, {} kept, {overwritten} overwritten",
            kept.len()
        );
        #[cfg(debug_assertions)]
        if readings.writes() != read {
            return Some(Err(format!(
                "{} slots written for {read} frames",
                readings.writes()
            )));
        }
        if kept.len() > KEPT || kept.len() as u64 + overwritten != read {
            return Some(Err(format!(
                "{} readings kept of {read} at {frames} frames",
                kept.len()
            )));
        }
        let in_order = kept
            .windows(2)
            .all(|pair| pair[1].index == pair[0].index + 1);
        if !in_order || kept.last().map(|r| r.index + 1) != Some(read) {
            return Some(Err(
                "the kept readings are not the last frames in order".into()
            ));
        }
    }
    Some(Ok(()))
}

#[test]
fn the_ring_writes_one_slot_a_frame_and_keeps_its_capacity_at_sixteen_and_128_frames() {
    let _one = one_at_a_time();
    if let Some(result) = check_ring(KEPT) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_ring_that_keeps_the_whole_history_is_refused() {
    let _one = one_at_a_time();
    if let Some(result) = check_ring(1_024) {
        assert!(result.unwrap_err().contains("readings kept"));
    }
}

/// The bytes the host holds in the second 32 of 64 warm frames of Drift,
/// after 128 to warm, are no more than in the first 32: it retains nothing
/// across them. Each half's figure is the least after any of its frames with
/// nothing in flight in the executor, which leaves out what the host holds
/// for a while and frees, and keeps what it never frees: a host that retains
/// 16 bytes a frame ends the second half hundreds of bytes higher.
fn check_warm_frames(keeps: Keeps) -> Option<Result<(), String>> {
    let (_, live) = run_drift(KEPT, 192, 64, keeps)?;
    let half = |second: bool| -> Vec<i64> {
        let in_half = |frame: u64| (frame > 160) == second;
        live.iter()
            .filter(|(f, _)| in_half(*f))
            .map(|&(_, b)| b)
            .collect()
    };
    let (first, second) = (half(false), half(true));
    if first.len() < 4 || second.len() < 4 {
        return Some(Err(format!(
            "too few frames with nothing in flight: {} and {}",
            first.len(),
            second.len()
        )));
    }
    let (first, last) = (*first.iter().min().unwrap(), *second.iter().min().unwrap());
    println!("host bytes over 64 warm frames: first half {first}, second half {last}");
    Some(if last <= first {
        Ok(())
    } else {
        Err(format!(
            "the host's heap grew by {} bytes over 64 warm frames",
            last - first
        ))
    })
}

#[test]
fn warm_frames_add_nothing_of_the_hosts_to_the_heap() {
    let _one = one_at_a_time();
    if let Some(result) = check_warm_frames(Keeps::Nothing) {
        result.unwrap();
    }
}

#[test]
fn seeded_a_frame_host_that_keeps_every_output_grows_the_heap() {
    let _one = one_at_a_time();
    if let Some(result) = check_warm_frames(Keeps::Everything) {
        assert!(result.unwrap_err().contains("heap grew"));
    }
}

#[test]
fn seeded_a_frame_host_that_leaks_sixteen_bytes_an_output_grows_the_heap() {
    let _one = one_at_a_time();
    if let Some(result) = check_warm_frames(Keeps::Sixteen) {
        let why = result.unwrap_err();
        println!("refused: {why}");
        assert!(why.contains("heap grew"));
    }
}
