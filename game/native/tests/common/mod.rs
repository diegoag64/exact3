//! What the native host's checks share: the two games as the examples start them,
//! a display that only counts, and the example programs.
#![allow(dead_code)]

use exact_game_core::{Game, Identity, Player};
use exact_game_native::{shared, Bindings, Command, Display, Event, Gpu, Note, Options, Renderer};
use exact_game_native::{Renewal, Screen, Seed, Shared, Shown, Start, Time};
use exact_gpu_device::{Capabilities, Command as Do, Device, Frame, PresentTarget, Reply};
use exact_gpu_device::{ReplyBody, SubmissionId};
use exact_gpu_wgpu::Presented;
use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[allow(unused_imports)]
pub use exact_game_web_fixture::{Args as DriftArgs, Drift, Receipt};

pub fn drift_producers(renderer: &mut Renderer) {
    renderer.add(exact_game_drift::sprites());
    renderer.add(exact_game_drift::meshes());
}

/// The fixture as `--example drift` starts it, with these args.
pub fn drift(args: DriftArgs) -> Options<Drift> {
    drift_as::<Drift>(args)
}

/// The fixture's start and bindings for a game `G` that runs it.
pub fn drift_as<G: Game<Args = DriftArgs>>(args: DriftArgs) -> Options<G> {
    let mut bindings = Bindings::new();
    for (action, key) in [
        ("right", "ArrowRight"),
        ("right", "KeyD"),
        ("left", "ArrowLeft"),
        ("left", "KeyA"),
    ] {
        bindings.bind_action(Player(0), action, key).unwrap();
    }
    let start = Start::new(Identity::default(), args);
    let start = start
        .seed(exact_game_drift::SEED)
        .producers(drift_producers);
    Options {
        title: "Drift",
        start,
        bindings,
        size: [544.0, 544.0],
    }
}

pub fn lantern() -> Options<exact_game_lantern_field::LanternField> {
    lantern_with(false)
}

/// Lantern Field as its example starts it, paused or not.
pub fn lantern_with(paused: bool) -> Options<exact_game_lantern_field::LanternField> {
    let args = exact_game_lantern_field::Args {
        moths: 200,
        paused,
        ..Default::default()
    };
    let producers: fn(&mut Renderer) = |r| r.add(exact_game_lantern_field::sprites());
    let start = Start::new(Identity::default(), args);
    let start = start.seed(0x1a17_3f13).producers(producers);
    let bindings = exact_game_lantern_field::bindings();
    Options {
        title: "Lantern Field",
        start,
        bindings,
        size: [960.0, 640.0],
    }
}

pub fn held(ticks: u64) -> Command {
    Command {
        held: true,
        ticks,
        ..Command::default()
    }
}

/// The world hash the web check pins for the fixture after 60 held ticks.
pub fn web_pin() -> String {
    include_str!("../../../web/fixture/tests/pin.txt")
        .trim()
        .to_string()
}

/// Lantern Field's pinned 600-tick architecture digest.
pub const LANTERN_PIN: u64 = 5_056_160_403_103_995_519;

/// A simulated time, shared by a check's clock and its display.
pub type Now = Arc<Mutex<Duration>>;

/// A display that counts what it is asked to do and draws nothing. It refuses a
/// frame that presents a texture it was never told to make, and answers a present
/// as not shown while `missed` is above zero, counting it down.
#[derive(Clone, Default)]
pub struct Count {
    pub frames: Arc<AtomicU64>,
    pub presented: Arc<AtomicU64>,
    pub resized: Arc<Mutex<Vec<[u32; 2]>>>,
    pub made: Arc<Mutex<Vec<u32>>>,
    pub missed: Arc<AtomicU64>,
    /// The simulated time, at which each present is recorded.
    pub now: Option<Now>,
    pub at: Arc<Mutex<Vec<Duration>>>,
    /// The display's period: a present waits for the next, as a window's present
    /// waits for a drawable.
    pub vsync: Option<Duration>,
}

