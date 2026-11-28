//! Hostile record lists and images, generated with extreme and inconsistent
//! parameters and drawn end to end (translation, rasterisation, every
//! sample a draw takes, submission) under a counting allocator: no panic,
//! each refusal named and leaving the context as it was, and the bytes held
//! at once under a stated bound.
use exact_canvas::list::{Op, Writer, text_operands};
use exact_canvas_painter::{CanvasError, Context, IMAGE_BYTES, Image};
use exact_gpu_device::*;
use exact_gpu_painter::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

/// Bytes live on this thread while counting, and their peak.
struct Counting;
thread_local! {
    static COUNT: Cell<(bool, i64, i64)> = const { Cell::new((false, 0, 0)) };
}
fn note(bytes: i64) {
    let _ = COUNT.try_with(|c| {
        let (on, live, peak) = c.get();
        if on {
            c.set((on, live + bytes, peak.max(live + bytes)));
        }
    });
}
// SAFETY: every call is forwarded to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size() as i64);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note(-(layout.size() as i64));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        note(size as i64 - layout.size() as i64);
        unsafe { System.realloc(ptr, layout, size) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The peak of bytes allocated and still held while `f` runs.
fn peak<T>(f: impl FnOnce() -> T) -> (T, u64) {
    COUNT.with(|c| c.set((true, 0, 0)));
    let out = f();
    let (_, _, peak) = COUNT.with(|c| c.replace((false, 0, 0)));
    (out, peak.max(0) as u64)
}

/// A device that accepts and completes each frame at once, keeping
/// nothing: the painter's bytes are what is counted.
#[derive(Default)]
struct Completing(Vec<Reply>);
impl Device for Completing {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn generation(&self) -> u32 {
        1
    }
    fn submit(&mut self, submission: SubmissionId, _: &Frame) {
        let reply = |body| Reply {
            submission,
            generation: 1,
            body,
        };
        self.0.push(reply(ReplyBody::Committed));
        self.0.push(reply(ReplyBody::Readback {
            id: submission.0,
            width: 1,
            height: 1,
            format: Format::R8Unorm,
            bytes: vec![0],
        }));
    }
    fn poll(&mut self) -> Vec<Reply> {
        std::mem::take(&mut self.0)
    }
}

const SIZE: u32 = 64;
/// Bytes one hostile callback may hold at once: the blur scratch cap and
/// the list's points, with room for the context's own maps.
const PEAK_BYTES: u64 = 48 << 20;

/// Translate, rasterise, sample and submit one callback, its frames dropped.
fn draw(cx: &mut Context, list: &[u8]) -> Result<usize, String> {
    let list = cx.translate(&[list]).map_err(|e| e.to_string())?;
    let mut device = Completing::default();
    // The adapter accepts every operator, so the painter has the module
    // that reads the destination.
    let mut painter =
        Painter::new(ShaderKey([0; 32]), 16, SubmissionId(10)).with_destination(ShaderKey([1; 32]));
    let mut replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), SIZE, SIZE, &list);
    let mut steps = 0;
    // The adapter accepted the callback: the painter must draw it.
    while painter
        .step(&mut device, &mut replay)
        .unwrap_or_else(|e| panic!("an accepted list the painter refused: {e}"))
        != Progress::Complete
    {
        steps += 1;
        assert!(steps < 10_000, "a replay that never completes");
    }
    Ok(steps)
}

fn image(width: u32, height: u32, fill: [u8; 4]) -> Image {
    Image {
        width,
        height,
        pixels: vec![fill; (width * height) as usize],
    }
}

/// Values at and past binary32's limits, and ordinary ones.
const EXTREME: [f64; 22] = [
    0., -0., 1., -1., 0.5, 2.5, 7., 31., 12., 40., 1e-30, 1e7, -1e7, 1e30, -1e30, 3.4e38, -3.4e38,
    1e300, 65536., 4096., 3., 20.,
];

struct Random(u32);
impl Random {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 9) as usize % n
    }
    fn value(&mut self) -> f64 {
        EXTREME[self.next(EXTREME.len())]
    }
}

