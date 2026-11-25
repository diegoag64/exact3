//! Each refusal's sentence, word for word what a development build prints, is the sentence
//! its code and arguments make from the tables a delivery carries: the replay's
//! (`src/refusal.rs`), and the session's for a refusal of the core nested in one.
use super::*;
use crate::{cause, refusal};
use exact_game_core::data::refusal::{Argument, Fragment, Refusal};
use exact_game_core::data::DecodeError;
use exact_game_core::{Entity, LinkRule, LoadError, Player, Refused, SimError, Tick};

const TABLES: [&str; 2] = [
    include_str!("../src/refusal.rs"),
    include_str!("../../session/src/refusal.rs"),
];

/// A table's row for `code`: its arguments' names and its template, as the page build reads them.
fn row(code: &str) -> Option<(Vec<String>, String)> {
    let key = format!(" = \"{code}\": \"");
    let line = TABLES
        .iter()
        .flat_map(|t| t.lines())
        .find(|l| l.contains(&key))?;
    let (head, rest) = line.split_once(&key)?;
    let args = head[head.find('(')? + 1..head.rfind(')')?].trim();
    let names = args
        .split(',')
        .filter(|a| !a.trim().is_empty())
        .map(|a| a.split(':').next().unwrap().trim().to_owned())
        .collect();
    let template = rest.strip_suffix("\";")?;
    Some((names, template.replace("\\\"", "\"").replace("\\\\", "\\")))
}