impl Display for Count {
    fn show(&mut self, frame: Frame, _: bool) -> Result<Shown, String> {
        let mut made = self.made.lock().unwrap();
        let mut presents = false;
        for command in &frame.commands {
            match command {
                Do::CreateTexture(handle, _) => made.push(handle.index),
                Do::Present {
                    target: PresentTarget::Surface { texture, .. },
                } => {
                    if !made.contains(&texture.index) {
                        return Err(format!(
                            "the frame presents texture {} that was never made",
                            texture.index
                        ));
                    }
                    presents = true;
                }
                _ => {}
            }
        }
        if !presents {
            return Ok(Shown::Done(None));
        }
        self.frames.fetch_add(1, Ordering::SeqCst);
        if let Some(now) = &self.now {
            let mut now = now.lock().unwrap();
            self.at.lock().unwrap().push(*now);
            if let Some(period) = self.vsync {
                let next = now.as_nanos() / period.as_nanos() + 1;
                *now = period * next as u32;
            }
        }
        let missed = self.missed.load(Ordering::SeqCst);
        if missed > 0 {
            self.missed.store(missed - 1, Ordering::SeqCst);
            return Ok(Shown::Again);
        }
        self.presented.fetch_add(1, Ordering::SeqCst);
        Ok(Shown::Done(None))
    }
    fn resize(&mut self, pixels: [u32; 2]) -> Result<(), String> {
        self.resized.lock().unwrap().push(pixels);
        Ok(())
    }
    fn paced(&self) -> bool {
        self.vsync.is_some()
    }
    fn describe(&self) -> String {
        "a count".into()
    }
}

impl Count {
    /// Frames submitted with a present, shown or not.
    pub fn frames(&self) -> u64 {
        self.frames.load(Ordering::SeqCst)
    }
    /// Frames that were shown.
    pub fn presented(&self) -> u64 {
        self.presented.load(Ordering::SeqCst)
    }
    /// The presents at simulated times in `from..to`.
    pub fn between(&self, from: Duration, to: Duration) -> usize {
        let at = self.at.lock().unwrap();
        at.iter().filter(|t| (from..to).contains(*t)).count()
    }
}

/// A simulated time that delivers each scheduled event at its time and ends with
/// a close at `end`. A wait that reaches the end closes; a wait with nothing due
/// moves the time on. It closes too after a hundred thousand waits, as a loop
/// that polls without end would never stop.
pub struct Simulated {
    pub now: Now,
    pub end: Duration,
    pub script: VecDeque<(Duration, Event)>,
    pub waits: u64,
}

impl Simulated {
    pub fn new(end: Duration, script: Vec<(Duration, Event)>) -> Self {
        let (now, waits) = (Now::default(), 0);
        let script = script.into();
        Simulated {
            now,
            end,
            script,
            waits,
        }
    }
}

impl Time for Simulated {
    fn now(&mut self) -> Duration {
        *self.now.lock().unwrap()
    }
    fn wait(
        &mut self,
        events: &Receiver<Event>,
        wait: Duration,
    ) -> Result<Event, RecvTimeoutError> {
        self.waits += 1;
        if self.waits > 100_000 {
            return Ok(Event::Close);
        }
        match events.try_recv() {
            Ok(event) => return Ok(event),
            Err(TryRecvError::Disconnected) => return Err(RecvTimeoutError::Disconnected),
            Err(TryRecvError::Empty) => {}
        }
        let mut now = self.now.lock().unwrap();
        let until = now.saturating_add(wait);
        if let Some((at, _)) = self
            .script
            .front()
            .filter(|(at, _)| *at <= until && *at < self.end)
        {
            *now = (*now).max(*at);
            return Ok(self.script.pop_front().unwrap().1);
        }
        if until >= self.end {
            return Ok(Event::Close);
        }
        *now = until;
        Err(RecvTimeoutError::Timeout)
    }
}

/// What a [`Panel`] was asked to do, and what it answers.
#[derive(Default)]
pub struct Board {
    /// What each present becomes, in turn; shown when none is queued.
    pub outcomes: VecDeque<Presented>,
    /// Submissions that presented; those shown; surfaces renewed.
    pub presents: u64,
    pub shown: u64,
    pub renewals: u64,
    /// The surface is lost and not yet renewed.
    pub lost: bool,
}

/// A device double that executes nothing. It answers each submission by its own
/// identity: committed, with four zero bytes where it reads a texture back, and
/// with its present's outcome the next one queued. A present to a lost surface
/// not yet renewed is a fault.
pub struct Panel<S> {
    pub board: Arc<Mutex<Board>>,
    pub surface: Option<S>,
    replies: Vec<Reply>,
    last: Option<(SubmissionId, Presented)>,
}