/// One generated callback: shadows, images, patterns, pixels and paths with
/// extreme operands, ids reused and used before they are defined.
fn hostile(r: &mut Random) -> Vec<u8> {
    let mut w = Writer::new();
    let source = |r: &mut Random, id: f64| {
        let mut operands = vec![id];
        text_operands(["a", "b", "late", "missing"][r.next(4)], &mut operands);
        operands
    };
    for _ in 0..5 {
        let v: Vec<f64> = (0..9).map(|_| r.value()).collect();
        // Mostly the ids the setup defined; sometimes one that is not.
        let id = [0., 1., 2., 3., 0., 1., 0., 1., 7.][r.next(9)];
        match r.next(14) {
            0 => w.op(Op::ShadowColor, &[0., 0., 0., 1.]),
            1 => w.op(Op::ShadowBlur, &[v[0].abs()]),
            2 => w.op(Op::ShadowOffset, &v[..2]),
            3 => w.op(Op::FillRect, &v[..4]),
            4 => {
                let fresh = [1., 20., 21.][r.next(3)];
                w.op(Op::Image, &source(r, fresh))
            }
            5 => w.op(Op::DrawImage, &[[id].as_slice(), &v[1..9]].concat()),
            6 => w.op(Op::Pattern, &[[12., 10.][r.next(2)], id, r.next(5) as f64]),
            7 => w.op(
                Op::PatternTransform,
                &[[10. + id % 2.].as_slice(), &v[..6]].concat(),
            ),
            8 => w.op(Op::FillPattern, &[10. + id % 2.]),
            9 => {
                let (pw, ph) = (r.next(3) as f64, r.next(3) as f64);
                let mut put = vec![v[0], v[1], pw, ph];
                put.extend((0..(pw * ph) as usize).map(|i| (i as f64 * 0x0102_0380 as f64) % 4e9));
                w.op(Op::PutImageData, &put)
            }
            10 => w.op(Op::Composite, &[r.next(26) as f64]),
            11 => w.op(Op::SetTransform, &v[..6]),
            12 => {
                w.op(Op::BeginPath, &[]);
                w.op(Op::MoveTo, &v[..2]);
                w.op(Op::LineTo, &v[2..4]);
                w.op(Op::LineTo, &v[4..6]);
                w.op(Op::ClosePath, &[]);
                w.op(Op::Fill, &[0.]);
            }
            _ => w.op(Op::ImageSmoothing, &[r.next(2) as f64, r.next(3) as f64]),
        }
    }
    w.finish()
}

/// Callbacks that read what a context keeps, each on its own so one refusal
/// hides nothing: the state's paint, matrix, alpha, operator and shadow,
/// each pattern and each image.
fn probes() -> Vec<Vec<u8>> {
    let one = |records: &[(Op, &[f64])]| {
        let mut w = Writer::new();
        for (op, operands) in records {
            w.op(*op, operands);
        }
        w.finish()
    };
    let mut out = vec![one(&[(Op::FillRect, &[1., 1., 5., 5.])])];
    for id in 0..4 {
        let (id, pattern) = (f64::from(id), f64::from(id) + 10.);
        out.push(one(&[
            (Op::FillPattern, &[pattern]),
            (Op::FillRect, &[1., 1., 5., 5.]),
        ]));
        out.push(one(&[(
            Op::DrawImage,
            &[id, 0., 0., 1., 1., 2., 2., 9., 9.],
        )]));
    }
    out
}

