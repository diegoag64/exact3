#![cfg(all(target_os = "macos", debug_assertions))]
//! The painter's charge against what the Metal device holds for it, by the
//! device's own accounting (each resource's `allocatedSize` and the device's
//! `currentAllocatedSize`), at rest and at its peak, for an empty canvas, the
//! gallery, a canvas that makes every pipeline, 64 MiB of images and the
//! hostile lists. Run with `--test-threads=1 --nocapture`: the device total
//! is the process's.
#[allow(dead_code, unused_imports)]
#[path = "../../../gpu/painter/tests/support/device.rs"]
mod device;
#[path = "../../tests/support/generated.rs"]
mod generated;
#[path = "../../../gpu/painter/tests/support/scenes.rs"]
mod scenes;
use device::*;
use exact_canvas::list::{Op, Writer, text_operands};
use exact_canvas_painter::{Context, IMAGE_BYTES};
use exact_gpu_device::*;
use exact_gpu_metal::{MetalDevice, MetalMemory};
use exact_gpu_painter::*;

const MIB: u64 = 1 << 20;
/// Rows of the overflow case's stripes: 5 MiB of coverage at 2,048 a row.
const OVERFLOW_ROWS: u32 = 2560;

/// What the painter's own allocations hold on the device: its textures and
/// buffers, the upload chunks its frames hold or leave idle, what awaits
/// retirement, and what the device holds that no resource names
/// (pipelines and driver objects).
#[derive(Clone, Copy, Debug, Default)]
struct Held {
    charged: u64,
    textures: u64,
    buffers: u64,
    belt: u64,
    in_flight: u64,
    retired: u64,
    unnamed: i64,
}
impl Held {
    fn total(self) -> i64 {
        (self.textures + self.buffers + self.belt + self.in_flight + self.retired) as i64
            + self.unnamed
    }
}
fn held(base: MetalMemory, now: MetalMemory, charged: u64) -> Held {
    let named = |m: MetalMemory| {
        (m.textures + m.buffers + m.belt_idle + m.in_flight + m.retired + m.snapshots + m.zeros)
            as i64
    };
    Held {
        charged,
        textures: now.textures - base.textures,
        buffers: now.buffers - base.buffers,
        belt: now.belt_idle - base.belt_idle,
        in_flight: now.in_flight,
        retired: now.retired,
        unnamed: (now.device as i64 - base.device as i64) - (named(now) - named(base)),
    }
}

struct Case {
    rest: Held,
    peak: Held,
    trimmed: Held,
    /// What registering the two libraries added to the device's total.
    libraries: i64,
    submissions: u32,
    /// Each sample after a step whose device bytes, with the libraries,
    /// exceed that sample's own charge.
    over: Vec<String>,
    samples: u32,
    /// Coverage bytes the painter's frames wrote into its atlas.
    coverage: u64,
}

/// The coverage bytes a frame writes: the painter writes only its atlas.
fn coverage(f: &Frame) -> u64 {
    f.commands
        .iter()
        .map(|c| match c {
            Command::WriteTexture(_, r, ..) => u64::from(r.width) * u64::from(r.height),
            _ => 0,
        })
        .sum()
}

/// Counts what the painter's frames write into its atlas.
struct Counted<'a> {
    d: &'a mut MetalDevice,
    coverage: u64,
}
impl Device for Counted<'_> {
    fn compiles_source(&self) -> bool {
        self.d.compiles_source()
    }
    fn generation(&self) -> u32 {
        self.d.generation()
    }
    fn capabilities(&self) -> Capabilities {
        self.d.capabilities()
    }
    fn submit(&mut self, id: SubmissionId, f: &Frame) {
        self.coverage += coverage(f);
        self.d.submit(id, f)
    }
    fn poll(&mut self) -> Vec<Reply> {
        self.d.poll()
    }
}

