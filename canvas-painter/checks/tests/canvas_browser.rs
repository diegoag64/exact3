#![cfg(target_os = "macos")]
#[path = "browser/compare.rs"]
mod compare;
#[path = "browser/defects.rs"]
mod defects;
#[allow(dead_code)]
#[path = "../../../gpu/painter/tests/support/device.rs"]
mod device;

use compare::Comparison;
use defects::Defect;
use device::*;
use exact_canvas_painter::{CanvasError, Context, Image};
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

/// A shadowed draw alone, opaque black with an opaque black shadow, and
/// the browser's coverage of its shape without the shadow.
#[derive(Deserialize)]
struct Shadow {
    lists: Vec<Vec<String>>,
    blur: f64,
    alpha: String,
    shape: String,
}

#[derive(Deserialize)]
struct Drawing {
    lists: Vec<Vec<String>>,
    shapes: Vec<Shape>,
    shadows: Vec<Shadow>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    lists: Vec<Vec<String>>,
    shapes: Vec<Shape>,
    shadows: Vec<Shadow>,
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
    /// The defect built into the painter under test, if any.
    defect: Option<Defect>,
}

impl Session {
    fn new(size: u32) -> Self {
        Self {
            metal: Recording {
                device: native(),
                frames: vec![],
            },
            reference: oracle(),
            painter: Painter::new(shader().key, 100_000, SubmissionId(10_000))
                .with_destination(destination_shader().key),
            size,
            next: 1,
            bytes_compared: 0,
            replay_time: Duration::ZERO,
            max_time: Duration::ZERO,
            defect: None,
        }
    }

