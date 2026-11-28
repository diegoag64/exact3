use super::*;
#[path = "../tests/support/build.rs"]
mod build;
use build::Build;
use exact_gpu_device::{Capabilities, Recorder};

struct Delayed(Recorder, bool, usize);
impl Device for Delayed {
    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }
    fn generation(&self) -> u32 {
        self.0.generation()
    }
    fn poll(&mut self) -> Vec<Reply> {
        if self.1 {
            return vec![];
        }
        let replies = self.0.poll();
        self.2 += replies
            .iter()
            .filter(|r| matches!(r.body, ReplyBody::Refused(_)))
            .count();
        replies
    }
    fn submit(&mut self, id: SubmissionId, frame: &Frame) {
        self.0.submit(id, frame)
    }
}

#[test]
fn trim_finishes_when_pending_creation_is_refused() {
    let mut d = Delayed(Recorder::new(1, Capabilities::default()), true, 0);
    let mut p = Painter::new(ShaderKey([0; 32]), 16, SubmissionId(10));
    let mut draws = PaintList::default();
    draws.fill_rect(
        0.,
        0.,
        2.,
        2.,
        Color {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        },
    );
    let replay = |draws: &PaintList| Replay::new(Handle::new(1, 1), Handle::new(1, 1), 4, 4, draws);
    assert_eq!(p.step(&mut d, &mut replay(&draws)), Ok(Progress::Submitted));
    assert_eq!(p.trim_step(&mut d), Ok(Progress::Pending));
    d.1 = false;
    assert_eq!(p.trim_step(&mut d), Ok(Progress::Complete));
    assert_eq!(d.2, 1);
    assert!(d.0.frames().is_empty());
    assert_eq!(p.charged_bytes(), 0);
    assert_eq!(
        p.step(&mut d, &mut replay(&PaintList::default())),
        Ok(Progress::Complete)
    );
}

/// Counts colour lookups where they are made.
#[derive(Debug, Default)]
struct Counted(std::sync::atomic::AtomicU32, bool);
impl Shade for Counted {
    fn sample(&self, _: u32, _: u32) -> [f32; 4] {
        // The seed looks each colour up twice.
        let n = 1 + u32::from(self.1);
        self.0.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
        [0.5; 4]
    }
}

#[test]
fn seeded_extra_shading_is_outside_the_covered_pixel_law() {
    for n in [64u32, 512] {
        let start = std::time::Instant::now();
        let render = |twice| {
            let shade = std::sync::Arc::new(Counted(Default::default(), twice));
            let list = PaintList(vec![PainterCommand::Draw {
                path: std::sync::Arc::new(Path::rect(0., 0., n as f32, n as f32)),
                rule: FillRule::NonZero,
                ink: Ink::Shaded(shade.clone()),
                op: CompositeOp::SourceOver,
            }]);
            let mut replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), n, n, &list);
            let (mut instances, mut chunks) = (0, 0);
            while !replay.batches.is_empty() {
                let mut frame = Frame {
                    commands: vec![],
                    bytes: vec![],
                };
                let r = Resources {
                    base: 16,
                    generation: 1,
                };
                encode(&mut frame, r, ATLAS_DIM, 0, &mut replay, &mut 0);
                for cmd in frame.commands {
                    if let Command::Draw(_, span) = cmd {
                        instances += span.end - span.start;
                    }
                }
                chunks += 1;
            }
            let lookups = shade.0.load(std::sync::atomic::Ordering::Relaxed);
            (lookups, instances, chunks)
        };
        let within = |(lookups, instances, _)| lookups == n * n && instances == n * n;
        let reading = render(false);
        assert!(within(reading), "{reading:?}");
        eprintln!(
            "shaded n={n} lookups={} instances={} chunks={} wall={:?}",
            reading.0,
            reading.1,
            reading.2,
            start.elapsed()
        );
        assert!(
            !within(render(true)),
            "a second lookup a pixel missed the bound"
        );
    }
}

/// Pixels per pipeline, and instances, a replay's batches would draw.
fn coverage_by_pipeline(replay: &Replay, n: u32) -> (Vec<Vec<u8>>, usize) {
    let mut pixels = vec![vec![0u8; (n * n) as usize]; BLENDS.len()];
    let mut spans = 0;
    for b in &replay.batches {
        for s in b.spans.as_slice() {
            spans += 1;
            for x in s.x..s.end() {
                pixels[b.pipeline as usize][(s.y * n + x) as usize] += 1;
            }
        }
    }
    (pixels, spans)
}

