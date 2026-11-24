//! Every text ends in a verdict: a NUL byte is refused, not looped on, and seeded
//! mutations of the first game's scene and of each refusal fixture end, each
//! with a verdict and no panic (LLP 1183.004 K13).

mod common;

use common::*;
#[cfg(debug_assertions)]
use exact_game_scene_text::Seed;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// Item 8: a NUL is consumed and refused wherever it stands; the end of the
/// input is not a NUL.
fn a_nul_byte_is_refused(by: By) {
    for text in [
        "\0",
        "\0\0\0",
        "  \0\n",
        "scene s\n\0\n  entity\n",
        "scene s\n  entity \0\n",
        "scene s\n  entity a\n    Named { label: \"a\0\" }\n",
    ] {
        let v = finished(by, text);
        assert!(!v.is_empty(), "{text:?} is not refused");
        assert!(v.iter().all(|id| *id == "K-syntax"), "{text:?}: {v:?}");
    }
}

#[test]
fn a_nul_byte_is_refused_plain() {
    a_nul_byte_is_refused(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_8_nul_ignored_is_refused() {
    refuses(Seed::NulIgnored, a_nul_byte_is_refused);
}

/// The ids a text's verdict holds, or a failure if it gives none within
/// [`HUNG_AFTER`].
fn finished(by: By, text: &str) -> Vec<&'static str> {
    let (send, receive) = mpsc::channel();
    let text = text.to_string();
    std::thread::spawn(move || {
        let v = by.one(&probe(), "n.scene", &text);
        let _ = send.send(ids(&v));
    });
    receive
        .recv_timeout(HUNG_AFTER)
        .expect("the check gives a verdict in time")
}

/// The first game's scene, each refusal fixture and each reviewed input, by name.
fn inputs() -> Vec<(String, Vec<u8>)> {
    let root = env!("CARGO_MANIFEST_DIR");
    let field = format!("{root}/../fixtures/lantern-field/content/field.scene");
    let mut paths = vec![field];
    let dirs = [
        format!("{root}/tests/refusals"),
        format!("{root}/tests/refusals/several"),
        format!("{root}/tests/reviewed"),
    ];
    for dir in dirs {
        let mut found: Vec<String> = std::fs::read_dir(&dir)
            .expect("the fixtures")
            .map(|e| e.expect("an entry").path().display().to_string())
            .filter(|p| p.ends_with(".scene"))
            .collect();
        found.sort();
        paths.extend(found);
    }
    let read = |p: &String| (p.clone(), std::fs::read(p).expect("a fixture"));
    let mut inputs: Vec<(String, Vec<u8>)> = paths.iter().map(read).collect();
    // The reviewers' one zero byte is built here: the tree holds no file with a NUL.
    inputs.push(("reviewed: one NUL".into(), vec![0]));
    inputs
}

/// A seeded generator, so a failing mutation is found again by its number.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Mutation `n` of `bytes`: one to four byte flips, deletions, duplications of a
/// span, or a truncation.
fn mutate(bytes: &[u8], n: u64) -> Vec<u8> {
    let mut state = n;
    let mut out = bytes.to_vec();
    for _ in 0..1 + next(&mut state) % 4 {
        if out.is_empty() {
            break;
        }
        let at = (next(&mut state) % out.len() as u64) as usize;
        match next(&mut state) % 4 {
            0 => out[at] ^= 1 << (next(&mut state) % 8),
            1 => {
                out.remove(at);
            }
            2 => {
                let end = (at + 1 + (next(&mut state) % 16) as usize).min(out.len());
                let span = out[at..end].to_vec();
                out.splice(at..at, span);
            }
            _ => out.truncate(at),
        }
    }
    out
}

/// Mutations of each input.
const MUTATIONS: usize = 20_000;

/// Item 8: 20,000 seeded mutations of the first game's scene and of each refusal
/// fixture each end with a verdict within [`HUNG_AFTER`], and none panics. The
/// slowest verdict is printed; a quiet run takes well under a millisecond.
#[test]
fn mutations_end_in_a_verdict() {
    let inputs = inputs();
    assert!(inputs.len() > 25, "{} inputs", inputs.len());
    let done = Arc::new(AtomicUsize::new(0));
    let counted = done.clone();
    let names: Vec<String> = inputs.iter().map(|(n, _)| n.clone()).collect();
    let worker = std::thread::spawn(move || {
        let desc = probe();
        let lf = lantern_field();
        let mut slowest = Duration::ZERO;
        let started = Instant::now();
        for n in 0..MUTATIONS * inputs.len() {
            let (name, bytes) = &inputs[n / MUTATIONS];
            let text = String::from_utf8_lossy(&mutate(bytes, n as u64)).into_owned();
            let desc = if n < MUTATIONS { &lf } else { &desc };
            let at = Instant::now();
            let v = exact_game_scene_text::check(desc, &[(name.clone(), text)]);
            slowest = slowest.max(at.elapsed());
            std::hint::black_box(v);
            counted.store(n + 1, Ordering::Relaxed);
        }
        (slowest, started.elapsed())
    });
    let mut last = (0, Instant::now());
    while !worker.is_finished() {
        std::thread::sleep(Duration::from_millis(20));
        let now = done.load(Ordering::Relaxed);
        if now != last.0 {
            last = (now, Instant::now());
        }
        assert!(
            last.1.elapsed() < HUNG_AFTER,
            "mutation {} of {} gives no verdict",
            last.0,
            names[last.0 / MUTATIONS]
        );
    }
    let (slowest, all) = match worker.join() {
        Ok(times) => times,
        Err(_) => panic!(
            "mutation {} of {} panics",
            done.load(Ordering::Relaxed),
            names[done.load(Ordering::Relaxed) / MUTATIONS]
        ),
    };
    println!(
        "{MUTATIONS} mutations of each of {} inputs: {all:?}, the slowest {slowest:?}",
        names.len()
    );
}
