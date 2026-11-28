//! The stored browser captures. The development set keeps its rectangles; the
//! held-out set keeps, a seed, only a digest of the frames the browser
//! measured, so the tree says whether the engine matched and nothing about
//! what the browser computed. Every row is bound to a digest of the document
//! and the page fixture it was measured from, and both files carry one
//! generation identity.
use crate::{
    browser::Browser,
    document::Node,
    generate::{generate, Family},
    geometry::{compare, Frame, Frames},
    ranges::{Corpus, Set, CORPORA, PER_FAMILY},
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
const MEASURE_V2: &str = include_str!("browser-v2.mjs");
const MEASURE_V4: &str = include_str!("browser.mjs");
const MEASURE_V5: &str = include_str!("browser-columns.mjs");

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

pub fn path(corpus: Corpus, set: Set) -> PathBuf {
    data_path(&corpus.file(match set {
        Set::Development => "development.frames",
        Set::HeldOut => "held-out.digests",
    }))
}

pub fn hex(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes.as_ref())[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The digest of the serialised document and the page that measured it.
pub fn document_digest(corpus: Corpus, document: &Node) -> String {
    let html = document.browser_html();
    if corpus.current() {
        let measure = if corpus.captures_column_fragments() {
            MEASURE_V5
        } else {
            MEASURE_V4
        };
        hex(format!(
            "{measure}\0{}\0{html}",
            crate::scroll_hosts::OBSERVATION
        ))
    } else {
        hex(format!("{MEASURE_V2}\0{html}"))
    }
}

/// The held-out digest of a document's frames. In the added families it is
/// keyed by the document's digest, so equal frames in two documents do not
/// share a digest. It covers exactly the fields the development comparison
/// compares (`compared`): a test holds the two verdicts equal on every
/// development document.
pub fn frames_digest(corpus: Corpus, document: &str, frames: &Frames) -> String {
    if corpus.current() {
        hex(format!("{document}\0{}", compared(frames)))
    } else {
        hex(render_frames(frames))
    }
}

const DIGITS: &str = "32 lowercase hexadecimal digits";

/// Exactly 32 lowercase hexadecimal digits.
pub fn is_digest(field: &str) -> bool {
    field.len() == 32
        && field
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn header(corpus: Corpus, set: Set, generation: &str) -> String {
    let rows = match set {
        Set::Development => "seed, document digest, then preorder boxes: x,y,w,h in 1/64 px from the page and the scrolling area's width,height in px",
        Set::HeldOut => "seed, document digest, digest of the captured frames",
    };
    let version = if corpus.captures_column_fragments() {
        5
    } else if corpus.current() {
        4
    } else {
        2
    };
    let tail = if corpus.current() && set == Set::Development {
        "; optional scrollport x,y,w,h in 1/64 px; then ;t= the text's line rectangles and ;i= an inline box's pieces, x,y,w,h in 1/64 px joined by /"
    } else {
        ""
    };
    let fragments = if corpus.captures_column_fragments() && set == Set::Development {
        "; then ;c= ordered client rectangles of a fragmented block box"
    } else {
        ""
    };
    format!("# layout corpus v{version}; {PIN}; generation {generation}; {rows}{tail}{fragments}")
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
pub fn load_both(corpus: Corpus) -> Result<[Vec<Capture>; 2], String> {
    let read = |set| {
        let path = path(corpus, set);
        fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))
    };
    parse_both(corpus, &read(Set::Development)?, &read(Set::HeldOut)?)
}

pub fn load(corpus: Corpus, set: Set) -> Result<Vec<Capture>, String> {
    let [development, held_out] = load_both(corpus)?;
    Ok(match set {
        Set::Development => development,
        Set::HeldOut => held_out,
    })
}

pub fn parse_both(
    corpus: Corpus,
    development: &str,
    held_out: &str,
) -> Result<[Vec<Capture>; 2], String> {
    let (dev_header, dev_body) = split_header(development)?;
    let (held_header, held_body) = split_header(held_out)?;
    let identity = generation(dev_body, held_body);
    for (set, found) in [(Set::Development, dev_header), (Set::HeldOut, held_header)] {
        if found != header(corpus, set, &identity) {
            return Err(format!(
                "the {} captures are not of generation {identity} with the other set; recapture both",
                set.name()
            ));
        }
    }
    Ok([
        parse(corpus, Set::Development, dev_body)?,
        parse(corpus, Set::HeldOut, held_body)?,
    ])
}

fn parse(corpus: Corpus, set: Set, body: &str) -> Result<Vec<Capture>, String> {
    let mut lines = body.lines();
    let mut cases = Vec::with_capacity(corpus.len() as usize);
    for seed in corpus.seeds(set) {
        let line = lines
            .next()
            .ok_or_else(|| format!("missing capture for seed {seed}"))?;
        let mut fields = line.split('\t');
        if fields.next().and_then(|n| n.parse().ok()) != Some(seed) {
            return Err(format!("expected seed {seed} first"));
        }
        let document = generate(seed);
        if fields.next() != Some(document_digest(corpus, &document).as_str()) {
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
                (Some(digest), None) if is_digest(digest) => Expected::Digest(digest.into()),
                _ => {
                    return Err(format!(
                        "seed {seed}: expected one frames digest of {DIGITS}"
                    ))
                }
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
    fn numbers(seed: u64, text: &str) -> Result<Vec<i32>, String> {
        text.split(',')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| format!("seed {seed}: invalid frame integer"))
    }
    fn list(seed: u64, text: &str) -> Result<Vec<[i32; 4]>, String> {
        if text.is_empty() {
            return Ok(Vec::new());
        }
        text.split('/')
            .map(|rect| match numbers(seed, rect)?[..] {
                [x, y, w, h] if w >= 0 && h >= 0 => Ok([x, y, w, h]),
                _ => Err(format!("seed {seed}: invalid rectangle {rect}")),
            })
            .collect()
    }
    fields
        .map(|box_frame| {
            if box_frame == "-" {
                return Ok(None);
            }
            let mut parts = box_frame.split(';');
            let numbers = numbers(seed, parts.next().unwrap_or_default())?;
            let &[x, y, w, h, sw, sh, ref tail @ ..] = numbers.as_slice() else {
                return Err(format!(
                    "seed {seed}: a frame has four coordinates and two extents"
                ));
            };
            if [w, h, sw, sh].iter().any(|n| *n < 0) {
                return Err(format!("seed {seed}: invalid box size or scroll extent"));
            }
            let port = match tail {
                [] => None,
                &[x, y, w, h] if w >= 0 && h >= 0 => Some([x, y, w, h]),
                _ => return Err(format!("seed {seed}: invalid scrollport")),
            };
            let mut frame = Frame::new([x, y, w, h], [sw, sh], port);
            for part in parts {
                match part.split_at_checked(2) {
                    Some(("t=", rects)) if frame.text.is_none() && frame.pieces.is_none() => {
                        frame.text = Some(list(seed, rects)?)
                    }
                    Some(("i=", rects)) if frame.pieces.is_none() && frame.fragments.is_none() => {
                        frame.pieces = Some(list(seed, rects)?)
                    }
                    Some(("c=", rects)) if frame.fragments.is_none() && frame.pieces.is_none() => {
                        let rects = list(seed, rects)?;
                        if rects.len() < 2 {
                            return Err(format!(
                                "seed {seed}: fragmented box needs at least two pieces"
                            ));
                        }
                        frame.fragments = Some(rects);
                    }
                    _ => return Err(format!("seed {seed}: invalid frame part {part}")),
                }
            }
            Ok(Some(frame))
        })
        .collect()
}

pub fn render_frames(frames: &Frames) -> String {
    render(frames, false)
}

/// The fields `geometry::compare` reads, rendered: for a non-atomic inline
/// box its scrollport, its text's lines and its ordered pieces; for every
/// other box its border box, scroll extents, scrollport, lines and any
/// ordered column fragments.
pub fn compared(frames: &Frames) -> String {
    render(frames, true)
}

/// The frames as stored, or (`compared`) only the fields the comparison
/// reads: an inline box's own rectangle and extents are not compared.
fn render(frames: &Frames, compared: bool) -> String {
    fn list(output: &mut String, rects: &[[i32; 4]]) {
        for (i, [x, y, w, h]) in rects.iter().enumerate() {
            if i != 0 {
                output.push('/');
            }
            write!(output, "{x},{y},{w},{h}").unwrap();
        }
    }
    let mut output = String::new();
    for (i, frame) in frames.iter().enumerate() {
        if i != 0 {
            output.push('\t');
        }
        let Some(frame) = frame else {
            output.push('-');
            continue;
        };
        if compared && frame.inline() {
            output.push_str("inline");
        } else {
            let [x, y, w, h] = frame.rect;
            let [sw, sh] = frame.scroll;
            write!(output, "{x},{y},{w},{h},{sw},{sh}").unwrap();
        }
        if let Some([x, y, w, h]) = frame.port {
            write!(output, ",{x},{y},{w},{h}").unwrap();
        }
        if let Some(text) = &frame.text {
            output.push_str(";t=");
            list(&mut output, text);
        }
        if let Some(pieces) = &frame.pieces {
            output.push_str(";i=");
            list(&mut output, pieces);
        }
        if let Some(fragments) = &frame.fragments {
            output.push_str(";c=");
            list(&mut output, fragments);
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

fn browser_frames(
    browser: &mut Browser,
    set: Set,
    seeds: &[u64],
) -> Result<Vec<(u64, Frames)>, String> {
    let mut cases = Vec::with_capacity(seeds.len());
    for seeds in seeds.chunks(BATCH) {
        let docs: Vec<_> = seeds.iter().map(|&seed| generate(seed)).collect();
        let docs: Vec<_> = docs.iter().collect();
        let frames = browser.capture(&docs).map_err(|error| match set {
            Set::Development => format!(
                "development seeds {}–{}: {error}",
                seeds[0],
                seeds[seeds.len() - 1]
            ),
            Set::HeldOut => "held-out capture failed its browser or host observation checks".into(),
        })?;
        cases.extend(seeds.iter().copied().zip(frames));
    }
    Ok(cases)
}

fn body(corpus: Corpus, set: Set, cases: &[(u64, Frames)]) -> String {
    let mut output = String::new();
    for (seed, frames) in cases {
        let digest = document_digest(corpus, &generate(*seed));
        match set {
            Set::Development => writeln!(output, "{seed}\t{digest}\t{}", render_frames(frames)),
            Set::HeldOut => writeln!(
                output,
                "{seed}\t{digest}\t{}",
                frames_digest(corpus, &digest, frames)
            ),
        }
        .unwrap();
    }
    output
}

/// Measures both sets and writes both files with one generation identity.
pub fn record(corpus: Corpus) -> Result<(), String> {
    let mut browser = Browser::start_for(corpus)?;
    let mut bodies = Vec::new();
    for set in [Set::Development, Set::HeldOut] {
        let seeds = corpus.seeds(set).collect::<Vec<_>>();
        bodies.push(body(
            corpus,
            set,
            &browser_frames(&mut browser, set, &seeds)?,
        ));
    }
    let identity = generation(&bodies[0], &bodies[1]);
    let files: Vec<_> = [Set::Development, Set::HeldOut]
        .into_iter()
        .zip(&bodies)
        .map(|(set, body)| format!("{}\n{body}", header(corpus, set, &identity)))
        .collect();
    parse_both(corpus, &files[0], &files[1])?;
    let development = path(corpus, Set::Development);
    fs::create_dir_all(development.parent().unwrap())
        .map_err(|e| format!("create capture directory: {e}"))?;
    atomic_write(&path(corpus, Set::Development), &files[0])?;
    atomic_write(&path(corpus, Set::HeldOut), &files[1])
}

/// Each rotation takes the next 16 seeds per family, wrapping at the end.
pub const SAMPLE_PER_FAMILY: u64 = 16;
pub const ROTATIONS: u64 = PER_FAMILY.div_ceil(SAMPLE_PER_FAMILY);

pub fn sample(corpus: Corpus, set: Set, rotation: u64) -> Vec<u64> {
    let size = corpus.len();
    let count = SAMPLE_PER_FAMILY * corpus.families().len() as u64;
    let first = rotation % ROTATIONS * count;
    (0..count)
        .map(|k| corpus.seeds(set).start + (first + k) % size)
        .collect()
}

fn sample_drift(
    corpus: Corpus,
    set: Set,
    stored: &[Capture],
    fresh: Vec<(u64, Frames)>,
) -> Vec<String> {
    let start = corpus.seeds(set).start;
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
                let document = document_digest(corpus, &generate(seed));
                if *digest != frames_digest(corpus, &document, &frames) {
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
    let mut browsers = [None, None, None];
    let mut total = 0;
    let mut failures = Vec::new();
    for &corpus in CORPORA {
        let version =
            usize::from(corpus.current()) + usize::from(corpus.captures_column_fragments());
        let browser = &mut browsers[version];
        if browser.is_none() {
            *browser = Some(Browser::start_for(corpus)?);
        }
        let browser = browser.as_mut().unwrap();
        let stored = load_both(corpus)?;
        for (set, stored) in Set::BOTH.into_iter().zip(&stored) {
            let fresh = browser_frames(browser, set, &sample(corpus, set, rotation))?;
            total += fresh.len();
            failures.extend(sample_drift(corpus, set, stored, fresh));
        }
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