#[test]
fn seeded_an_unbounded_operator_erases_the_extent_outside_the_shape_once() {
    for n in [64u32, 512] {
        let start = std::time::Instant::now();
        let (r, o) = (n as f32 * 0.3, n as f32 * 0.2);
        let circle = Path::round_rect(o, o, 2. * r, 2. * r, [r; 4]);
        let list = PaintList(vec![PainterCommand::Draw {
            path: std::sync::Arc::new(circle),
            rule: FillRule::NonZero,
            ink: Ink::Solid([0.; 4]),
            op: CompositeOp::SourceIn,
        }]);
        let replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), n, n, &list);
        let (pixels, spans) = coverage_by_pipeline(&replay, n);
        let (erase, shape) = (&pixels[1], &pixels[CompositeOp::SourceIn as usize]);
        // A transparent source still draws: the erase and the shape partition
        // the canvas, and the erase costs at most two spans a row.
        let partition = |erase: &[u8]| (0..erase.len()).all(|i| erase[i] + shape[i] == 1);
        assert!(partition(erase), "n={n}");
        let shape_spans = replay.batches.back().map_or(0, |b| b.spans.len());
        assert!(spans - shape_spans <= 2 * n as usize, "n={n}: {spans}");
        eprintln!(
            "unbounded n={n} erase spans={} shape spans={shape_spans} wall={:?}",
            spans - shape_spans,
            start.elapsed()
        );
        // The seed: an erase of the whole extent, the shape not subtracted.
        let seed = outside(&ClipStack::new(n, n).extent(), &SparseStripMask::default());
        let mut whole = vec![0u8; (n * n) as usize];
        for s in &seed.spans {
            (s.x..s.end()).for_each(|x| whole[(s.y * n + x) as usize] += 1);
        }
        assert!(!partition(&whole), "the seed erases the shape too");
    }
}

/// The normal distribution's cumulative function (the Handbook of
/// Mathematical Functions, formula 26.2.17, within 1e-7).
fn phi(x: f64) -> f64 {
    let t = 1. / (1. + 0.231_641_9 * x.abs());
    let poly = t
        * (0.319_381_530
            + t * (-0.356_563_782
                + t * (1.781_477_937 + t * (-1.821_255_978 + t * 1.330_274_429))));
    let upper = (-x * x / 2.).exp() / (2. * std::f64::consts::PI).sqrt() * poly;
    if x >= 0. { 1. - upper } else { upper }
}

#[test]
fn seeded_a_shadow_blur_follows_the_gaussian_edge() {
    let n = 64;
    // A half-plane edge at x = 32, its shape running past the canvas.
    let edge = Path::rect(32., -40., 72., 144.);
    let blur = |sigma| crate::blur::blur(&edge, FillRule::NonZero, sigma, n, n);
    let profile = |sigma: f32| {
        let m = blur(sigma);
        (24..40).map(move |x| (x, m.coverage(x, 32)))
    };
    let worst = |sigma: f32, against: f64| {
        profile(sigma)
            .map(|(x, c)| (f64::from(c) / 255. - phi((f64::from(x) + 0.5 - 32.) / against)).abs())
            .fold(0., f64::max)
    };
    // Below 2 the Gaussian itself, from 2 three boxes.
    for sigma in [0.75, 1.5, 2., 3.5] {
        assert!(worst(sigma, f64::from(sigma)) < 0.03, "sigma {sigma}");
        // The seed: twice the deviation misses the profile.
        assert!(
            worst(2. * sigma, f64::from(sigma)) > 0.05,
            "seed at sigma {sigma}"
        );
    }
    // Far from the edge the shadow is whole or absent.
    let m = blur(2.);
    assert_eq!((m.coverage(10, 32), m.coverage(54, 32)), (0, 255));
    // The shape continues past the canvas, so its edge there stays whole.
    assert_eq!((m.coverage(54, 0), m.coverage(63, 63)), (255, 255));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_shadow_blur_takes_six_steps_a_sample_of_the_shape_box_grown_by_its_reach() {
    for n in [64u32, 512] {
        let start = std::time::Instant::now();
        let (side, sigma) = (n as f32 / 4., n as f32 / 32.);
        let shape = Path::rect(side, side, side, side);
        let m = crate::blur::blur(&shape, FillRule::NonZero, sigma, n, n);
        let steps = m.stats.blur_samples;
        // d is under 1.88 sigma, so the reach 3 (d / 2 + 1) is under 3 sigma + 3;
        // the charge is that box too.
        let grown = f64::from(side) + 2. * (3. * f64::from(sigma) + 3.);
        let charged = blur_samples(&shape, sigma, n, n).unwrap();
        assert!(charged as f64 <= grown * grown, "n={n}: {charged}");
        let bound = |steps: u64| steps <= 6 * charged;
        assert!(bound(steps), "n={n}: {steps}");
        eprintln!(
            "blur n={n} charged={charged} steps={steps} wall={:?}",
            start.elapsed()
        );
        // The seed: one more box pass along every row, counted where the
        // filter runs.
        let side = (charged as f64).sqrt() as usize;
        let (mut v, mut line, mut extra) = (vec![0.; side * side], vec![], steps);
        for k in 0..side {
            crate::blur::box_pass(&mut v, &mut line, k * side, 1, side, (1, 1), &mut extra);
        }
        assert!(!bound(extra), "the seed at n={n}: {extra}");
    }
}

#[test]
fn a_blur_past_its_charge_is_refused_before_it_is_rasterised() {
    let shape = std::sync::Arc::new(Path::rect(2., 2., 4., 4.));
    for sigma in [5000., 1e30, f32::MAX, f32::INFINITY, f32::NAN] {
        let list = PaintList(vec![PainterCommand::Blurred {
            path: shape.clone(),
            rule: FillRule::NonZero,
            ink: Ink::Solid([0., 0., 0., 1.]),
            sigma,
        }]);
        let replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), 64, 64, &list);
        assert!(
            replay.refused.is_some() && replay.batches.is_empty(),
            "{sigma}"
        );
        let mut d = Recorder::new(1, Capabilities::default());
        let mut p = Painter::new(ShaderKey([0; 32]), 16, SubmissionId(10));
        let mut replay = replay;
        assert!(p.step(&mut d, &mut replay).is_err());
        assert!(d.frames().is_empty(), "nothing is submitted");
    }
    // A thousand blurs each within the cap exceed it together.
    let list = PaintList(
        (0..1000)
            .map(|_| PainterCommand::Blurred {
                path: shape.clone(),
                rule: FillRule::NonZero,
                ink: Ink::Solid([0., 0., 0., 1.]),
                sigma: 20.,
            })
            .collect(),
    );
    let replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), 64, 64, &list);
    assert!(replay.refused.is_some());
}

