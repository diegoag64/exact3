//! The stored browser captures. The development set keeps its rectangles; the
//! held-out set keeps, a seed, only a digest of the frames the browser
//! measured, so the tree says whether the engine matched and nothing about
//! what the browser computed. Every row is bound to a digest of the document
//! and the page fixture it was measured from, and both files carry one
//! generation identity.
use crate::{
    browser::Browser,
    document::Node,
    generate::{generate, Family, Set},
    geometry::{compare, Frame, Frames},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

pub const BATCH: usize = 64;
const PIN: &str = "Chrome 156.0.8078.4";
/// The page fixture and the measuring code, both in the browser script.
const MEASURE: &str = include_str!("browser.mjs");

/// What a stored capture says the engine must produce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expected {
    Frames(Frames),
    Digest(String),
}

pub type Capture = (u64, Expected);

pub fn data_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("data")
        .join(name)
}

fn path(set: Set) -> PathBuf {
    data_path(match set {
        Set::Development => "development.frames",
        Set::HeldOut => "held-out.digests",
    })
}

pub fn hex(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes.as_ref())[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The digest of the serialised document and the page that measured it.
pub fn document_digest(document: &Node) -> String {
    hex(format!("{MEASURE}\0{}", document.browser_html()))
}

pub fn frames_digest(frames: &Frames) -> String {
    hex(render_frames(frames))
}

fn header(set: Set, generation: &str) -> String {
    let rows = match set {
        Set::Development => "seed, document digest, then preorder boxes: x,y,w,h in 1/64 px from the page and the scrolling area's width,height in px",
        Set::HeldOut => "seed, document digest, digest of the captured frames",
    };
    format!("# layout corpus v2; {PIN}; generation {generation}; {rows}")
}

fn generation(development: &str, held_out: &str) -> String {
    hex(format!("{development}\0{held_out}"))
}

fn split_header(input: &str) -> Result<(&str, &str), String> {
    input
        .split_once('\n')
        .ok_or_else(|| "a capture file needs a header".to_owned())
}

/// Both sets, refused unless they come from one generation and every row
/// was measured from the document the writers now produce.
pub fn load_both() -> Result<[Vec<Capture>; 2], String> {
    let read = |set| {
        let path = path(set);
        fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))
    };
    parse_both(&read(Set::Development)?, &read(Set::HeldOut)?)
}

pub fn load(set: Set) -> Result<Vec<Capture>, String> {
    let [development, held_out] = load_both()?;
    Ok(match set {
        Set::Development => development,
        Set::HeldOut => held_out,
    })
}

pub fn parse_both(development: &str, held_out: &str) -> Result<[Vec<Capture>; 2], String> {
    let (dev_header, dev_body) = split_header(development)?;
    let (held_header, held_body) = split_header(held_out)?;
    let identity = generation(dev_body, held_body);
    for (set, found) in [(Set::Development, dev_header), (Set::HeldOut, held_header)] {
        if found != header(set, &identity) {
            return Err(format!(
                "the {} captures are not of generation {identity} with the other set; recapture both",
                set.name()
            ));
        }
    }
    Ok([
        parse(Set::Development, dev_body)?,
        parse(Set::HeldOut, held_body)?,
    ])
}

fn parse(set: Set, body: &str) -> Result<Vec<Capture>, String> {
    let mut lines = body.lines();
    let mut cases = Vec::with_capacity(crate::generate::SET_SIZE as usize);
    for seed in set.seeds() {
        let line = lines
            .next()
            .ok_or_else(|| format!("missing capture for seed {seed}"))?;
        let mut fields = line.split('\t');
        if fields.next().and_then(|n| n.parse().ok()) != Some(seed) {
            return Err(format!("expected seed {seed} first"));
        }
        let document = generate(seed);
        if fields.next() != Some(document_digest(&document).as_str()) {
            return Err(format!(
                "seed {seed}: the writers now produce another document than the one measured; recapture"
            ));
        }
        let expected = match set {
            Set::Development => {
                let frames = parse_frames(seed, fields)?;
                if frames.len() != document.count() {
                    return Err(format!(
                        "seed {seed}: captured {} of {} boxes",
                        frames.len(),
                        document.count()
                    ));
                }
                Expected::Frames(frames)
            }
            Set::HeldOut => match (fields.next(), fields.next()) {
                (Some(digest), None) if digest.len() == 32 => Expected::Digest(digest.into()),
                _ => return Err(format!("seed {seed}: expected one frames digest")),
            },
        };
        cases.push((seed, expected));
    }
    if lines.next().is_some() {
        return Err(format!("extra captures in {}", set.name()));
    }
    Ok(cases)
}

pub fn parse_frames<'a>(
    seed: u64,
    fields: impl Iterator<Item = &'a str>,
) -> Result<Frames, String> {
    fields
        .map(|box_frame| {
            if box_frame == "-" {
                return Ok(None);
            }
            let numbers: Vec<i32> = box_frame
                .split(',')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .map_err(|_| format!("seed {seed}: invalid frame integer"))?;
            let &[x, y, w, h, sw, sh] = numbers.as_slice() else {
                return Err(format!(
                    "seed {seed}: a frame has four coordinates and two extents"
                ));
            };
            if [w, h, sw, sh].iter().any(|n| *n < 0) {
                return Err(format!("seed {seed}: invalid box size or scroll extent"));
            }
            Ok(Some(Frame {
                rect: [x, y, w, h],
                scroll: [sw, sh],
            }))
        })
        .collect()
}

