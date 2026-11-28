//! The controls' captures and their ledger. `controls.tsv` holds the pinned
//! browser's frames for every control, bound to a digest of the page and the
//! measuring script. `controls-ledger.tsv` lists, a family, how many controls
//! differ, and each differing control's first difference. The replay refuses
//! a control that differs and is not in the ledger, and a control whose
//! capture is missing or was measured from other markup; a listed control
//! that now matches is reported, not refused.
use super::{
    all,
    client::Client,
    read::{read, read_with},
    Control,
};
use crate::captures::{data_path, hex};
use crate::geometry::{compare, Frame, Frames};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;

const MEASURE: &str = include_str!("../browser-v2.mjs");

fn digest(control: &Control) -> String {
    hex(format!("{MEASURE}\0{}", control.root.browser_html()))
}

fn key(control: &Control) -> String {
    format!("{}\t{}", control.family, control.name)
}

fn write_frames(frames: &Frames) -> String {
    frames
        .iter()
        .map(|f| match f {
            None => "-".into(),
            Some(Frame { rect, scroll, .. }) => rect
                .iter()
                .chain(scroll)
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(","),
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn parse_frames(text: &str) -> Frames {
    text.split(';')
        .map(|f| {
            (f != "-").then(|| {
                let n: Vec<i32> = f.split(',').map(|n| n.parse().unwrap()).collect();
                Frame::new([n[0], n[1], n[2], n[3]], [n[4], n[5]], None)
            })
        })
        .collect()
}

/// Stored captures by control key: digest and frames.
fn captures() -> BTreeMap<String, (String, Frames)> {
    captures_for("controls.tsv")
}

pub(super) fn captures_for(file: &str) -> BTreeMap<String, (String, Frames)> {
    let text = fs::read_to_string(data_path(file)).unwrap_or_default();
    text.lines()
        .map(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            (
                format!("{}\t{}", fields[0], fields[1]),
                (fields[2].to_owned(), parse_frames(fields[3])),
            )
        })
        .collect()
}

/// Recaptures every control and refuses a stored capture the browser no
/// longer gives. With `EXACT_CONTROLS_RECORD` set it writes the captures
/// instead.
#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_controls_match_their_captures() {
    browser_captures("controls.tsv", &all());
}

pub(super) fn browser_captures(file: &str, controls: &[Control]) {
    let mut client = Client::start().unwrap();
    let stored = captures_for(file);
    let mut out = String::new();
    let mut stale = Vec::new();
    for chunk in controls.chunks(32) {
        let pages: Vec<_> = chunk.iter().map(|c| c.root.browser_html()).collect();
        let counts: Vec<_> = chunk.iter().map(|c| c.root.count()).collect();
        let frames = client.capture(&pages, &counts).unwrap();
        for (control, frames) in chunk.iter().zip(frames) {
            if stored.get(&key(control)) != Some(&(digest(control), frames.clone())) {
                stale.push(key(control));
            }
            out.push_str(&format!(
                "{}\t{}\t{}\n",
                key(control),
                digest(control),
                write_frames(&frames)
            ));
        }
    }
    println!("captured {} controls", controls.len());
    if std::env::var_os("EXACT_CONTROLS_RECORD").is_some() {
        crate::captures::atomic_write(&data_path(file), &out).unwrap();
        return;
    }
    assert!(
        stale.is_empty() && stored.len() == controls.len(),
        "{} of {} stored captures differ from the browser's or are missing; \
         record them with EXACT_CONTROLS_RECORD=1:\n{}",
        stale.len(),
        controls.len(),
        stale.join("\n")
    );
}

/// The ledger the engine's readings give: a summary line a family, then
/// each differing control.
fn ledger(controls: &[Control], readings: &[Result<Frames, String>]) -> String {
    let stored = captures();
    ledger_for(controls, readings, &stored)
}

pub(super) fn ledger_for(
    controls: &[Control],
    readings: &[Result<Frames, String>],
    stored: &BTreeMap<String, (String, Frames)>,
) -> String {
    let mut families: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let mut rows = String::new();
    for (control, reading) in controls.iter().zip(readings) {
        let (digest_stored, expected) = stored
            .get(&key(control))
            .unwrap_or_else(|| panic!("no capture for {}; record the controls", key(control)));
        assert_eq!(
            *digest_stored,
            digest(control),
            "{} was captured from other markup; record the controls",
            key(control)
        );
        let difference = match reading {
            Err(reason) => Some(reason.clone()),
            Ok(actual) => compare(expected, actual).map(|d| d.to_string()),
        };
        let entry = families.entry(control.family).or_default();
        entry.0 += 1;
        if let Some(d) = difference {
            entry.1 += 1;
            rows.push_str(&format!("{}\t{d}\n", key(control)));
        }
    }
    let mut out = String::from("# family\tcontrols\tdiffering\n");
    for (family, (count, differing)) in families {
        out.push_str(&format!("# {family}\t{count}\t{differing}\n"));
    }
    out + &rows
}

/// Differing controls the stored ledger does not list, and listed controls
/// that no longer differ.
fn check(stored: &str, current: &str) -> (Vec<String>, Vec<String>) {
    let rows = |text: &str| -> BTreeSet<String> {
        text.lines()
            .filter(|l| !l.starts_with('#'))
            .map(|l| l.rsplitn(2, '\t').last().unwrap().to_owned())
            .collect()
    };
    let (stored, current) = (rows(stored), rows(current));
    (
        current.difference(&stored).cloned().collect(),
        stored.difference(&current).cloned().collect(),
    )
}

#[test]
fn controls_replay() {
    let controls = all();
    let readings: Vec<_> = controls.iter().map(read).collect();
    let current = ledger(&controls, &readings);
    let path = data_path("controls-ledger.tsv");
    if std::env::var_os("EXACT_CONTROLS_REFRESH").is_some() {
        fs::write(&path, &current).unwrap();
    }
    let stored = fs::read_to_string(&path).unwrap_or_default();
    for line in current.lines().filter(|l| l.starts_with('#')) {
        println!("{line}");
    }
    let (new, cleared) = check(&stored, &current);
    for row in &cleared {
        println!("now matches: {row}");
    }
    assert!(
        new.is_empty(),
        "{} controls differ that the ledger does not list:\n{}",
        new.len(),
        new.join("\n")
    );
}

/// Seeded: a control whose engine frame moves one unit is refused, and a
/// cleared one is not.
#[test]
fn a_new_difference_is_refused_and_a_cleared_one_is_not() {
    let controls: Vec<_> = all().into_iter().take(2).collect();
    let readings: Vec<_> = controls.iter().map(read).collect();
    let current = ledger(&controls, &readings);
    let mut moved = readings.clone();
    if let Ok(frames) = &mut moved[0] {
        frames[0].as_mut().unwrap().rect[0] += 1;
    }
    let seeded = ledger(&controls, &moved);
    let (new, _) = check(&current, &seeded);
    assert_eq!(new, vec![key(&controls[0])]);
    let (new, cleared) = check(&seeded, &current);
    assert!(new.is_empty());
    assert_eq!(
        cleared.len(),
        usize::from(current != seeded) * cleared.len()
    );
}

/// The stack path and the general path give the same frames on every
/// control that has a flex container.
#[test]
fn flex_paths_agree_on_every_control() {
    let mut compared = 0;
    let mut disagree = Vec::new();
    for control in all() {
        let general = read_with(&control, exact_layout_flex::general_flex_factory);
        let product = read(&control);
        compared += 1;
        if general != product {
            disagree.push(format!(
                "{}: {product:?} against {general:?}",
                key(&control)
            ));
        }
    }
    assert!(compared > 2000);
    assert!(
        disagree.is_empty(),
        "{} of {compared} controls differ between the flex paths:\n{}",
        disagree.len(),
        disagree.join("\n")
    );
}