    /// Draw each callback's lists through one context onto one new canvas.
    fn draw(&mut self, name: &str, batches: &[Vec<String>]) -> Result<Vec<u8>, CanvasError> {
        let handle = self.next;
        self.next += 1;
        assert!(handle < 100_000, "canvas handles reach the painter's range");
        let mut context = Context::new([self.size; 2])?;
        for (source, image) in images() {
            context
                .add_image(source, image)
                .expect("a valid gallery image");
        }
        let rewritten = self.defect.and_then(|d| d.records(batches));
        let batches = rewritten.as_deref().unwrap_or(batches);
        let mut lists = vec![];
        let began = Instant::now();
        for batch in batches {
            let bytes: Vec<_> = batch.iter().map(|s| unhex(s)).collect();
            let slices: Vec<_> = bytes.iter().map(Vec::as_slice).collect();
            let list = context.translate(&slices)?;
            lists.push(match self.defect {
                Some(d) => d.list(list),
                None => list,
            });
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
    #[allow(clippy::too_many_arguments)]
    fn judge(
        &mut self,
        name: &str,
        lists: &[Vec<String>],
        shapes: &[Shape],
        shadows: &[Shadow],
        browser: &[u8],
        classes: &[u8],
    ) -> Result<Verdict, CanvasError> {
        let size = self.size as usize;
        let pixels = self.draw(name, lists)?;
        let mut verdict = (compare::compare(&pixels, browser, classes, size), None);
        // Every comparison that fails, the bitmap's first.
        let mut failed: BTreeSet<String> = BTreeSet::new();
        if !verdict.0.matched {
            failed.insert("bitmap".into());
        }
        let mut shapes_matched = true;
        // Whether a draw's own coverage differs, and only by slivers.
        let (mut coverage_differs, mut coverage_slivers) = (false, true);
        let mut turn = 0;
        let mut judged =
            |verdict: &mut (Comparison, Option<String>), at: String, geometry: Comparison| {
                turn += 1;
                verdict.0.digest ^= geometry.digest.rotate_left(turn);
                if !geometry.matched {
                    failed.insert(at.clone());
                }
                if verdict.0.matched && !geometry.matched {
                    let digest = verdict.0.digest;
                    *verdict = (geometry, Some(at));
                    verdict.0.digest = digest;
                }
            };
        for (i, shape) in shapes.iter().enumerate() {
            let pixels = self.draw(name, &shape.lists)?;
            let geometry = compare::compare_alpha(&pixels, &unhex(&shape.alpha), size);
            coverage_differs |= !geometry.matched;
            coverage_slivers &= geometry.interior.max <= compare::SLIVER
                && geometry.edge.max <= compare::EDGE_DELTA;
            judged(&mut verdict, format!("coverage {i}"), geometry);
            if let Some(fine) = &shape.fine {
                let pixels = self.draw(name, &fine.lists)?;
                let geometry = compare::compare_fine(&pixels, &unhex(&fine.alpha), size);
                shapes_matched &= geometry.matched;
                judged(&mut verdict, format!("shape {i}"), geometry);
            }
        }
        // Each shadow alone: a second comparison, which can only fail a case.
        for (i, shadow) in shadows.iter().enumerate() {
            let pixels = self.draw(name, &shadow.lists)?;
            let result = compare::compare_shadow(
                &pixels,
                &unhex(&shadow.alpha),
                &unhex(&shadow.shape),
                shadow.blur > 0.,
                size,
            );
            judged(&mut verdict, format!("shadow {i}"), result);
        }
        // Only the bitmap's edge pixels differ, by less than half a pixel's
        // coverage, and every shape matches the finer browser rendering: the
        // browser's own edges at this scale. A larger difference decides the
        // pixel rather than antialiasing it.
        let edges = verdict.1.is_none()
            && verdict.0.interior.max == 0
            && verdict.0.edge.max < 128
            && shapes_matched;
        // Every shape matches the finer browser rendering, edges are in the
        // band, and only pixels the browser decided wholly differ, by at most
        // half a sub-scanline's area, as they do in a draw's own coverage:
        // the browser's vertical sampling has dropped or filled a sliver the
        // painter covers by its area.
        let sliver = verdict.1.is_none()
            && coverage_differs
            && coverage_slivers
            && verdict.0.interior.max <= compare::SLIVER
            && verdict.0.edge.max <= compare::EDGE_DELTA
            && shapes_matched;
        Ok(Verdict {
            failed,
            result: verdict.0,
            at: verdict.1,
            edges,
            sliver,
        })
    }
}

struct Verdict {
    failed: BTreeSet<String>,
    result: Comparison,
    at: Option<String>,
    edges: bool,
    sliver: bool,
}

fn row(v: &Verdict) -> String {
    let at = v.at.as_deref().unwrap_or("bitmap");
    let note = match () {
        _ if v.result.matched => "-",
        _ if v.result.one_step() => "one-step",
        _ if v.edges => "edges",
        _ if v.sliver => "sliver",
        _ => "-",
    };
    format!("{}\t{at}\t{note}", v.result)
}

/// The gallery's images: `tile`, 2 x 2, its first pixel opaque black; and
/// `photo`, 4 x 4 (`PHOTO` in `capture.mjs`), premultiplied as the browser
/// stores it.
fn images() -> Vec<(&'static str, Image)> {
    let mut tile = vec![[0; 4]; 4];
    tile[0] = [0, 0, 0, 255];
    let photo: [[u8; 4]; 16] = [
        [255, 0, 0, 255],
        [0, 0, 255, 255],
        [0, 160, 0, 255],
        [250, 250, 40, 255],
        [20, 200, 220, 255],
        [255, 255, 255, 255],
        [120, 30, 160, 255],
        [0, 0, 0, 255],
        [200, 120, 40, 255],
        [60, 60, 60, 255],
        [255, 0, 255, 128],
        [10, 90, 250, 255],
        [0, 255, 0, 255],
        [230, 20, 90, 255],
        [90, 200, 30, 255],
        [255, 160, 0, 255],
    ];
    let premultiplied = |[r, g, b, a]: [u8; 4]| {
        let p = |c: u8| {
            let p = u32::from(c) * u32::from(a) + 128;
            ((p + (p >> 8)) >> 8) as u8
        };
        [p(r), p(g), p(b), a]
    };
    vec![
        (
            "tile",
            Image {
                width: 2,
                height: 2,
                pixels: tile,
            },
        ),
        (
            "photo",
            Image {
                width: 4,
                height: 4,
                pixels: photo.map(premultiplied).to_vec(),
            },
        ),
    ]
}

/// Each defect built into the painter, one at a time, over the cases it
/// changes: the cases that matched and no longer do, or a failure naming
/// a defect no case catches.
fn defects_caught(
    session: &mut Session,
    rows: &[Case],
    judged: &[(usize, BTreeSet<String>)],
    size: u32,
) -> Vec<String> {
    let mut survived = vec![];
    for defect in Defect::all() {
        session.defect = Some(defect);
        let (mut caught, mut components) = (vec![], vec![]);
        for (i, failed) in judged {
            let i = *i;
            let case = &rows[i];
            if !defect.touches(&case.lists) {
                continue;
            }
            let browser = unhex(&case.pixels);
            let classes = compare::classes(&unhex(&case.edges), size as usize);
            let verdict = session.judge(
                &case.name,
                &case.lists,
                &case.shapes,
                &case.shadows,
                &browser,
                &classes,
            );
            // A matched case that differs; or, in a case that already
            // differs, a comparison that passed and now fails.
            match verdict {
                Ok(v) if v.failed.is_subset(failed) => {}
                _ if failed.is_empty() => caught.push(case.name.as_str()),
                Ok(v) => components.push(format!(
                    "{}: {:?}",
                    case.name,
                    v.failed.difference(failed).collect::<Vec<_>>()
                )),
                Err(_) => components.push(format!("{}: refused", case.name)),
            }
        }
        eprintln!(
            "defect {defect:?}: {} matched cases differ {caught:?}; {} cases fail a further comparison {components:?}",
            caught.len(),
            components.len()
        );
        if caught.is_empty() && components.is_empty() {
            survived.push(format!("{defect:?}: no case differs further"));
        }
    }
    session.defect = None;
    survived
}

/// The ledger, and the seeded painters no case catches.
fn evaluate(thin: bool) -> (String, Vec<String>) {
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
    let mut matched_cases = vec![];
    for (case_index, case) in rows.iter().enumerate() {
        assert!(
            names.insert(case.name.clone()),
            "duplicate case {}",
            case.name
        );
        let browser = unhex(&case.pixels);
        let classes = compare::classes(&unhex(&case.edges), size as usize);
        let judged = session.judge(
            &case.name,
            &case.lists,
            &case.shapes,
            &case.shadows,
            &browser,
            &classes,
        );
        if let Ok(v) = &judged {
            matched_cases.push((case_index, v.failed.clone()));
        }
        let verdict = match judged {
            Ok(result) => {
                totals[usize::from(!result.result.matched)] += 1;
                if let Some(seed) = &case.seed {
                    if !result.result.matched {
                        failures.push(format!("{} unseeded: {}", case.name, row(&result)));
                    }
                    assert_eq!(seed.shapes.len(), case.shapes.len(), "{}", case.name);
                    let bad = session
                        .judge(
                            &case.name,
                            &seed.lists,
                            &seed.shapes,
                            &seed.shadows,
                            &browser,
                            &classes,
                        )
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
    // The translucent grid: each channel's distance from the browser,
    // worst and mean, by layer count, colour and alpha apart.
    let mut grid = std::collections::BTreeMap::<String, [f64; 5]>::new();
    for case in rows.iter().filter(|c| c.name.starts_with("blend-grid/")) {
        let layers = case.name.split('/').nth(1).unwrap_or("").to_owned();
        let Ok(pixels) = session.draw(&case.name, &case.lists) else {
            continue;
        };
        let browser = unhex(&case.pixels);
        let entry = grid.entry(layers).or_default();
        for (p, b) in pixels.chunks_exact(4).zip(browser.chunks_exact(4)) {
            let a = u32::from(b[3]);
            let premul = |v: u8| ((u32::from(v) * a + 127) / 255) as u8;
            let ours = [p[2], p[1], p[0], p[3]];
            let theirs = [premul(b[0]), premul(b[1]), premul(b[2]), b[3]];
            for k in 0..4 {
                let d = f64::from(ours[k].abs_diff(theirs[k]));
                let (worst, sum) = if k < 3 { (0, 1) } else { (2, 3) };
                entry[worst] = entry[worst].max(d);
                entry[sum] += d / if k < 3 { 3. } else { 1. };
            }
            entry[4] += 1.;
        }
    }
    for (layers, [cw, cs, aw, asum, n]) in &grid {
        eprintln!(
            "grid {layers} layers: colour worst {cw} mean {:.3}; alpha worst {aw} mean {:.3}",
            cs / n,
            asum / n
        );
    }
    // A translucent solid colour is the browser's in every channel over
    // the whole grid.
    assert!(
        thin || grid.len() == 4 && grid.values().all(|g| g[0] == 0. && g[2] == 0.),
        "the translucent grid differs from the browser: {grid:?}"
    );
    let survived = match thin {
        true => vec![],
        false => defects_caught(&mut session, &rows, &matched_cases, size),
    };
    (ledger, survived)
}

#[test]
#[ignore = "requires pinned Chrome and Metal"]
fn seeded_browser_comparison() {
    let (_, survived) = evaluate(true);
    assert!(survived.is_empty());
}

#[test]
#[ignore = "requires pinned Chrome and Metal"]
fn browser_canvas_ledger() {
    let (actual, survived) = evaluate(false);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/browser/ledger.tsv");
    if std::env::var_os("EXACT_PAINTER_LEDGER").as_deref() == Some("candidate".as_ref()) {
        let candidate = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/painter-ledger.tsv");
        std::fs::write(candidate, &actual).unwrap();
    }
    let expected = std::fs::read_to_string(path).expect("checked-in Canvas pixel ledger");
    let drift = drift(&expected, &actual);
    eprintln!("{drift}");
    assert!(
        survived.is_empty(),
        "seeded painters survived:\n{}",
        survived.join("\n")
    );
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
        panic!("Canvas pixel ledger changed\n{drift}");
    }
}

/// Matched cases the candidate loses and gains against the checked-in
/// ledger, by name. A lost case is one that was `matched` and is now
/// anything else or absent.
struct Drift {
    floor: usize,
    lost: Vec<String>,
    gained: Vec<String>,
}

fn drift(expected: &str, actual: &str) -> Drift {
    let matched = |ledger: &str| -> BTreeSet<String> {
        ledger
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('\t'))
            .filter(|(_, rest)| rest.starts_with("matched\t"))
            .map(|(name, _)| name.to_owned())
            .collect()
    };
    let (before, after) = (matched(expected), matched(actual));
    Drift {
        floor: before.len(),
        lost: before.difference(&after).cloned().collect(),
        gained: after.difference(&before).cloned().collect(),
    }
}

impl std::fmt::Display for Drift {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "matched floor {}: {} lost {:?}; {} gained {:?}",
            self.floor,
            self.lost.len(),
            self.lost,
            self.gained.len(),
            self.gained
        )
    }
}

#[test]
fn seeded_a_lost_matched_case_is_named() {
    let before = "# header\na\tmatched\t0/0\nb\tdiffers\t1/1\nc\tmatched\t0/0\n";
    let after = "# header\na\tdiffers\t0/1\nb\tmatched\t0/0\n";
    let d = drift(before, after);
    assert_eq!(
        (d.floor, d.lost, d.gained),
        (2, vec!["a".into(), "c".into()], vec!["b".into()])
    );
    let same = drift(before, before);
    assert!(same.lost.is_empty() && same.gained.is_empty());
}