/// Poll until Metal's total stops moving: it releases freed storage a little
/// after the executor drops the last reference.
fn settled(d: &mut MetalDevice) -> MetalMemory {
    let (mut last, mut same) = (d.memory(), 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    while same < 3 && std::time::Instant::now() < deadline {
        let _ = d.poll();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let now = d.memory();
        same = if now == last { same + 1 } else { 0 };
        last = now;
    }
    last
}

/// Replay `lists` in order on a fresh device and a `w` by `h` canvas,
/// reading after every step, then once at rest and once after a trim.
fn measure(w: u32, h: u32, lists: &[PaintList]) -> Case {
    let mut d = MetalDevice::new(Capabilities::default()).unwrap();
    let bare = d.memory().device;
    d.register_shaders(vec![shader().clone(), destination_shader().clone()])
        .unwrap();
    let libraries = d.memory().device as i64 - bare as i64;
    run(&mut d, SubmissionId(1), &canvas(1, w, h));
    let base = settled(&mut d);
    let mut painter = Painter::new(shader().key, 100, SubmissionId(100))
        .with_destination(destination_shader().key);
    let (mut peak, mut submissions, mut over, mut samples) = (Held::default(), 0, vec![], 0);
    let mut coverage = 0;
    for list in lists {
        let mut replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), w, h, list);
        loop {
            let mut counted = Counted {
                d: &mut d,
                coverage: 0,
            };
            let progress = painter.step(&mut counted, &mut replay).unwrap();
            coverage += counted.coverage;
            let now = held(base, d.memory(), painter.charged_bytes());
            samples += 1;
            if now.total() + libraries > now.charged as i64 {
                over.push(format!(
                    "sample {samples}: device {} with libraries {libraries} over its charge {}",
                    now.total(),
                    now.charged
                ));
            }
            if now.total() > peak.total() {
                peak = now;
            }
            match progress {
                Progress::Complete => break,
                Progress::Submitted => submissions += 1,
                Progress::Pending => std::thread::yield_now(),
            }
        }
    }
    let rest = held(base, settled(&mut d), painter.charged_bytes());
    painter.trim(&mut d).unwrap();
    let trimmed = held(base, settled(&mut d), painter.charged_bytes());
    Case {
        rest,
        peak,
        trimmed,
        libraries,
        submissions,
        over,
        samples,
        coverage,
    }
}

fn fill(op: CompositeOp, x: f32) -> PainterCommand {
    PainterCommand::Fill {
        path: Path::rect(x, 4., 7.25, 20.5),
        rule: FillRule::NonZero,
        transform: Transform::identity(),
        color: Color {
            r: 40,
            g: 90,
            b: 200,
            a: 200,
        },
        alpha: 1.,
        op,
    }
}

/// Every fixed-function operator, a floored draw, every operator that reads
/// the destination, and the four unbounded operators under a fractional clip.
fn every_pipeline() -> PaintList {
    use CompositeOp::*;
    let ops = [
        SourceOver,
        DestinationOut,
        Copy,
        SourceAtop,
        DestinationOver,
        Lighter,
        Xor,
        Screen,
        SourceIn,
        SourceOut,
        DestinationIn,
        DestinationAtop,
        Multiply,
        Overlay,
        Darken,
        Lighten,
        ColorDodge,
        ColorBurn,
        HardLight,
        SoftLight,
        Difference,
        Exclusion,
        Hue,
        Saturation,
        Color,
        Luminosity,
    ];
    let mut list = PaintList(
        ops.iter()
            .enumerate()
            .map(|(i, op)| fill(*op, (i % 8) as f32 * 7.5))
            .collect(),
    );
    list.0.push(PainterCommand::Draw {
        path: std::sync::Arc::new(Path::rect(8., 8., 20., 20.)),
        rule: FillRule::NonZero,
        ink: Ink::Floored([20, 30, 40, 100]),
        op: SourceOver,
    });
    list.save();
    list.clip(
        Path::rect(2.5, 2.5, 50.25, 50.25),
        FillRule::NonZero,
        Transform::identity(),
    );
    for op in [SourceIn, SourceOut, DestinationIn, DestinationAtop] {
        list.0.push(fill(op, 10.));
    }
    list.restore();
    list
}

/// A 4,096-pixel square image, 64 MiB decoded, drawn over a 256-pixel canvas.
fn images() -> PaintList {
    let mut cx = Context::new([256; 2]).unwrap();
    cx.add_image("big", generated::image(4096, 4096, [0, 0, 90, 255]))
        .unwrap();
    let mut w = Writer::new();
    let mut operands = vec![1.];
    text_operands("big", &mut operands);
    w.op(Op::Image, &operands);
    w.op(
        Op::DrawImage,
        &[1., 0., 0., 4096., 4096., 0., 0., 256., 256.],
    );
    cx.translate(&[&w.finish()]).unwrap()
}

/// The generated hostile callbacks a context accepts, as the adapter's
/// hostile check draws them.
fn hostile() -> Vec<PaintList> {
    let mut cx = generated::setup(64);
    let mut random = generated::Random(0x5eed);
    (0..600)
        .filter_map(|_| cx.translate(&[&generated::hostile(&mut random)]).ok())
        .collect()
}

