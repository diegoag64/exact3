//! Depth and expansion have ceilings (LLP 1183.004 K13): a value's nesting, an
//! entity's nesting and a chain of includes are refused past theirs before the
//! checker descends, and what a part makes with its includes expanded is counted
//! from its includes' counts and refused past its ceiling before it is expanded.
//! Each ceiling is generated at, one past and far past it, on a 256 KiB stack.

mod common;

use common::*;
use exact_game_core::authoring::describe;
use exact_game_core::{Game, Input, Registration, World};
#[cfg(debug_assertions)]
use exact_game_scene_text::Seed;
use exact_game_scene_text::{
    check, Desc, Verdict, ENTITY_NESTING, EXPANSION, INCLUDE_DEPTH, VALUE_NESTING,
};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A record one bracket deeper than any value may nest.
pub mod deeper {
    use crate::common::options;
    use exact_game_core::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    pub struct Deeper {
        pub v: options!(u8; o o o o o o o o o o o o o o o o o o o o o o o o o o o o o o o o),
    }
    components! { saved: [Deeper] }
}

struct DeeperGame;

impl Game for DeeperGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(deeper::list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn deep() -> Desc {
    probe()
}

/// The stack each check runs on: what a host's worker thread may give it.
const STACK: usize = 256 * 1024;

/// The verdict on `files`, checked against `desc` on a thread with a 256 KiB
/// stack, and how long the check took; a failure if it gives none within
/// [`HUNG_AFTER`].
fn on_small_stack(by: By, desc: fn() -> Desc, files: Vec<(String, String)>) -> (Verdict, Duration) {
    let (send, receive) = mpsc::channel();
    let worker = std::thread::Builder::new().stack_size(STACK);
    let handle = worker
        .spawn(move || {
            let desc = desc();
            let started = Instant::now();
            let v = match by.0 {
                #[cfg(debug_assertions)]
                Some(seed) => exact_game_scene_text::check_seeded(&desc, &files, seed),
                _ => check(&desc, &files),
            };
            let _ = send.send((v, started.elapsed()));
        })
        .expect("a thread");
    let got = receive
        .recv_timeout(HUNG_AFTER)
        .expect("the check gives a verdict");
    let _ = handle.join();
    got
}

fn file(text: String) -> Vec<(String, String)> {
    vec![("d.scene".to_string(), text)]
}

/// One refusal, `id`, whose message names `ceiling`; its line.
fn refused_once(v: &Verdict, id: &str, ceiling: u64) -> u32 {
    assert_eq!(ids(v), [id], "{}", v.report());
    let message = &v.diagnostics[0].fault.message;
    assert!(message.contains(&ceiling.to_string()), "{message}");
    v.diagnostics[0].pos.line
}

/// `Deep`'s value with `n` options written, inside `n + 1` brackets.
fn nested_value(n: usize) -> String {
    format!(
        "scene s\n  entity a\n    Deep {{ v: {}0{} }}\n",
        "some(".repeat(n),
        ")".repeat(n)
    )
}

/// Item 1: a value nests at most [`VALUE_NESTING`] brackets: at it, a value of a
/// shape that deep checks; one past, and a million brackets around `0`, are
/// refused where the bracket past the ceiling opens.
fn a_value_nests_within_its_ceiling(by: By) {
    let at = VALUE_NESTING as usize - 1;
    let (v, _) = on_small_stack(by, deep, file(nested_value(at)));
    assert_eq!(v.report(), "");
    let (v, _) = on_small_stack(by, deep, file(nested_value(at + 1)));
    refused_once(&v, "K-syntax", VALUE_NESTING.into());
    assert_eq!(v.diagnostics[0].pos.col, 19 + 5 * at as u32);
}

#[test]
fn a_value_far_past_its_ceiling_is_refused() {
    let million = 1_000_000;
    let text = format!(
        "scene s\n  entity a\n    Deep {{ v: {}0{} }}\n",
        "(".repeat(million),
        ")".repeat(million)
    );
    let (v, took) = on_small_stack(PLAIN, deep, file(text));
    refused_once(&v, "K-syntax", VALUE_NESTING.into());
    println!("a million brackets: {took:?}");
}

/// A description holding a shape deeper than a value may nest is refused.
#[test]
fn a_description_deeper_than_a_value_is_refused() {
    let d = describe::<DeeperGame, ()>().expect("no list");
    let refused = Desc::read(&d.export()).err().expect("refused");
    assert_eq!(refused.id, "K-schema");
    assert!(refused.message.contains("33 deep"), "{}", refused.message);
}

/// `n` entities, each under the one before.
fn nested_entities(n: usize) -> String {
    let mut text = String::from("scene s\n");
    for d in 1..=n {
        text.push_str(&"  ".repeat(d));
        text.push_str("entity\n");
    }
    text
}

/// Item 1: an entity nests at most [`ENTITY_NESTING`] deep; one deeper is refused
/// at its line, and its block passed over.
fn an_entity_nests_within_its_ceiling(by: By) {
    let at = ENTITY_NESTING as usize;
    let (v, _) = on_small_stack(by, probe, file(nested_entities(at)));
    assert_eq!(v.report(), "");
    assert_eq!(v.parts[0].entities.len(), at);
    let (v, _) = on_small_stack(by, probe, file(nested_entities(at + 2)));
    assert_eq!(
        refused_once(&v, "K-syntax", ENTITY_NESTING.into()),
        at as u32 + 2
    );
}

/// Entities nested 2,000 deep: four megabytes of indentation. A million would
/// be a terabyte, which no file a checker reads holds.
#[test]
fn an_entity_far_past_its_ceiling_is_refused() {
    let (v, took) = on_small_stack(PLAIN, probe, file(nested_entities(2_000)));
    refused_once(&v, "K-syntax", ENTITY_NESTING.into());
    println!("entities 2,000 deep: {took:?}");
}

/// Scenes `s0` to `s{n}`, `s0` with `entity` written as `zero`, each other
/// including the one before under each of `keys`.
fn chain(n: usize, zero: &str, keys: &[&str]) -> String {
    let mut text = format!("scene s0\n  {zero}\n");
    for k in 1..=n {
        let _ = std::fmt::Write::write_fmt(&mut text, format_args!("scene s{k}\n"));
        for key in keys {
            let _ = std::fmt::Write::write_fmt(&mut text, format_args!("  use s{} {key}\n", k - 1));
        }
    }
    text
}

/// Item 1: a chain of includes is at most [`INCLUDE_DEPTH`] long; the include
/// that passes it is refused, and no part including that one is refused again.
fn includes_nest_within_their_ceiling(by: By) {
    let at = INCLUDE_DEPTH as usize;
    let (v, _) = on_small_stack(by, probe, file(chain(at, "entity", &["a"])));
    assert_eq!(v.report(), "");
    let (v, _) = on_small_stack(by, probe, file(chain(at + 3, "entity", &["a"])));
    let line = refused_once(&v, "K-use", INCLUDE_DEPTH.into());
    assert_eq!(line, 2 * (at as u32 + 1) + 2);
}

/// A chain of a million includes: a million parts in 30 MB of text, walked on
/// the small stack.
#[test]
fn includes_far_past_their_ceiling_are_refused() {
    let (v, took) = on_small_stack(PLAIN, probe, file(chain(1_000_000, "entity", &["a"])));
    refused_once(&v, "K-use", INCLUDE_DEPTH.into());
    println!("a million includes: {took:?}");
}

/// Item 2: a part makes at most [`EXPANSION`] entities with its includes
/// expanded. Twenty doublings of one entity make it, and check; one entity more
/// is refused by name before it is expanded; and the sixty doublings the
/// reviewer wrote, 2^60, are refused at the twenty-first.
fn a_part_expands_within_its_ceiling(by: By) {
    let (v, _) = on_small_stack(by, probe, file(chain(20, "entity", &["a", "b"])));
    assert_eq!(v.report(), "");
    let past = chain(20, "entity", &["a", "b"]) + "scene s21\n  use s20 a\n  entity\n";
    let (v, _) = on_small_stack(by, probe, file(past));
    refused_once(&v, "K-use", EXPANSION);
    let message = &v.diagnostics[0].fault.message;
    assert!(message.contains(&format!("{}", EXPANSION + 1)), "{message}");
    assert!(
        message.contains("s21 > s20 > s19 > s18 > … > s2 > s1 > s0"),
        "{message}"
    );
}

#[test]
fn sixty_doublings_are_refused_in_time() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/reviewed/r2-2-sixty-doublings.scene"
    ))
    .expect("the reviewer's input");
    let (v, took) = on_small_stack(PLAIN, probe, file(text));
    assert_eq!(refused_once(&v, "K-use", EXPANSION), 63);
    println!("sixty doublings: {took:?}");
}