impl<S> Device for Panel<S> {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn generation(&self) -> u32 {
        1
    }
    fn submit(&mut self, id: SubmissionId, frame: &Frame) {
        let (mut board, reply) = (self.board.lock().unwrap(), |body| Reply {
            submission: id,
            generation: 1,
            body,
        });
        for command in &frame.commands {
            match command {
                Do::ReadTexture { .. } => {
                    let read: exact_gpu_device::ReadbackId = 1;
                    let (format, bytes) = (exact_gpu_device::Format::Rgba8Unorm, vec![0; 4]);
                    let body = ReplyBody::Readback {
                        id: read,
                        width: 1,
                        height: 1,
                        format,
                        bytes,
                    };
                    self.replies.push(reply(body));
                }
                Do::Present { .. } if board.lost => {
                    let reason = "a present to a surface being replaced".into();
                    self.replies.push(reply(ReplyBody::Fault {
                        command_index: None,
                        reason,
                    }));
                    return;
                }
                Do::Present { .. } => {
                    let outcome = board.outcomes.pop_front().unwrap_or(Presented::Shown);
                    board.presents += 1;
                    board.shown += u64::from(outcome == Presented::Shown);
                    board.lost = outcome == Presented::Lost;
                    self.last = Some((id, outcome));
                }
                _ => {}
            }
        }
        self.replies.push(reply(ReplyBody::Committed));
    }
    fn poll(&mut self) -> Vec<Reply> {
        std::mem::take(&mut self.replies)
    }
}

impl<S: Send + 'static> Screen for Panel<S> {
    type Surface = S;
    fn presented(&self) -> Option<(SubmissionId, Presented)> {
        self.last
    }
    fn renew(&mut self, surface: S) -> Result<Option<S>, (String, S)> {
        let mut board = self.board.lock().unwrap();
        (board.lost, board.renewals) = (false, board.renewals + 1);
        Ok(self.surface.replace(surface))
    }
    fn take_window(&mut self) -> Option<S> {
        self.surface.take()
    }
    fn restore(&mut self, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn resize(&mut self, _: [u32; 2]) -> Result<(), String> {
        Ok(())
    }
    fn describe(&self) -> String {
        "a panel".into()
    }
}

/// A window's display on a panel, the panel's board, its notes and its surfaces.
pub type Panelled<S> = (Gpu<Panel<S>>, Arc<Mutex<Board>>, Receiver<Note>, Shared<S>);

/// A window's display on a panel showing `surface`: the display, the panel's
/// board, the notes the display sends the main thread, and the surfaces they share.
pub fn panel<S: Send + 'static>(surface: S, seed: Option<Seed>) -> Panelled<S> {
    let (tell, notes) = mpsc::channel();
    let (surfaces, board) = (shared(), Arc::<Mutex<Board>>::default());
    let ask = Box::new(move |note| drop(tell.send(note)));
    let renewal = Renewal {
        ask,
        surfaces: surfaces.clone(),
        seed,
    };
    let (replies, last, surface) = (vec![], None, Some(surface));
    let device = Panel {
        board: board.clone(),
        surface,
        replies,
        last,
    };
    let mut gpu = Gpu::window(Ok(device), renewal).unwrap();
    gpu.seed = seed;
    (gpu, board, notes, surfaces)
}

/// An example program built beside this test.
pub fn example(name: &str) -> PathBuf {
    let deps = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let path = deps.parent().unwrap().join("examples").join(name);
    assert!(
        path.exists(),
        "{} is not built; fix: run `cargo test -p exact-game-native`, which builds the examples",
        path.display()
    );
    path
}

/// Runs an example and returns its standard output, refusing a failed run.
pub fn run_example(name: &str, args: &[&str]) -> String {
    let out = std::process::Command::new(example(name))
        .args(args)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{name} {args:?} failed: {stderr}");
    String::from_utf8(out.stdout).unwrap()
}

/// A scratch path no other call in this process is given: tests run in parallel.
pub fn scratch(name: &str) -> PathBuf {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let call = CALLS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("exact-game-native-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{call}-{name}"))
}

