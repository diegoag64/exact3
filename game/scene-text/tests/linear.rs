//! Inputs of linear length that once cost the checker work in proportion to the
//! square of that length (LLP 1177.010 W10, LLP 1183.004 K15): a long reference,
//! a long type path, a chain whose every part closes a cycle, a long word under
//! many refusals, a listed type's long path, parts that each include the widest
//! part, and parts that each include every path of another. Each is generated at
//! two sizes eight times apart, its counts read against a law stated first; far
//! past its ceiling on a 256 KiB stack, its time printed; and each seed that
//! restores the quadratic step is refused by a count.

mod common;

use common::*;
use exact_game_core::authoring::{describe, Column, Form, Member, Node, Role, Sort, Tool};
use exact_game_core::data::fnv1a;
#[cfg(debug_assertions)]
use exact_game_scene_text::Seed;
use exact_game_scene_text::{
    Desc, Fault, Verdict, PATHS_HELD, REFERENCE_KEYS, ROWS_HELD, TYPE_PATH, TYPE_SEGMENTS, WORD,
};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

/// The law, stated before any run: at eight times the text, the tokens are
/// between 7.5 and 8.25 times their count at the smaller size, and every other
/// count at most 8.25 times. What is refused at a ceiling costs the same at
/// both sizes, so its count may stay flat.
const LOW: f64 = 7.5;
const HIGH: f64 = 8.25;
const SIZES: [usize; 2] = [1_250, 10_000];

/// The stack each far check runs on.
const STACK: usize = 256 * 1024;

/// `f`'s result on a 256 KiB stack, and how long it took; a failure if it gives
/// none within [`HUNG_AFTER`].
fn small<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> (T, Duration) {
    let (send, receive) = mpsc::channel();
    let worker = std::thread::Builder::new().stack_size(STACK);
    worker
        .spawn(move || {
            let started = Instant::now();
            let out = f();
            let _ = send.send((out, started.elapsed()));
        })
        .expect("a thread");
    let got = receive.recv_timeout(HUNG_AFTER);
    got.expect("a verdict before the watchdog")
}

/// The check of `text` against the probe on a 256 KiB stack, its time printed.
fn far(name: &str, text: String) -> Verdict {
    let bytes = text.len();
    let (v, took) = small(move || one(&probe(), "far.scene", &text));
    println!("{name}, {bytes} bytes: {took:?}");
    v
}