/// Item 2: ten doublings of a keyed entity make 1,024 entities, and every path
/// to one is present, each once.
#[test]
fn ten_doublings_are_every_path() {
    let v = one(&probe(), "d.scene", &chain(10, "entity x", &["a", "b"]));
    assert_eq!(v.report(), "");
    let top = v.parts.iter().find(|p| p.name == "s10").expect("s10");
    assert_eq!(top.paths.len(), 1024);
    let mut paths = top.paths.clone();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), 1024);
    for n in 0..1024u32 {
        let segments: Vec<&str> = (0..10)
            .rev()
            .map(|b| ["a", "b"][(n >> b & 1) as usize])
            .collect();
        let path = format!("{}/x", segments.join("/"));
        assert!(paths.binary_search(&path).is_ok(), "{path}");
    }
}

/// Item 2: two files that include each other are a cycle, refused once.
#[test]
fn two_files_that_include_each_other_are_a_cycle() {
    let files = [
        ("a.scene".to_string(), "scene a\n  use b x\n".to_string()),
        ("b.scene".to_string(), "scene b\n  use a y\n".to_string()),
    ];
    let v = check(&probe(), &files);
    assert_eq!(ids(&v), ["K-use"], "{}", v.report());
    assert!(
        v.diagnostics[0].fault.message.contains("a > b > a"),
        "{}",
        v.report()
    );
}