pub fn render_frames(frames: &Frames) -> String {
    let mut output = String::new();
    for frame in frames {
        if !output.is_empty() {
            output.push('\t');
        }
        if let Some(frame) = frame {
            let [x, y, w, h] = frame.rect;
            let [sw, sh] = frame.scroll;
            write!(output, "{x},{y},{w},{h},{sw},{sh}").unwrap();
        } else {
            output.push('-');
        }
    }
    output
}

pub fn atomic_write(path: &Path, contents: &str) -> Result<(), String> {
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let result = fs::write(&temp, contents).and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|e| format!("write {}: {e}", path.display()))
}

pub fn browser_frames(browser: &mut Browser, seeds: &[u64]) -> Result<Vec<(u64, Frames)>, String> {
    let mut cases = Vec::with_capacity(seeds.len());
    for seeds in seeds.chunks(BATCH) {
        let docs: Vec<_> = seeds.iter().map(|&seed| generate(seed)).collect();
        let docs: Vec<_> = docs.iter().collect();
        let frames = browser.capture(&docs)?;
        cases.extend(seeds.iter().copied().zip(frames));
    }
    Ok(cases)
}

fn body(set: Set, cases: &[(u64, Frames)]) -> String {
    let mut output = String::new();
    for (seed, frames) in cases {
        let digest = document_digest(&generate(*seed));
        match set {
            Set::Development => writeln!(output, "{seed}\t{digest}\t{}", render_frames(frames)),
            Set::HeldOut => writeln!(output, "{seed}\t{digest}\t{}", frames_digest(frames)),
        }
        .unwrap();
    }
    output
}

/// Measures both sets and writes both files with one generation identity.
pub fn record() -> Result<(), String> {
    let mut browser = Browser::start()?;
    let mut bodies = Vec::new();
    for set in [Set::Development, Set::HeldOut] {
        let seeds = set.seeds().collect::<Vec<_>>();
        bodies.push(body(set, &browser_frames(&mut browser, &seeds)?));
    }
    let identity = generation(&bodies[0], &bodies[1]);
    let files: Vec<_> = [Set::Development, Set::HeldOut]
        .into_iter()
        .zip(&bodies)
        .map(|(set, body)| format!("{}\n{body}", header(set, &identity)))
        .collect();
    parse_both(&files[0], &files[1])?;
    atomic_write(&path(Set::Development), &files[0])?;
    atomic_write(&path(Set::HeldOut), &files[1])
}

/// Documents a recapture rechecks per set.
pub const SAMPLE: u64 = 96;

/// The recapture's sample for a rotation value: a block of 96 consecutive
/// seeds, 16 of each family, so 32 consecutive values recheck every seed.
pub fn sample(set: Set, rotation: u64) -> Vec<u64> {
    let size = crate::generate::SET_SIZE;
    let block = rotation % size.div_ceil(SAMPLE);
    (0..SAMPLE)
        .map(|k| set.seeds().start + (block * SAMPLE + k) % size)
        .collect()
}

fn sample_drift(set: Set, stored: &[Capture], fresh: Vec<(u64, Frames)>) -> Vec<String> {
    let start = set.seeds().start;
    let mut failures = Vec::new();
    let mut held_out = BTreeMap::new();
    for (seed, frames) in fresh {
        match &stored[(seed - start) as usize].1 {
            Expected::Frames(expected) => {
                if let Some(difference) = compare(expected, &frames) {
                    failures.push(format!("{} seed {seed}: {difference}", set.name()));
                }
            }
            Expected::Digest(digest) => {
                if *digest != frames_digest(&frames) {
                    *held_out.entry(Family::for_seed(seed)).or_insert(0) += 1;
                }
            }
        }
    }
    failures.extend(
        held_out
            .into_iter()
            .map(|(family, count)| format!("held-out {family}: {count} sampled captures drifted")),
    );
    failures
}

/// Recaptures the rotation's sample of both sets and compares it with the store.
pub fn validate_sample(rotation: u64) -> Result<usize, String> {
    let mut browser = Browser::start()?;
    let stored = load_both()?;
    let mut total = 0;
    let mut failures = Vec::new();
    for (set, stored) in [Set::Development, Set::HeldOut].into_iter().zip(&stored) {
        let fresh = browser_frames(&mut browser, &sample(set, rotation))?;
        total += fresh.len();
        failures.extend(sample_drift(set, stored, fresh));
    }
    if failures.is_empty() {
        Ok(total)
    } else {
        Err(failures.join("\n"))
    }
}

/// The recapture's rotation: a number, or `hour` for the hours since the Unix
/// epoch at the run, which the hourly row supplies. The value is printed so a
/// failure is reproducible with it.
pub fn rotation() -> Result<u64, String> {
    let value = std::env::var("EXACT_CORPUS_ROTATION").unwrap_or_default();
    let rotation = if value == "hour" {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() / 3600)
            .map_err(|e| e.to_string())?
    } else {
        value.parse().map_err(|_| {
            "Set EXACT_CORPUS_ROTATION to a number or `hour` (the hourly row supplies `hour`)"
                .to_owned()
        })?
    };
    println!("recapture rotation {rotation}");
    Ok(rotation)
}

#[cfg(test)]
#[path = "captures_tests.rs"]
mod tests;
