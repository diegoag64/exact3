use super::*;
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
                encode(&mut frame, r, ATLAS_DIM, 0, &mut replay);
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