/// Half-pixel stripes across a 2,048 by 2,560 canvas: a fractional byte a
/// pixel, 5 MiB of coverage, more than the 4 MiB atlas holds, so the replay
/// takes several submissions through each half of it.
/// the atlas, so the replay takes several submissions.
fn stripes() -> PaintList {
    stripes_deep(1024)
}
fn stripes_deep(rows: u32) -> PaintList {
    let mut path = Path::new();
    for y in 0..rows {
        let top = y as f32 + 0.25;
        path.move_to(0., top)
            .line_to(2048., top)
            .line_to(2048., top + 0.5)
            .line_to(0., top + 0.5)
            .close();
    }
    let mut list = PaintList::default();
    list.0.push(PainterCommand::Fill {
        path,
        rule: FillRule::NonZero,
        transform: Transform::identity(),
        color: Color {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        },
        alpha: 1.,
        op: CompositeOp::SourceOver,
    });
    list
}

fn row(name: &str, case: &Case) {
    let p = |h: Held| {
        format!(
            "charged {} device {} (textures {} buffers {} belt {} in flight {} retired {} unnamed {})",
            h.charged,
            h.total(),
            h.textures,
            h.buffers,
            h.belt,
            h.in_flight,
            h.retired,
            h.unnamed
        )
    };
    eprintln!(
        "memory {name}: submissions {}, coverage {} B; samples {}, {} over their charge; libraries {}\n  rest: {}\n  peak: {}\n  trimmed: {}",
        case.submissions,
        case.coverage,
        case.samples,
        case.over.len(),
        case.libraries,
        p(case.rest),
        p(case.peak),
        p(case.trimmed)
    );
}

/// Withholds the device's completions while `hold` is set, without polling
/// it, so the executor reclaims nothing those submissions hold.
struct Withheld<D> {
    inner: D,
    hold: bool,
}
impl<D: Device> Device for Withheld<D> {
    fn compiles_source(&self) -> bool {
        self.inner.compiles_source()
    }
    fn generation(&self) -> u32 {
        self.inner.generation()
    }
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }
    fn submit(&mut self, id: SubmissionId, f: &Frame) {
        self.inner.submit(id, f)
    }
    fn poll(&mut self) -> Vec<Reply> {
        if self.hold { vec![] } else { self.inner.poll() }
    }
}

/// What the process's Metal device holds, by its own accounting: the
/// reference executor's wgpu allocates on the same device.
fn process_device() -> i64 {
    use objc2_metal::MTLDevice;
    objc2_metal::MTLCreateSystemDefaultDevice()
        .unwrap()
        .currentAllocatedSize() as i64
}

/// The painter's device bytes, beyond two settled canvases, at the step
/// that finds both of its submissions (one a canvas) still in flight, with
/// the charge read at that step: `(device, charge, submissions)`.
fn two_in_flight<D: Device>(d: D, settle: impl Fn(&mut Withheld<D>)) -> (i64, u64, u32) {
    let mut d = Withheld {
        inner: d,
        hold: false,
    };
    run(&mut d, SubmissionId(1), &canvas(1, 2048, 1024));
    run(&mut d, SubmissionId(2), &canvas(2, 2048, 1024));
    settle(&mut d);
    let base = process_device();
    let mut painter = Painter::new(shader().key, 100, SubmissionId(100))
        .with_destination(destination_shader().key);
    // The painter's resources are made, and their creation completes, first.
    let first = PaintList(vec![fill(CompositeOp::SourceOver, 0.)]);
    let mut warm = Replay::new(Handle::new(1, 1), Handle::new(1, 1), 2048, 1024, &first);
    while painter.step(&mut d, &mut warm).unwrap() != Progress::Complete {
        std::thread::yield_now();
    }
    let list = stripes();
    let mut replays =
        [1, 2].map(|i| Replay::new(Handle::new(i, 1), Handle::new(i, 1), 2048, 1024, &list));
    d.hold = true;
    let mut submissions = 0;
    let held = 'held: loop {
        for replay in &mut replays {
            match painter.step(&mut d, replay).unwrap() {
                Progress::Submitted => submissions += 1,
                Progress::Pending => {
                    break 'held (process_device() - base, painter.charged_bytes());
                }
                Progress::Complete => panic!("a list completed with its completions held"),
            }
        }
    };
    d.hold = false;
    for replay in &mut replays {
        while painter.step(&mut d, replay).unwrap() != Progress::Complete {
            std::thread::yield_now();
        }
    }
    painter.trim(&mut d).unwrap();
    (held.0, held.1, submissions)
}