/// A GPU device made by `make`, or `None` when this machine has no adapter, in
/// which case the test says it is not run. Only the absence of an adapter skips:
/// any other failure to make the device fails the test.
pub fn gpu_or_skip(
    test: &str,
    make: impl FnOnce() -> Result<exact_game_native::Gpu, String>,
) -> Option<exact_game_native::Gpu> {
    let Some(adapter) = gpu_adapter() else {
        eprintln!("NOT RUN: {test}: this machine has no adapter");
        return None;
    };
    match make() {
        Ok(gpu) => {
            eprintln!("ADAPTER: {}", gpu.describe());
            Some(gpu)
        }
        Err(error) => panic!("{test}: the adapter {adapter} is here, but no device: {error}"),
    }
}

/// The name of this machine's GPU adapter; `None` only where it has none.
pub fn gpu_adapter() -> Option<String> {
    let future = std::pin::pin!(exact_gpu_wgpu::find_adapter());
    let ready = future.poll(&mut std::task::Context::from_waker(std::task::Waker::noop()));
    let std::task::Poll::Ready(adapter) = ready else {
        panic!("an adapter request is pending; fix: run on a native backend")
    };
    adapter.map(|a| a.name)
}

/// Whether this machine has a GPU adapter; a test without one says it is not run.
pub fn adapter(test: &str) -> bool {
    gpu_or_skip(test, || exact_game_native::Gpu::offscreen([4, 4])).is_some()
}

/// The first drift body's position on x.
pub fn first_x<G: Game>(host: &exact_game_native::Host<G>) -> f32 {
    let world = host.sim().world();
    let first = world
        .query::<&exact_game_drift::Body>()
        .iter()
        .next()
        .map(|(_, b)| b.position.x);
    first.unwrap()
}

/// Reads back a PNG written as stored blocks: its RGBA rows, top first.
pub fn unpng(bytes: &[u8]) -> ([u32; 2], Vec<u8>) {
    let (mut at, mut size, mut z) = (8, [0, 0], vec![]);
    while at < bytes.len() {
        let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let (kind, data) = (&bytes[at + 4..at + 8], &bytes[at + 8..at + 8 + len]);
        match kind {
            b"IHDR" => {
                size = [
                    u32::from_be_bytes(data[..4].try_into().unwrap()),
                    u32::from_be_bytes(data[4..8].try_into().unwrap()),
                ]
            }
            b"IDAT" => z.extend_from_slice(data),
            _ => {}
        }
        at += 12 + len;
    }
    let (mut raw, mut i) = (vec![], 2);
    loop {
        let last = z[i] & 1;
        let len = u16::from_le_bytes([z[i + 1], z[i + 2]]) as usize;
        raw.extend_from_slice(&z[i + 5..i + 5 + len]);
        i += 5 + len;
        if last == 1 {
            break;
        }
    }
    let row = size[0] as usize * 4;
    let rows = raw.chunks(row + 1).flat_map(|r| {
        assert_eq!(r[0], 0, "a row filtered other than by none");
        r[1..].to_vec()
    });
    (size, rows.collect())
}

/// Each tint's pixels in the report, painted in the order drawn: a record covers
/// a pixel at its depth or behind, and only an opaque one writes its depth. A
/// pixel is in a rectangle when its centre is. Also each tint's perimeter.
pub fn areas(
    report: &exact_game_render_core::LookReport,
) -> std::collections::BTreeMap<[u8; 4], (u64, f32)> {
    let [width, height] = report.pixels;
    let (mut painted, mut out) = (
        vec![(None, 0f32); (width * height) as usize],
        std::collections::BTreeMap::new(),
    );
    let span = |from: f32, to: f32, limit: u32| {
        let at = |v: f32| ((v - 0.5).ceil().max(0.) as u32).min(limit);
        at(from)..at(to)
    };
    for s in &report.seen {
        let ([left, top, right, bottom], tint, depth) =
            (s.placed.rect, s.placed.tint, s.placed.depth);
        out.entry(tint).or_insert((0, 0.)).1 += 2. * ((right - left).abs() + (bottom - top).abs());
        for y in span(top, bottom, height) {
            for x in span(left, right, width) {
                let pixel = &mut painted[(y * width + x) as usize];
                if depth >= pixel.1 {
                    *pixel = (Some(tint), [pixel.1, depth][usize::from(tint[3] == 255)]);
                }
            }
        }
    }
    for tint in painted.into_iter().filter_map(|p| p.0) {
        out.get_mut(&tint).expect("a painted tint").0 += 1;
    }
    out
}