/// The bound on the cycle walk and expansion of ten doublings of one entity with
/// no key, stated before any run: each part's entities, and each include visited
/// twice (once by the cycle walk, once by expansion) and once each step a part
/// writes, at most 4 visits for each part and include.
fn cycles_are_found_visiting_each_part_once(by: By) {
    let v = by.one(&probe(), "d.scene", &chain(10, "entity", &["a", "b"]));
    assert_eq!(v.report(), "");
    let (parts, includes) = (11, 20);
    assert!(
        v.work.nodes <= 4 * (parts + includes),
        "{} visits",
        v.work.nodes
    );
}

#[test]
fn a_value_nests_within_its_ceiling_plain() {
    a_value_nests_within_its_ceiling(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_1_value_nesting_unchecked_is_refused() {
    refuses(
        Seed::ValueNestingUnchecked,
        a_value_nests_within_its_ceiling,
    );
}

#[test]
fn an_entity_nests_within_its_ceiling_plain() {
    an_entity_nests_within_its_ceiling(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_1_entity_nesting_unchecked_is_refused() {
    refuses(
        Seed::EntityNestingUnchecked,
        an_entity_nests_within_its_ceiling,
    );
}

#[test]
fn includes_nest_within_their_ceiling_plain() {
    includes_nest_within_their_ceiling(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_1_include_depth_unchecked_is_refused() {
    refuses(
        Seed::IncludeDepthUnchecked,
        includes_nest_within_their_ceiling,
    );
}

#[test]
fn a_part_expands_within_its_ceiling_plain() {
    a_part_expands_within_its_ceiling(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_2_expansion_unchecked_is_refused() {
    refuses(Seed::ExpansionUnchecked, a_part_expands_within_its_ceiling);
}

#[test]
fn cycles_are_found_visiting_each_part_once_plain() {
    cycles_are_found_visiting_each_part_once(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_2_cycles_by_path_is_refused() {
    refuses(Seed::CyclesByPath, cycles_are_found_visiting_each_part_once);
}