#[test]
fn hostile_lists_are_drawn_or_refused_by_name_within_their_bounds() {
    let (mut drawn, mut refused, mut worst) = (0, 0, 0);
    let mut random = Random(0x5eed);
    for case in 0..400 {
        // Two contexts given the same accepted callbacks: a refusal must
        // leave the first as the second is.
        let mut contexts = [0, 1].map(|_| {
            let mut cx = Context::new([SIZE; 2]).unwrap();
            cx.add_image("a", image(3, 2, [10, 20, 30, 255])).unwrap();
            cx.add_image("b", image(1, 1, [0, 0, 0, 128])).unwrap();
            let mut w = Writer::new();
            for (id, name) in ["a", "b", "late", "missing"].into_iter().enumerate() {
                let mut operands = vec![id as f64];
                text_operands(name, &mut operands);
                w.op(Op::Image, &operands);
            }
            w.op(Op::Pattern, &[10., 0., 0.]);
            w.op(Op::Pattern, &[11., 1., 2.]);
            cx.translate(&[&w.finish()]).expect("the setup callback");
            cx
        });
        for _ in 0..3 {
            let list = hostile(&mut random);
            let (result, bytes) = peak(|| draw(&mut contexts[0], &list));
            worst = worst.max(bytes);
            assert!(bytes <= PEAK_BYTES, "case {case}: {bytes} B");
            match result {
                Ok(_) => {
                    drawn += 1;
                    draw(&mut contexts[1], &list).expect("the same callback is accepted again");
                }
                Err(reason) => {
                    if std::env::var_os("HOSTILE_REASONS").is_some() {
                        eprintln!("{reason}");
                    }
                    refused += 1;
                    assert!(!reason.is_empty());
                }
            }
            if case % 2 == 0 {
                // An image supplied after the list named it.
                for cx in &mut contexts {
                    let _ = cx.add_image("late", image(2, 2, [200, 0, 0, 255]));
                }
            }
        }
        let probe = probes();
        let lists = contexts.map(|mut cx| {
            probe
                .iter()
                .map(|p| format!("{:?}", cx.translate(&[p])))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            lists[0], lists[1],
            "case {case}: a refusal changed the context"
        );
        if case == 0 {
            // The seed: one accepted callback more on the first context
            // (pattern 10 moved) is seen by the probe.
            let moved = {
                let mut w = Writer::new();
                w.op(Op::PatternTransform, &[10., 3., 0., 0., 3., 0., 0.]);
                w.finish()
            };
            let mut seeded = [0, 1].map(|_| {
                let mut cx = Context::new([SIZE; 2]).unwrap();
                cx.add_image("a", image(3, 2, [10, 20, 30, 255])).unwrap();
                let mut w = Writer::new();
                let mut operands = vec![0.];
                text_operands("a", &mut operands);
                w.op(Op::Image, &operands);
                w.op(Op::Pattern, &[10., 0., 0.]);
                cx.translate(&[&w.finish()]).unwrap();
                cx
            });
            seeded[0].translate(&[&moved]).unwrap();
            let [a, b] = seeded.map(|mut cx| {
                probe
                    .iter()
                    .map(|p| format!("{:?}", cx.translate(&[p])))
                    .collect::<Vec<_>>()
            });
            assert_ne!(a, b, "the probe misses a changed pattern");
        }
    }
    eprintln!("hostile: {drawn} drawn, {refused} refused, peak {worst} B");
    // The generator feeds the check only if the product draws what it makes.
    assert!(
        drawn >= 400 && refused >= 200,
        "{drawn} drawn, {refused} refused"
    );
}

#[test]
fn hostile_images_are_refused_by_name_and_charged_while_held() {
    let mut cx = Context::new([SIZE; 2]).unwrap();
    for bad in [
        Image {
            width: 2,
            height: 2,
            pixels: vec![[0; 4]],
        },
        Image {
            width: u32::MAX,
            height: u32::MAX,
            pixels: vec![],
        },
        image(0, 5, [0; 4]),
    ] {
        assert!(matches!(
            cx.add_image("x", bad),
            Err(CanvasError::Malformed(_))
        ));
    }
    // Thousands of images: accepted until their bytes reach the cap.
    let tile = 64 * 64 * 4;
    let (mut accepted, mut refusal) = (0u64, None);
    for i in 0..5000 {
        match cx.add_image(&format!("tile{i}"), image(64, 64, [1, 2, 3, 255])) {
            Ok(()) => accepted += 1,
            Err(e) => {
                refusal = Some(e);
                break;
            }
        }
    }
    assert_eq!(accepted, IMAGE_BYTES / tile);
    assert_eq!(
        refusal,
        Some(CanvasError::Over("decoded image bytes", IMAGE_BYTES))
    );
    // A source is supplied once; the second supply is refused.
    assert!(cx.add_image("tile0", image(1, 1, [0; 4])).is_err());
    // An enormous pattern: the image at the cap, repeated across the canvas
    // under an extreme matrix, every covered pixel sampled once.
    let mut big = Context::new([SIZE; 2]).unwrap();
    big.add_image("big", image(4096, 4096, [0, 0, 90, 255]))
        .unwrap();
    let mut w = Writer::new();
    let mut operands = vec![1.];
    text_operands("big", &mut operands);
    w.op(Op::Image, &operands);
    w.op(Op::Pattern, &[2., 1., 0.]);
    w.op(
        Op::PatternTransform,
        &[2., 1e30, 0., 0., 1e-30, 3.4e38, -3.4e38],
    );
    w.op(Op::FillPattern, &[2.]);
    w.op(Op::FillRect, &[0., 0., 64., 64.]);
    let list = w.finish();
    let (result, bytes) = peak(|| draw(&mut big, &list));
    eprintln!("enormous pattern: {result:?}, peak {bytes} B");
    assert!(bytes <= PEAK_BYTES);
}
