#![cfg(target_os = "macos")]
#[path = "browser/compare.rs"]
mod compare;
#[allow(dead_code)]
#[path = "../../../gpu/painter/tests/support/device.rs"]
mod device;

use compare::Comparison;
use device::*;
use exact_canvas_painter::{CanvasError, Context};
use exact_gpu_device::*;
use exact_gpu_metal::MetalDevice;
use exact_gpu_painter::*;
use exact_gpu_wgpu::WgpuDevice;
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

/// Calibration seeds at the head of the gallery (`SEEDS` in `programs.mjs`).
const SEEDS: usize = 16;

#[derive(Deserialize)]
struct Capture {
    size: u32,
    version: String,
    rows: Vec<Case>,
}

#[derive(Deserialize)]
struct Coverage {
    lists: Vec<Vec<String>>,
    alpha: String,
}

#[derive(Deserialize)]
struct Shape {
    lists: Vec<Vec<String>>,
    alpha: String,
    fine: Option<Coverage>,
}

#[derive(Deserialize)]
struct Drawing {
    lists: Vec<Vec<String>>,
    shapes: Vec<Shape>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    lists: Vec<Vec<String>>,
    shapes: Vec<Shape>,
    seed: Option<Drawing>,
    pixels: String,
    edges: String,
}

fn unhex(s: &str) -> Vec<u8> {
    assert!(s.len().is_multiple_of(2));
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn capture(thin: bool) -> Capture {
    let mut command = Command::new("bun");
    command.arg(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/browser/capture.mjs"
    ));
    if thin {
        command.arg("--thin");
    }
    let result = command
        .output()
        .expect("install Bun to run the pinned browser");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).expect("browser capture record")
}

struct Session {
    metal: Recording<MetalDevice>,
    reference: WgpuDevice,
    painter: Painter,
    size: u32,
    next: u32,
    bytes_compared: usize,
    replay_time: Duration,
    max_time: Duration,
}

impl Session {
    fn new(size: u32) -> Self {
        Self {
            metal: Recording {
                device: native(),
                frames: vec![],
            },
            reference: oracle(),
            painter: Painter::new(shader().key, 100_000, SubmissionId(10_000)),
            size,
            next: 1,
            bytes_compared: 0,
            replay_time: Duration::ZERO,
            max_time: Duration::ZERO,
        }
    }

    /// Draw each callback's lists through one context onto one new canvas.
    fn draw(&mut self, name: &str, batches: &[Vec<String>]) -> Result<Vec<u8>, CanvasError> {
        let handle = self.next;
        self.next += 1;
        assert!(handle < 100_000, "canvas handles reach the painter's range");
        let mut context = Context::new([self.size; 2])?;
        let mut lists = vec![];
        let began = Instant::now();
        for batch in batches {
            let bytes: Vec<_> = batch.iter().map(|s| unhex(s)).collect();
            let slices: Vec<_> = bytes.iter().map(Vec::as_slice).collect();
            lists.push(context.translate(&slices)?);
        }
        let preparation = began.elapsed();
        run(
            &mut self.metal,
            SubmissionId(1),
            &canvas(handle, self.size, self.size),
        );
        let began = Instant::now();
        for list in &lists {
            let mut replay = Replay::new(
                Handle::new(handle, 1),
                Handle::new(handle, 1),
                self.size,
                self.size,
                list,
            );
            while self
                .painter
                .step(&mut self.metal, &mut replay)
                .expect("Metal painter submission")
                != Progress::Complete
            {
                assert!(
                    began.elapsed() < Duration::from_secs(30),
                    "{name}: Metal painter timed out"
                );
                std::thread::yield_now();
            }
        }
        let elapsed = preparation + began.elapsed();
        self.replay_time += elapsed;
        self.max_time = self.max_time.max(elapsed);
        let metal = run(&mut self.metal, SubmissionId(2), &read(handle));
        let mut reference = Vec::new();
        for (id, frame) in self.metal.frames.drain(..) {
            baseline(&frame).unwrap();
            reference = run(&mut self.reference, id, &frame);
        }
        assert_eq!(
            metal.len(),
            reference.len(),
            "{name}: executor readback size"
        );
        assert!(
            metal == reference,
            "{name}: executors differ at byte {:?}",
            metal.iter().zip(&reference).position(|(a, b)| a != b)
        );
        self.bytes_compared += metal.len();
        Ok(metal)
    }