/// The counts a law reads: the checker's work, and the bytes of the report.
fn counts(v: &Verdict) -> [(&'static str, u64); 7] {
    let w = v.work;
    [
        ("tokens", w.tokens),
        ("values", w.values),
        ("probes", w.probes),
        ("nodes", w.nodes),
        ("near", w.near),
        ("joined", w.joined),
        ("report", v.report().len() as u64),
    ]
}

/// Each count of `load` at the two sizes, against the law.
fn law(by: By, name: &str, load: fn(usize) -> String) {
    let [small, large] = SIZES.map(|n| counts(&by.one(&probe(), "law.scene", &load(n))));
    for ((count, a), (_, b)) in small.into_iter().zip(large) {
        if a == 0 && b == 0 {
            continue;
        }
        let ratio = b as f64 / a.max(1) as f64;
        println!(
            "{name}: {count}: {a} at {}, {b} at {}: {ratio:.3}",
            SIZES[0], SIZES[1]
        );
        let low = if count == "tokens" { LOW } else { 0.0 };
        assert!(
            (low..=HIGH).contains(&ratio),
            "{name}: {count} grows {ratio:.2} times"
        );
    }
}

/// A reference of `n` keys.
fn reference(n: usize) -> String {
    let keys = vec!["a"; n].join("/");
    format!("scene s\n  entity k\n    Aim {{ at: @{keys} }}\n")
}

/// A component's type path of `n` segments.
fn type_path(n: usize) -> String {
    format!("scene s\n  entity\n    {}A\n", "a::".repeat(n - 1))
}

/// Scenes `s0` to `s{n}`, each including the next first, and each but `s0`
/// including `s0`: every part closes a cycle, at the bottom of the whole chain.
fn cycle(n: usize) -> String {
    let mut text = String::new();
    for k in 0..=n {
        text.push_str(&format!("scene s{k}\n"));
        if k < n {
            text.push_str(&format!("  use s{} a\n", k + 1));
        }
        if k > 0 {
            text.push_str("  use s0 b\n");
        }
    }
    text
}

/// A scene named by a word of `n` letters, and `n` lines each refused in it.
fn word(n: usize) -> String {
    format!("scene {}\n{}", "a".repeat(n), "  bogus\n".repeat(n))
}

/// `x`, making more than half the expansion ceiling through `n` includes, and
/// `n` parts each including it twice: each refused, naming its widest chain.
fn widest(n: usize) -> String {
    let q = (1 << 19) / n + 1;
    let mut text = format!("scene q\n{}scene x\n", "  entity\n".repeat(q));
    for i in 0..n {
        text.push_str(&format!("  use q u{i}\n"));
    }
    for i in 0..n {
        text.push_str(&format!("scene t{i}\n  use x a\n  use x b\n"));
    }
    text
}

/// Item 1: a reference past its ceiling of keys is refused at the key past it,
/// and the rest of it is read into nothing.
fn references_cost_in_proportion(by: By) {
    law(by, "a long reference", reference);
}

#[test]
fn a_long_reference_costs_in_proportion() {
    references_cost_in_proportion(PLAIN);
}

#[test]
fn a_reference_far_past_its_ceiling_is_refused() {
    let v = far("a reference of a million keys", reference(1_000_000));
    assert_eq!(ids(&v), ["K-ref"], "{}", v.report());
    let d = &v.diagnostics[0];
    assert_eq!(d.pos.col, 16 + 2 * REFERENCE_KEYS);
    assert!(d.fault.message.contains("33"), "{}", d.fault.message);
    let at = one(&probe(), "r.scene", &reference(REFERENCE_KEYS as usize));
    assert!(ids(&at).iter().all(|id| *id == "K-ref"), "{}", at.report());
    assert!(at.report().contains("no key `a"), "{}", at.report());
}

/// Item 1: a type path past its ceiling of segments is refused at the segment
/// past it.
fn type_paths_cost_in_proportion(by: By) {
    law(by, "a long type path", type_path);
}

#[test]
fn a_long_type_path_costs_in_proportion() {
    type_paths_cost_in_proportion(PLAIN);
}

#[test]
fn a_type_path_far_past_its_ceiling_is_refused() {
    let v = far("a type path of a million segments", type_path(1_000_000));
    assert_eq!(ids(&v), ["K-syntax"], "{}", v.report());
    assert_eq!(v.diagnostics[0].pos.col, 5 + 3 * TYPE_SEGMENTS);
    let at = one(&probe(), "t.scene", &type_path(TYPE_SEGMENTS as usize));
    assert_eq!(ids(&at), ["K-type-unknown"], "{}", at.report());
}

/// Item 1: a key's dotted segments have a ceiling, refused where the key stands:
/// an entity's key, a reference's key and a row's.
fn keys_have_a_ceiling_of_segments(by: By) {
    let key = |n: usize| vec!["a"; n].join(".");
    for (n, refused) in [(16, false), (17, true)] {
        let text = format!(
            "scene s\n  entity {k}\n  entity x\n    Aim {{ at: @{k} }}\ntable of Row\n  {k} {{ n: 1, tags: [] }}\n",
            k = key(n)
        );
        let v = by.one(&probe(), "k.scene", &text);
        match refused {
            false => assert_eq!(v.report(), ""),
            true => assert_eq!(ids(&v), ["K-syntax"; 3], "{}", v.report()),
        }
    }
}

#[test]
fn a_key_past_its_segments_is_refused() {
    keys_have_a_ceiling_of_segments(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r3_1_key_segments_unbounded_is_refused() {
    refuses(Seed::SegmentsUnbounded, keys_have_a_ceiling_of_segments);
}

/// Item 2: a cycle's chain is named from the walk's stack, its first four and
/// last three parts, a visit each.
fn cycles_cost_in_proportion(by: By) {
    law(by, "every part closing a cycle", cycle);
}

#[test]
fn a_chain_of_cycles_costs_in_proportion() {
    cycles_cost_in_proportion(PLAIN);
}

#[test]
fn a_chain_of_cycles_far_is_refused() {
    let n = 200_000;
    let v = far("every one of 200,000 parts closing a cycle", cycle(n));
    assert_eq!(v.diagnostics.len(), n + 1);
    assert!(ids(&v).iter().all(|id| *id == "K-use"));
    let last = &v.diagnostics.last().expect("a refusal").fault.message;
    let chain = format!("s0 > s1 > s2 > s3 > … > s{} > s{n} > s0", n - 1);
    assert!(last.ends_with(&chain), "{last}");
}

/// A word has a ceiling of length, so no refusal copies a long one for each line
/// it refuses.
fn words_cost_in_proportion(by: By) {
    law(by, "a long word over many refusals", word);
}

#[test]
fn a_long_word_costs_in_proportion() {
    words_cost_in_proportion(PLAIN);
}

#[test]
fn a_word_far_past_its_ceiling_is_refused() {
    let v = far("a word of a million letters", word(1_000_000));
    assert_eq!(ids(&v), ["K-syntax", "K-syntax"], "{}", v.report());
    assert!(v.diagnostics[0].fault.message.contains("256"));
}

/// The widest chain a refusal names is followed from each part's widest
/// include, found once when its count is.
fn widest_costs_in_proportion(by: By) {
    law(by, "parts each including the widest", widest);
}

#[test]
fn the_widest_chain_costs_in_proportion() {
    widest_costs_in_proportion(PLAIN);
}

#[test]
fn the_widest_chain_far_is_named() {
    let n = 100_000;
    let v = far("100,000 parts each including the widest", widest(n));
    assert_eq!(v.diagnostics.len(), n);
    let message = &v.diagnostics[0].fault.message;
    assert!(message.ends_with("t0 > x > q"), "{message}");
}

/// The bytes every part's paths hold, each its bytes and 32.
fn held(v: &Verdict) -> u64 {
    let paths = v.parts.iter().flat_map(|p| &p.paths);
    paths.map(|p| p.len() as u64 + 32).sum()
}

/// Held by each check that writes paths up to [`PATHS_HELD`] or rows up to
/// [`ROWS_HELD`], so no two hold that much at once.
static HEAVY: Mutex<()> = Mutex::new(());

/// Twenty doublings of a keyed entity, and `tops` scenes each including the
/// twentieth: 2^20 paths each.
fn doublings(tops: usize) -> String {
    let mut text = String::from("scene s0\n  entity x\n");
    for k in 1..=20 {
        text.push_str(&format!(
            "scene s{k}\n  use s{} a\n  use s{} b\n",
            k - 1,
            k - 1
        ));
    }
    for t in 0..tops {
        text.push_str(&format!("scene t{t}\n  use s20 t\n"));
    }
    text
}

/// What every part's paths hold is at most [`PATHS_HELD`]: twenty doublings of a
/// keyed entity hold under it and check; a part including them once more is
/// within it, and the next is refused by name before its paths are written.
fn paths_are_held_within_their_ceiling(by: By) {
    let _one = HEAVY.lock().unwrap_or_else(|e| e.into_inner());
    let v = by.one(&probe(), "d.scene", &doublings(0));
    assert!(held(&v) <= PATHS_HELD, "{} bytes", held(&v));
    assert_eq!(v.report(), "");
    let v = by.one(&probe(), "d.scene", &doublings(2));
    assert!(held(&v) <= PATHS_HELD, "{} bytes", held(&v));
    assert_eq!(ids(&v), ["K-use"], "{}", v.report());
    assert!(v.diagnostics[0].fault.at == "scene t1", "{}", v.report());
}

#[test]
fn paths_are_held_within_their_ceiling_plain() {
    paths_are_held_within_their_ceiling(PLAIN);
}

/// Ten thousand parts each including 2^20 paths, past the ceiling at the
/// second: what the check writes is bounded by the ceiling, not the text.
#[test]
fn paths_far_past_their_ceiling_are_refused() {
    let _one = HEAVY.lock().unwrap_or_else(|e| e.into_inner());
    let text = doublings(10_000);
    let (v, took) = small(move || one(&probe(), "far.scene", &text));
    println!("10,000 parts each including 2^20 paths: {took:?}");
    assert!(held(&v) <= PATHS_HELD, "{} bytes", held(&v));
    assert_eq!(v.diagnostics.len(), 9_999);
}

/// The probe's description with one more row type, an empty record, listed at
/// a path of `n` segments.
fn listed_at(n: usize) -> Vec<u8> {
    let mut d = describe::<ProbeGame, Listed>().expect("eligible");
    let names = vec!["R".to_string(), "R".to_string()];
    d.nodes
        .push(Node::Record(fnv1a(b"R"), names, Form::Named, Vec::new()));
    d.tools.push(Tool {
        role: Role::Row,
        node: d.nodes.len() as u32 - 1,
        path: format!("{}R", "a::".repeat(n - 1)),
    });
    d.export()
}

fn refused(read: Result<Desc, Fault>) -> Fault {
    read.err().expect("refused")
}

/// Item 3: a description whose listed path is past the ceiling of a type path's
/// segments is refused when read; one at the ceiling reads, and its endings are
/// found.
#[test]
fn a_listed_path_past_its_ceiling_is_refused() {
    let at = Desc::read(&listed_at(TYPE_SEGMENTS as usize)).expect("it reads");
    let ending = format!("{}R", "a::".repeat(3));
    let text = format!("table of {ending}\n  r {{}}\n");
    assert_eq!(one(&at, "l.scene", &text).report(), "");
    let past = refused(Desc::read(&listed_at(TYPE_SEGMENTS as usize + 1)));
    assert_eq!(past.id, "K-schema");
    assert!(past.message.contains("16"), "{}", past.message);
    let bytes = listed_at(100_000);
    let (fault, took) = small(move || refused(Desc::read(&bytes)));
    println!("a listed path of 100,000 segments: {took:?}");
    assert_eq!(fault.id, "K-schema");
}

/// The bytes of listed paths the index read for a description, plainly or with
/// a seed planted.
fn read_by(by: By, bytes: &[u8]) -> u64 {
    match by.0 {
        #[cfg(debug_assertions)]
        Some(seed) => Desc::read_seeded(bytes, seed).1,
        _ => Desc::read_counted(bytes).1,
    }
}

/// Item 3: a listed path is read once to its ceiling, and its endings indexed
/// as offsets into it: what the index reads of a path eight times longer is at
/// most [`HIGH`] times as much.
fn listed_paths_cost_in_proportion(by: By) {
    let [a, b] = SIZES.map(|n| read_by(by, &listed_at(n)));
    let ratio = b as f64 / a as f64;
    println!(
        "a listed path: bytes read: {a} at {}, {b} at {}: {ratio:.3}",
        SIZES[0], SIZES[1]
    );
    assert!(ratio <= HIGH, "the bytes read grow {ratio:.2} times");
}

#[test]
fn a_long_listed_path_costs_in_proportion() {
    listed_paths_cost_in_proportion(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r3_1_segments_unbounded_is_refused() {
    refuses(Seed::SegmentsUnbounded, references_cost_in_proportion);
    refuses(Seed::SegmentsUnbounded, type_paths_cost_in_proportion);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r3_2_chain_collected_is_refused() {
    refuses(Seed::ChainCollected, cycles_cost_in_proportion);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r3_3_endings_copied_is_refused() {
    refuses(Seed::EndingsCopied, listed_paths_cost_in_proportion);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r3_4_words_unbounded_is_refused() {
    refuses(Seed::WordsUnbounded, words_cost_in_proportion);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r3_4_widest_scanned_is_refused() {
    refuses(Seed::WidestScanned, widest_costs_in_proportion);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r3_4_paths_unbounded_is_refused() {
    refuses(Seed::PathsUnbounded, paths_are_held_within_their_ceiling);
}

/// A description holding a name longer than a word is refused when read, so no
/// refusal copies a longer one for each line it refuses; one at the ceiling reads.
fn description_names_have_a_ceiling(by: By) {
    for (n, reads) in [(WORD, true), (WORD + 1, false)] {
        let mut d = describe::<ProbeGame, Listed>().expect("eligible");
        let record = |n: &&mut Node| matches!(n, Node::Record(_, _, _, m) if !m.is_empty());
        let Some(Node::Record(_, _, _, members)) = d.nodes.iter_mut().find(record) else {
            panic!("a record")
        };
        members[0].name = "a".repeat(n);
        let read = match by.0 {
            #[cfg(debug_assertions)]
            Some(seed) => Desc::read_seeded(&d.export(), seed).0,
            _ => Desc::read(&d.export()),
        };
        match (read, reads) {
            (Ok(_), true) => {}
            (Err(fault), false) => assert!(fault.message.contains("256"), "{}", fault.message),
            (got, _) => panic!("{n} bytes: {:?}", got.err()),
        }
    }
}

#[test]
fn a_description_name_past_a_word_is_refused() {
    description_names_have_a_ceiling(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r3_4_long_names_read_is_refused() {
    refuses(Seed::LongNamesRead, description_names_have_a_ceiling);
}

/// A description's path is at most [`TYPE_PATH`] bytes and a name at most a
/// word, each refused naming its own ceiling: a list's module path at the
/// ceiling reads, and one byte past it is refused.
#[test]
fn a_description_path_past_its_ceiling_is_refused() {
    for (n, reads) in [(TYPE_PATH, true), (TYPE_PATH + 1, false)] {
        let mut d = describe::<ProbeGame, Listed>().expect("eligible");
        d.lists[0].path = "a".repeat(n);
        match (Desc::read(&d.export()), reads) {
            (Ok(_), true) => {}
            (Err(fault), false) => {
                let message = &fault.message;
                assert!(message.contains(&TYPE_PATH.to_string()), "{message}");
                assert!(!message.contains(&WORD.to_string()), "{message}");
            }
            (got, _) => panic!("{n} bytes: {:?}", got.err()),
        }
    }
}

/// The probe's description with one more component, `Pad`: a record of one
/// field of `n` bytes, defaulted to `n` zeros.
fn padded(n: usize) -> Desc {
    let mut d = describe::<ProbeGame, Listed>().expect("eligible");
    let at = d.nodes.len() as u32;
    d.nodes.push(Node::Leaf(1));
    d.nodes.push(Node::Array {
        item: at,
        n: n as u32,
    });
    let pad = Member {
        tag: 0,
        name: "pad".into(),
        node: at + 1,
        defaulted: true,
        default: vec![0; n],
        unit: String::new(),
    };
    let names = vec!["Pad".to_string(), "Pad".to_string()];
    d.nodes
        .push(Node::Record(fnv1a(b"Pad"), names, Form::Named, vec![pad]));
    d.columns.push(Column {
        id: fnv1a(b"Pad"),
        list: 0,
        name: "Pad".into(),
        short: "Pad".into(),
        sort: Sort::Saved,
        node: Some(at + 2),
    });
    Desc::read(&d.export()).expect("it reads")
}

/// A scene of `n` entities, each writing `Pad` with its field left out.
fn pads(n: usize) -> String {
    format!("scene s\n{}", "  entity\n    Pad\n".repeat(n))
}

/// The bytes every part's values hold: each component's and each row's.
fn rows_held(v: &Verdict) -> u64 {
    let parts = || v.parts.iter();
    let components = parts()
        .flat_map(|p| &p.entities)
        .flat_map(|e| &e.components);
    let rows = parts().flat_map(|p| &p.rows).map(|(_, c)| c);
    let bytes = components.map(|(_, c)| c).chain(rows);
    bytes.map(|c| c.bytes.len() as u64).sum()
}

/// `n` entities, each taking `n` bytes of default, checked against [`padded`]
/// on a 256 KiB stack: the verdict, and the bytes its values hold.
fn padding(by: By, n: usize) -> (Verdict, u64) {
    let (v, took) = small(move || by.one(&padded(n), "p.scene", &pads(n)));
    let held = rows_held(&v);
    println!("{n} entities each taking {n} bytes: {held} bytes held, {took:?}");
    (v, held)
}

/// The reviewer's family, its description and its text each of length `n`: at
/// 2,100 the scene checks and holds `n` squared bytes; at eight times that,
/// sixty-four times as many would pass [`ROWS_HELD`], so the entity that passes
/// it and each after it is refused by name, and what is held stays at the
/// ceiling, within one entity's bytes of it.
fn rows_are_held_within_their_ceiling(by: By) {
    let _one = HEAVY.lock().unwrap_or_else(|e| e.into_inner());
    let (small_n, large_n) = (2_100, 16_800);
    let (v, held) = padding(by, small_n);
    assert_eq!(v.report(), "");
    assert_eq!(held, (small_n * small_n) as u64);
    let (v, held) = padding(by, large_n);
    assert!(held <= ROWS_HELD, "{held} bytes held");
    assert!(held > ROWS_HELD - large_n as u64, "{held} bytes held");
    let past = large_n - (ROWS_HELD / large_n as u64) as usize;
    let refused = ids(&v);
    assert!(
        refused == vec!["K-capacity"; past],
        "{} refusals",
        refused.len()
    );
    let fault = &v.diagnostics[0].fault;
    assert!(fault.message.contains(&ROWS_HELD.to_string()), "{fault:?}");
    assert!(fault.message.contains(&held.to_string()), "{fault:?}");
    assert!(fault.at.ends_with("> Pad"), "{fault:?}");
}

#[test]
fn rows_are_held_within_their_ceiling_plain() {
    rows_are_held_within_their_ceiling(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r4_1_rows_unbounded_is_refused() {
    refuses(Seed::RowsUnbounded, rows_are_held_within_their_ceiling);
}

/// A scene whose values hold [`ROWS_HELD`] exactly checks; one entity more is
/// refused, alone.
#[test]
fn rows_at_their_ceiling_check() {
    let _one = HEAVY.lock().unwrap_or_else(|e| e.into_inner());
    let n = 1 << 14;
    let (v, held) = padding(PLAIN, n);
    assert_eq!(v.report(), "");
    assert_eq!(held, ROWS_HELD);
    let v = one(
        &padded(n),
        "p.scene",
        &format!("{}  entity\n    Pad\n", pads(n)),
    );
    assert_eq!(ids(&v), ["K-capacity"], "{}", v.report());
    assert_eq!(v.diagnostics[0].pos.line, 2 * n as u32 + 3);
}