#[test]
fn an_unbounded_operator_under_a_fractional_clip_is_refused_at_the_painter() {
    let mut list = PaintList::default();
    list.clip(
        Path::rect(0.5, 0., 3., 4.),
        FillRule::NonZero,
        Transform::identity(),
    );
    list.0.push(PainterCommand::Draw {
        path: std::sync::Arc::new(Path::rect(0., 0., 4., 4.)),
        rule: FillRule::NonZero,
        ink: Ink::Solid([1.; 4]),
        op: CompositeOp::SourceIn,
    });
    let replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), 4, 4, &list);
    assert!(replay.refused.is_some());
    // An integer clip keeps nothing of the destination inside the shape.
    list.0[0] = PainterCommand::Clip {
        path: Path::rect(1., 0., 2., 4.),
        rule: FillRule::NonZero,
        transform: Transform::identity(),
    };
    let replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), 4, 4, &list);
    assert!(replay.refused.is_none());
}

#[test]
fn seeded_a_floored_draw_is_two_batches_of_the_shape_spans() {
    for n in [64u32, 512] {
        let path = std::sync::Arc::new(Path::round_rect(
            3.,
            2.,
            n as f32 * 0.7,
            n as f32 * 0.6,
            [9.; 4],
        ));
        let draw = |ink| {
            let list = PaintList(vec![PainterCommand::Draw {
                path: path.clone(),
                rule: FillRule::NonZero,
                ink,
                op: CompositeOp::SourceOver,
            }]);
            let replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), n, n, &list);
            let spans: Vec<usize> = replay.batches.iter().map(|b| b.spans.len()).collect();
            (
                spans,
                replay
                    .batches
                    .iter()
                    .map(|b| b.pipeline)
                    .collect::<Vec<_>>(),
            )
        };
        let (solid, _) = draw(Ink::Solid([0.1, 0.2, 0.3, 0.4]));
        let (floored, pipelines) = draw(Ink::Floored([20, 30, 40, 100]));
        // The law: twice the shape's spans, the diminish then the colour.
        let bound = |spans: &[usize]| spans.iter().sum::<usize>() <= 2 * solid[0];
        assert!(bound(&floored), "n={n}: {floored:?}");
        assert_eq!(
            pipelines,
            [crate::resources::DIMINISH, crate::resources::ADD_COLOUR]
        );
        eprintln!("floored n={n} spans={floored:?}");
        // The seed: a third pass over the shape exceeds the bound.
        assert!(!bound(&[floored[0], floored[1], solid[0]]));
    }
}