/// Two submissions held in flight (two canvases, completions withheld and
/// the executor not polled), on Metal and on the reference, each read from
/// the device: within the charge read at that step.
#[test]
fn two_submissions_in_flight_stay_within_the_charge() {
    // What the reference holds depends on when wgpu reclaims a completed
    // submission's staging (a later submit can), so it is read three times.
    let mut readings = vec![(
        "metal",
        two_in_flight(native(), |d| {
            settled(&mut d.inner);
        }),
    )];
    for _ in 0..3 {
        let reading = two_in_flight(oracle(), |d| {
            for _ in 0..50 {
                let _ = d.inner.poll();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        });
        readings.push(("reference", reading));
    }
    let mut failures = vec![];
    for (name, (device, charge, submissions)) in &readings {
        eprintln!(
            "two in flight, {name}: {submissions} submissions held, device {device}, charge {charge}"
        );
        assert_eq!(*submissions, 2, "{name}");
        if *device > *charge as i64 {
            failures.push(format!("{name}: device {device} over charge {charge}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    // The seed: the former charge, two staging chunks of 1 MiB, is under the
    // most the reference held with two submissions in flight.
    let (most, charge, _) = readings[1..].iter().map(|r| r.1).max().unwrap();
    let former = charge - 2 * (SUBMISSION_STAGING_BYTES - MIB);
    assert!(most > former as i64, "{readings:?}");
}

#[test]
fn the_painters_charge_against_the_device() {
    let hostile = hostile();
    assert!(
        hostile.len() >= 150,
        "{} hostile lists accepted",
        hostile.len()
    );
    let gallery: Vec<_> = scenes::scenes().into_iter().map(|(_, l)| l).collect();
    // Metal makes allocations of its own on the process's first work (704
    // KiB on an M5 Pro, held after every resource is released, not made
    // again): the first gallery is read and reported, and not judged.
    row("first gallery in the process", &measure(64, 64, &gallery));
    let cases = [
        ("empty canvas", measure(64, 64, &[PaintList::default()])),
        ("gallery", measure(64, 64, &gallery)),
        ("every pipeline", measure(64, 64, &[every_pipeline()])),
        ("64 MiB of images", measure(256, 256, &[images()])),
        ("hostile lists", measure(64, 64, &hostile)),
        (
            "atlas overflow",
            measure(2048, OVERFLOW_ROWS, &[stripes_deep(OVERFLOW_ROWS)]),
        ),
    ];
    for (name, case) in &cases {
        row(name, case);
    }
    eprintln!("decoded images are charged to the adapter's {IMAGE_BYTES} B, on the CPU");
    let failures: Vec<_> = cases
        .iter()
        .flat_map(|(name, case)| law(name, case, 0))
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
    // The seed: the charge that counted staging only while a submission held
    // it, 6 MiB at rest, is under what the device holds at rest.
    let gallery = &cases[1].1;
    let former = gallery.rest.charged - 6 * MIB;
    assert!(!law("gallery", gallery, former).is_empty());
    // The overflow case writes all its coverage, more than the atlas holds,
    // each submission at most the 1 MiB its staging holds.
    let overflow = &cases[5].1;
    let atlas = 2048 * 2048;
    assert_eq!(overflow.coverage, 2048 * u64::from(OVERFLOW_ROWS));
    assert!(overflow.coverage > atlas, "{}", overflow.coverage);
    let fewest = overflow.coverage.div_ceil(MIB) as u32;
    assert!(
        (fewest..=fewest + 2).contains(&overflow.submissions),
        "{} submissions for {} coverage bytes",
        overflow.submissions,
        overflow.coverage
    );
}

/// The device bytes a painter causes, its libraries with them, are within
/// the charge read at the same sample, after every step and at rest; after a
/// trim it is charged nothing and the device keeps only the belt's idle
/// upload chunks, at most the two its frames held. `under` lowers every
/// charge by that many bytes: the seed.
fn law(name: &str, case: &Case, under: u64) -> Vec<String> {
    let mut failures = vec![];
    let mut check = |ok: bool, what: String| {
        if !ok {
            failures.push(format!("{name}: {what}"));
        }
    };
    let (rest, peak, trimmed) = (case.rest, case.peak, case.trimmed);
    let within = |h: Held| h.total() + case.libraries <= h.charged as i64 - under as i64;
    check(
        under != 0 || case.over.is_empty(),
        format!("{:?}", case.over),
    );
    check(
        within(rest),
        format!("rest device {} over charge {}", rest.total(), rest.charged),
    );
    check(
        within(peak),
        format!(
            "peak device {} over its charge {}",
            peak.total(),
            peak.charged
        ),
    );
    check(
        peak.charged <= PAINTER_MEMORY_CAP_BYTES,
        format!("peak charge {}", peak.charged),
    );
    check(
        trimmed.charged == 0 && trimmed.total() == trimmed.belt as i64 && trimmed.belt <= 2 * MIB,
        format!("after trim {trimmed:?}"),
    );
    failures
}