/// The sentence a host makes of a refusal with the tables, or why it cannot.
fn render(refusal: &Refusal) -> Result<String, String> {
    let (names, template) = row(refusal.code).ok_or(format!("no row {}", refusal.code))?;
    if names.len() != refusal.arguments.len() {
        return Err(format!("{} takes {} arguments", refusal.code, names.len()));
    }
    let mut out = String::new();
    let mut rest = template.as_str();
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        if rest[at..].starts_with("{{") || rest[at..].starts_with("}}") {
            out.push_str(&rest[at..at + 1]);
            rest = &rest[at + 2..];
            continue;
        }
        let end = at + rest[at..].find('}').ok_or("open brace")?;
        let (name, spec) = rest[at + 1..end]
            .split_once(':')
            .unwrap_or((&rest[at + 1..end], ""));
        let i = names
            .iter()
            .position(|n| n == name)
            .ok_or(format!("no {name}"))?;
        out.push_str(&match (&refusal.arguments[i], spec) {
            (Argument::Unsigned(n), "") => n.to_string(),
            (Argument::Unsigned(n), "#x") => format!("{n:#x}"),
            (Argument::Unsigned(n), "#018x") => format!("{n:#018x}"),
            (Argument::Signed(n), "") => n.to_string(),
            (Argument::Text(s), "") => s.to_string(),
            (Argument::Owned(s), "") => s.clone(),
            (Argument::Text(s), "?") => format!("{s:?}"),
            (Argument::Owned(s), "?") => format!("{s:?}"),
            (Argument::Nested(inner), "") => render(inner)?,
            (argument, spec) => return Err(format!("{argument:?} as {spec:?}")),
        });
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// The development sentence is the table's for the same code and arguments.
fn agrees(error: &Error) -> bool {
    render(error.refusal()).is_ok_and(|s| s == error.to_string())
}

fn wrapped(fragment: Fragment) -> Error {
    refusal::load(fragment)
}

/// One sample of each kind, with the sentence a development build printed before refusals
/// were typed.
fn samples() -> Vec<(Error, &'static str)> {
    let dead = Entity {
        index: 3,
        generation: 1,
    };
    vec![
        (refusal::tick_order(), "tick records must be unique and ordered"),
        (
            refusal::future(9, 4),
            "tick 9 is in the future at 4; send a past or present frame",
        ),
        (
            refusal::unknown_part(600),
            "unknown required or misplaced part 600; use the matching reader",
        ),
        (
            refusal::shape_changed(0xab, "Ray".into()),
            "capsule input shape changes `Ray` (input 0x00000000000000ab); use the recorded build",
        ),
        (
            refusal::frame_conflict(refusal::frame_player(2).0, 7),
            "conflicting player 2 frame at tick 7; resend the original frame",
        ),
        (
            refusal::empty_frame(refusal::frame_messages().0),
            "empty messages frame; omit it until it contains admitted events",
        ),
        (
            refusal::malformed(cause::decode(DecodeError::End { at: 12 })),
            "the bytes end at offset 12, inside a value",
        ),
        (
            refusal::shapes_malformed(cause::decode(DecodeError::Invalid {
                at: 4,
                what: "a bool",
            })),
            "capsule input shapes do not decode (offset 4 does not hold a bool); use the recorded build",
        ),
        (
            wrapped(cause::load(LoadError::Version { saved: 2 })),
            "the save's format is version 2; this build reads 5",
        ),
        (
            wrapped(cause::load(LoadError::UnknownComponent { id: 0xab })),
            "the save holds component 0x00000000000000ab, which this game does not register; register its list, or migrate the save",
        ),
        (
            wrapped(cause::load(LoadError::Links {
                entity: dead,
                rule: LinkRule::Dead(dead),
            })),
            "the save's parent relation is broken at 3v1: it names 3v1, which is not alive; a save this engine wrote holds no such row",
        ),
        (
            refusal::registration(cause::sim(SimError::DuplicateList { name: "moths" })),
            "the list `moths` is registered twice",
        ),
        (
            refusal::frame_input(
                refusal::frame_arguments().0,
                5,
                cause::refused(Refused::Arguments(DecodeError::End { at: 1 })),
            ),
            "arguments at tick 5: an event of arguments does not decode as the game's `Args` (the bytes end at offset 1, inside a value): queue the bytes `data::encode` gives for a value of that type, or call `set_args`",
        ),
        (
            cause::call(Refused::InputBeforeNow {
                at: Tick(2),
                now: Tick(6),
            }),
            "an input for tick 2 cannot be admitted at tick 6: stamp it with a tick that has not run",
        ),
        (
            cause::call(Refused::PressLimit {
                player: Player(1),
                action: "jump".into(),
            }),
            "player 1 action `jump` exceeds 256 buffered actions; consume presses or bind fewer actions",
        ),
        (
            refusal::text_cause(cause::int("x".parse::<u8>().unwrap_err())),
            "invalid digit found in string",
        ),
        (
            refusal::text_cause(cause::utf8(String::from_utf8(vec![b'a', 0xc3]).unwrap_err().utf8_error())),
            "incomplete utf-8 byte sequence from index 1",
        ),
    ]
}

#[test]
fn each_kind_of_refusal_reads_as_before_and_as_its_table_makes_it() {
    for (error, before) in samples() {
        assert_eq!(error.to_string(), before);
        assert!(agrees(&error), "{}: {:?}", error, render(error.refusal()));
        assert!(error.code().starts_with("E09"), "{}", error.code());
    }
}

#[test]
fn refusals_through_the_reader_carry_their_codes() {
    let capsule = super::acceptance::quiet(4, None, false, 1).encode();
    let truncated = Capsule::decode(&capsule[..capsule.len() - 1]).unwrap_err();
    assert_eq!(truncated.code(), "E0901");
    assert!(agrees(&truncated), "{truncated}");
}

/// Each seed is a refusal its check must refuse: a nested refusal under another code, an
/// argument dropped, and a development sentence the table does not make.
#[test]
fn seeded_refusals_that_differ_from_their_tables_are_refused() {
    let good = cause::decode(DecodeError::End { at: 12 });
    let text = good.to_string();
    let code = Fragment::new(text.clone(), "E0121", good.data.arguments.clone());
    let dropped = Fragment::new(text.clone(), "E0120", vec![]);
    let sentence = Fragment::new(format!("refused: {text}"), "E0120", good.data.arguments);
    for seed in [code, dropped, sentence] {
        assert!(!agrees(&refusal::malformed(seed)));
    }
}

/// An integer refused for each kind the standard library names: empty, a bad digit, too
/// large, too small.
fn integers() -> Vec<std::num::ParseIntError> {
    vec![
        "".parse::<u8>().unwrap_err(),
        "zz".parse::<u8>().unwrap_err(),
        "300".parse::<u8>().unwrap_err(),
        "-300".parse::<i8>().unwrap_err(),
    ]
}

/// Stated before the run: each kind of integer refusal is a row of its own, with no
/// argument, so no sentence of the standard library's travels in one; each reads as the
/// standard library's sentence did, and as its table makes it.
fn typed(
    integers: &[std::num::ParseIntError],
    int: fn(std::num::ParseIntError) -> Fragment,
) -> bool {
    let fragments: Vec<_> = integers.iter().map(|e| int(e.clone())).collect();
    let codes: Vec<_> = fragments.iter().map(|f| f.data.code).collect();
    let distinct = codes
        .iter()
        .enumerate()
        .all(|(i, c)| !codes[..i].contains(c));
    distinct
        && fragments.iter().zip(integers).all(|(f, e)| {
            let error = refusal::text_cause(f.clone());
            f.data.arguments.is_empty() && error.to_string() == e.to_string() && agrees(&error)
        })
}

#[test]
fn each_kind_of_integer_refusal_is_a_row_of_its_own() {
    assert!(typed(&integers(), cause::int));
}

/// The seed: every kind under one row, its sentence an argument.
#[test]
fn seeded_integer_refusals_with_their_sentence_as_an_argument_are_refused() {
    fn seeded(e: std::num::ParseIntError) -> Fragment {
        let why: &'static str = String::leak(e.to_string());
        Fragment::new(why.to_owned(), "E0953", vec![why.into()])
    }
    assert!(!typed(&integers(), seeded));
}