    /// The final bitmap, then each draw's isolated opaque coverage; the first
    /// that differs is the verdict.
    fn judge(
        &mut self,
        name: &str,
        lists: &[Vec<String>],
        shapes: &[Shape],
        browser: &[u8],
        classes: &[u8],
    ) -> Result<Verdict, CanvasError> {
        let size = self.size as usize;
        let pixels = self.draw(name, lists)?;
        let mut verdict = (compare::compare(&pixels, browser, classes, size), None);
        let mut shapes_matched = true;
        let mut turn = 0;
        let mut judged =
            |verdict: &mut (Comparison, Option<String>), at: String, geometry: Comparison| {
                turn += 1;
                verdict.0.digest ^= geometry.digest.rotate_left(turn);
                if verdict.0.matched && !geometry.matched {
                    let digest = verdict.0.digest;
                    *verdict = (geometry, Some(at));
                    verdict.0.digest = digest;
                }
            };
        for (i, shape) in shapes.iter().enumerate() {
            let pixels = self.draw(name, &shape.lists)?;
            let geometry = compare::compare_alpha(&pixels, &unhex(&shape.alpha), size);
            judged(&mut verdict, format!("coverage {i}"), geometry);
            if let Some(fine) = &shape.fine {
                let pixels = self.draw(name, &fine.lists)?;
                let geometry = compare::compare_fine(&pixels, &unhex(&fine.alpha), size);
                shapes_matched &= geometry.matched;
                judged(&mut verdict, format!("shape {i}"), geometry);
            }
        }
        // Only the bitmap's edge pixels differ, by less than half a pixel's
        // coverage, and every shape matches the finer browser rendering: the
        // browser's own edges at this scale. A larger difference decides the
        // pixel rather than antialiasing it.
        let edges = verdict.1.is_none()
            && verdict.0.interior.max == 0
            && verdict.0.edge.max < 128
            && shapes_matched;
        Ok(Verdict {
            result: verdict.0,
            at: verdict.1,
            edges,
        })
    }
}

struct Verdict {
    result: Comparison,
    at: Option<String>,
    edges: bool,
}

fn row(v: &Verdict) -> String {
    let at = v.at.as_deref().unwrap_or("bitmap");
    let note = match () {
        _ if v.result.matched => "-",
        _ if v.result.one_step() => "one-step",
        _ if v.edges => "edges",
        _ => "-",
    };
    format!("{}\t{at}\t{note}", v.result)
}

fn evaluate(thin: bool) -> String {
    let Capture {
        size,
        version,
        rows,
    } = capture(thin);
    let mut session = Session::new(size);
    let mut ledger = format!(
        "# Chrome {version} · {size}x{size} · DPR 1 · premultiplied RGBA8\n\
         # case\tstatus\tinterior over/max\tedge over/max\tsigned area/allowance\tworst x,y/delta\tdigest\tjudged at\tnote\n"
    );
    let mut totals = [0; 3];
    let mut seeds = 0;
    let mut names = BTreeSet::new();
    let mut failures = vec![];
    for case in rows {
        assert!(
            names.insert(case.name.clone()),
            "duplicate case {}",
            case.name
        );
        let browser = unhex(&case.pixels);
        let classes = compare::classes(&unhex(&case.edges), size as usize);
        let verdict = match session.judge(&case.name, &case.lists, &case.shapes, &browser, &classes)
        {
            Ok(result) => {
                totals[usize::from(!result.result.matched)] += 1;
                if let Some(seed) = case.seed {
                    if !result.result.matched {
                        failures.push(format!("{} unseeded: {}", case.name, row(&result)));
                    }
                    assert_eq!(seed.shapes.len(), case.shapes.len(), "{}", case.name);
                    let bad = session
                        .judge(&case.name, &seed.lists, &seed.shapes, &browser, &classes)
                        .expect("seed must draw");
                    if bad.result.matched {
                        failures.push(format!("{}: seed missed: {}", case.name, row(&bad)));
                    }
                    eprintln!("seed {}: {}", case.name, row(&bad));
                    seeds += 1;
                }
                row(&result)
            }
            Err(CanvasError::Unsupported(call)) => {
                totals[2] += 1;
                format!("unsupported\t{call}")
            }
            Err(error) => panic!("{} failed to read its own recording: {error:?}", case.name),
        };
        ledger.push_str(&format!("{}\t{verdict}\n", case.name));
    }
    assert!(
        failures.is_empty(),
        "calibration failed:\n{}",
        failures.join("\n")
    );
    let [matched, differs, unsupported] = totals;
    eprintln!(
        "{matched} matched, {differs} differs, {unsupported} unsupported; {seeds} seeds; {} equal executor bytes",
        session.bytes_compared
    );
    eprintln!(
        "record translation + Metal replay time {:?}, max {:?}; peak painter GPU charge {} B",
        session.replay_time,
        session.max_time,
        session.painter.peak_charged_bytes()
    );
    assert!(
        matched + differs >= if thin { 1 } else { 250 },
        "too few accepted drawings"
    );
    assert_eq!(
        seeds,
        if thin { 1 } else { SEEDS },
        "seed did not run to the comparator"
    );
    ledger
}

#[test]
#[ignore = "requires pinned Chrome and Metal"]
fn seeded_browser_comparison() {
    let _ = evaluate(true);
}

#[test]
#[ignore = "requires pinned Chrome and Metal"]
fn browser_canvas_ledger() {
    let actual = evaluate(false);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/browser/ledger.tsv");
    if std::env::var_os("EXACT_PAINTER_LEDGER").as_deref() == Some("candidate".as_ref()) {
        let candidate = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/painter-ledger.tsv");
        std::fs::write(candidate, &actual).unwrap();
    }
    let expected = std::fs::read_to_string(path).expect("checked-in Canvas pixel ledger");
    if actual != expected {
        let (mut actual, mut expected) = (actual.lines(), expected.lines());
        loop {
            let (new, old) = (actual.next(), expected.next());
            if new != old {
                eprintln!("- {}\n+ {}", old.unwrap_or("<end>"), new.unwrap_or("<end>"));
            }
            if new.is_none() && old.is_none() {
                break;
            }
        }
        panic!("Canvas pixel ledger changed");
    }
}
