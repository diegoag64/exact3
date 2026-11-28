//! The rewrite's property checks over the crate's corpus of scene files: every
//! value node of every file has a span that holds exactly that node, and every
//! node a path names rewrites to exactly its span, through the checker.

use super::*;
use crate::parse::Item;
use exact_game_core::authoring::describe;
use exact_game_core::data::Seq;
use exact_game_core::{Data, Game, Input, Registration, World};

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Near {
    #[data(default)]
    pub x: f32,
    #[data(default)]
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub enum Mode {
    #[default]
    Soft,
    Hard {
        edge: u8,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Pair(pub f32, pub f32);

/// A row of every shape a look row writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Light {
    pub sun: f32,
    pub colour: [f32; 3],
    pub fog: f32,
    pub near: Near,
    pub far: Near,
    pub steps: Seq<u8, 4>,
    pub mode: Mode,
    #[data(default)]
    pub fill: f32,
    #[data(default, unit = "ticks")]
    pub fade: u32,
    #[data(default, unit = "srgb8")]
    pub tint: [u8; 3],
    #[data(default)]
    pub glow: Option<u8>,
    #[data(default)]
    pub at: Pair,
}

struct Lit;

impl Game for Lit {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Other {
    #[data(default)]
    pub value: f32,
}

exact_game_core::authored! { Listed { params: [], tables: [Light, Other], looks: [] } }

fn light() -> Desc {
    Desc::read(&describe::<Lit, Listed>().unwrap().export()).unwrap()
}

#[test]
fn panel_descriptions_round_trip() {
    let description = describe::<Lit, Listed>().unwrap();
    let mut integer = description.clone();
    for node in &mut integer.nodes {
        if let exact_game_core::authoring::Node::Record(_, names, _, members) = node {
            if names[0] == "Light" {
                let unsigned = members.iter().find(|m| m.name == "fade").unwrap().node;
                members.iter_mut().find(|m| m.name == "sun").unwrap().node = unsigned;
            }
        }
    }
    let mut removed = description.clone();
    for node in &mut removed.nodes {
        if let exact_game_core::authoring::Node::Record(_, names, _, members) = node {
            if names[0] == "Light" {
                members.retain(|m| m.name != "fill");
            }
        }
    }
    for (name, mut value) in [
        ("light", description),
        ("integer", integer),
        ("removed", removed),
    ] {
        if std::env::var_os("TUNE_LOOK_BLOCKS").is_some() {
            for tool in &mut value.tools {
                if tool.path.ends_with("Light") {
                    tool.role = exact_game_core::authoring::Role::Look;
                }
            }
        }
        let bytes = value.export();
        assert!(Desc::read(&bytes).is_ok());
        if let Ok(dir) = std::env::var("TUNE_DESCRIPTIONS") {
            std::fs::write(std::path::Path::new(&dir).join(name), bytes).unwrap();
        }
    }
}

fn lantern() -> Desc {
    use exact_game_lantern_field::{authored::Authored, LanternField};
    Desc::read(&describe::<LanternField, Authored>().unwrap().export()).unwrap()
}

const TESTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");

/// Every `.scene` file of the crate's tests and Lantern Field's content.
fn corpus() -> Vec<(String, String)> {
    let mut files = Vec::new();
    let dirs = [
        "refusals",
        "rewrite",
        "../../fixtures/lantern-field/content",
    ];
    for dir in dirs.map(|d| format!("{TESTS}/{d}")) {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "scene") {
                files.push((
                    path.display().to_string(),
                    std::fs::read_to_string(&path).unwrap(),
                ));
            }
        }
    }
    files.sort();
    files
}

/// A value as written, with no place or span: `skip` stands for itself.
fn norm(v: &Value, skip: (usize, usize), out: &mut String) {
    if v.span == skip {
        return out.push_str("<node>");
    }
    let many = |vs: &[Value], out: &mut String| {
        vs.iter()
            .for_each(|v| (norm(v, skip, out), out.push(',')).0)
    };
    match &v.v {
        V::Word(w) => out.push_str(&format!("w{w}")),
        V::Neg(w) => out.push_str(&format!("-{w}")),
        V::Str(s) => out.push_str(&format!("{s:?}")),
        V::Ref(r) => out.push_str(&format!("@{r:?}")),
        V::Param(p) => out.push_str(&format!("${p}")),
        V::Color(c) => out.push_str(&format!("#{c}")),
        V::Tuple(vs) => (out.push('('), many(vs, out), out.push(')')).0,
        V::List(vs) => (out.push('['), many(vs, out), out.push(']')).0,
        V::Record(fs) => {
            out.push('{');
            for (name, v) in fs {
                out.push_str(&name.text);
                out.push(':');
                norm(v, skip, out);
                out.push(',');
            }
            out.push('}');
        }
        V::Call(w, inner) => (out.push_str(w), norm(inner, skip, out)).0,
    }
}

fn parsed(text: &str, seeds: Seeds) -> Vec<crate::parse::Part> {
    let mut faults = Vec::new();
    parse(lex(text, &mut faults, seeds), &mut faults, seeds).0
}

/// Every value of an item, depth first.
/// Every value of an item, depth first, each with whether only a bracketed
/// value may stand in its place (an include's record).
fn item_values<'v>(item: &'v Item, out: &mut Vec<(&'v Value, bool)>) {
    match item {
        Item::Entity(e) => {
            out.extend(
                e.components
                    .iter()
                    .filter_map(|(_, v)| v.as_ref().map(|v| (v, false))),
            );
            e.children.iter().for_each(|c| item_values(c, out));
        }
        Item::Use(u) => out.extend(u.record.iter().map(|v| (v, true))),
    }
}

/// Every value written in a file's parts, at every depth, each with whether
/// it is a variant's payload, which only a bracketed value may replace.
fn values(parts: &[crate::parse::Part]) -> Vec<(&Value, bool)> {
    let mut written = Vec::new();
    for part in parts {
        part.items.iter().for_each(|i| item_values(i, &mut written));
        written.extend(part.rows.iter().map(|(_, v)| (v, false)));
    }
    let mut top = written;
    let mut all = Vec::new();
    while let Some((v, payload)) = top.pop() {
        all.push((v, payload));
        match &v.v {
            V::Tuple(vs) | V::List(vs) => top.extend(vs.iter().map(|v| (v, false))),
            V::Record(fs) => top.extend(fs.iter().map(|(_, v)| (v, false))),
            V::Call(_, inner) => top.push((inner, true)),
            _ => {}
        }
    }
    all
}

/// A file's tree as written, `skip` standing for itself.
fn tree(parts: &[crate::parse::Part], skip: (usize, usize)) -> String {
    let mut out = String::new();
    for part in parts {
        out.push_str(&format!(
            "{:?} {}\n",
            std::mem::discriminant(&part.kind),
            part.name.text
        ));
        let mut vs = Vec::new();
        part.items.iter().for_each(|i| item_values(i, &mut vs));
        for v in vs
            .into_iter()
            .map(|(v, _)| v)
            .chain(part.rows.iter().map(|(_, v)| v))
        {
            norm(v, skip, &mut out);
            out.push('\n');
        }
    }
    out
}

/// Other values a node may be rewritten with, which the checker decides.
const OTHERS: [&str; 16] = [
    "0",
    "1",
    "2.5",
    "-1",
    "true",
    "none",
    "some(1)",
    "Soft",
    "Hard { edge: 1 }",
    "#102030",
    "[1, 2]",
    "[0, 0, 0]",
    "{ x: 5 }",
    "7t",
    "\"s\"",
    "(3, 4)",
];

/// The span property over every file of the corpus: each node's bytes are one
/// value alone that reads as the node, and a node replaced by another value
/// parses to the same tree but for it. Gives the files and nodes read.
fn spans(seeds: Seeds) -> (usize, usize) {
    let (files, mut nodes) = (corpus(), 0);
    for (name, text) in &files {
        let parts = parsed(text, seeds);
        for (v, payload) in values(&parts) {
            nodes += 1;
            let own = &text[v.span.0..v.span.1];
            assert!(alone(own), "{name}: `{own}` at {:?} is not one value", v.at);
            let (mut a, mut b) = (String::new(), String::new());
            norm(v, (usize::MAX, 0), &mut a);
            let alone_parts = parsed(&format!("table of T\n  k {own}\n"), seeds);
            norm(&alone_parts[0].rows[0].1, (usize::MAX, 0), &mut b);
            assert_eq!(a, b, "{name}: `{own}` at {:?} reads as another value", v.at);
            for other in [&["0", "{ x: 5 }"][..], &["{ x: 5 }"]][payload as usize] {
                let next = format!("{}{other}{}", &text[..v.span.0], &text[v.span.1..]);
                let after = parsed(&next, seeds);
                let at = (v.span.0, v.span.0 + other.len());
                assert_eq!(
                    tree(&parts, v.span),
                    tree(&after, at),
                    "{name}: {other} at {:?}",
                    v.at
                );
            }
        }
    }
    (files.len(), nodes)
}

#[test]
fn every_node_of_the_corpus_spans_its_value() {
    let (files, nodes) = spans(Seeds::default());
    println!("span property: {files} files, {nodes} nodes");
    assert!(files >= 25 && nodes >= 250, "{files} files, {nodes} nodes");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_span_a_byte_short_is_refused() {
    let seeded = std::panic::catch_unwind(|| spans(Seeds(Some(Seed::SpanShort))));
    assert!(
        seeded.is_err(),
        "a span a byte short passes the span property"
    );
}

/// Every path to a value a row writes, with its node, outside variants' payloads.
fn paths<'v>(path: String, v: &'v Value, out: &mut Vec<(String, &'v Value)>) {
    match &v.v {
        V::Record(fs) => fs
            .iter()
            .for_each(|(f, inner)| paths(format!("{path}/{}", f.text), inner, out)),
        V::List(vs) | V::Tuple(vs) => vs
            .iter()
            .enumerate()
            .for_each(|(i, inner)| paths(format!("{path}/{i}"), inner, out)),
        _ => {}
    }
    out.push((path, v));
}

/// The rewrite property over every row of the corpus files that check: a node
/// rewritten with its own text gives the file byte for byte, and with another
/// value the checker accepts changes exactly its span and nothing of the tree
/// but that node. Gives the nodes and the rewrites accepted.
fn rewrites(seeds: Seeds) -> (usize, usize) {
    let (mut nodes, mut accepted) = (0, 0);
    let read = |p: &str| std::fs::read_to_string(format!("{TESTS}/{p}")).unwrap();
    let sets = [
        (
            light(),
            vec![("light.scene".to_string(), read("rewrite/light.scene"))],
        ),
        (
            lantern(),
            vec![(
                "field.scene".to_string(),
                read("../../fixtures/lantern-field/content/field.scene"),
            )],
        ),
    ];
    for (desc, files) in &sets {
        let text = &files[0].1;
        let parts = parsed(text, Seeds::default());
        let mut all = Vec::new();
        for part in &parts {
            let Kind::Table(ty) = &part.kind else {
                continue;
            };
            for (key, v) in &part.rows {
                paths(format!("{}/{}", ty.text, key.text), v, &mut all);
            }
        }
        for (path, v) in all {
            nodes += 1;
            let own = &text[v.span.0..v.span.1];
            let same = rewrite_with(desc, files, &path, own, seeds).unwrap();
            assert_eq!(
                (&same.text, same.was.as_deref()),
                (text, Some(own)),
                "{path}"
            );
            for other in OTHERS.iter().filter(|o| **o != own) {
                let Ok(next) = rewrite_with(desc, files, &path, other, seeds) else {
                    continue;
                };
                accepted += 1;
                let expect = format!("{}{other}{}", &text[..v.span.0], &text[v.span.1..]);
                assert_eq!(next.text, expect, "{path} as {other}");
                let at = (v.span.0, v.span.0 + other.len());
                assert_eq!(
                    tree(&parts, v.span),
                    tree(&parsed(&next.text, seeds), at),
                    "{path}"
                );
            }
        }
    }
    (nodes, accepted)
}

#[test]
fn every_row_node_rewrites_exactly_its_span() {
    let (nodes, accepted) = rewrites(Seeds::default());
    println!("rewrite property: {nodes} nodes, {accepted} other values accepted");
    assert!(
        nodes >= 50 && accepted >= 100,
        "{nodes} nodes, {accepted} rewrites"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rewrite_into_the_wrong_record_is_refused() {
    let seeded = std::panic::catch_unwind(|| rewrites(Seeds(Some(Seed::FieldAnywhere))));
    assert!(
        seeded.is_err(),
        "a field found anywhere in the row passes the rewrite property"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_off_by_one_span_is_refused_by_the_rewrite_property() {
    let seeded = std::panic::catch_unwind(|| rewrites(Seeds(Some(Seed::SpanShort))));
    assert!(
        seeded.is_err(),
        "a span a byte short passes the rewrite property"
    );
}

fn insertion(seeds: Seeds) {
    let desc = light();
    let text = std::fs::read_to_string(format!("{TESTS}/rewrite/light.scene")).unwrap();
    let files = vec![("light.scene".to_string(), text.clone())];
    for (path, value, after) in [
        ("Light/clear/fill", "0.5", "mode: Soft, fill: 0.5 }"),
        ("Light/dusk/near/y", "2", "near: {y: 2}"),
        ("Light/storm/far/y", "11", "far: { x: 9, y: 11, },"),
        ("Light/clear/glow", "some(1)", "mode: Soft, glow: some(1) }"),
        ("Light/storm/at", "(5, 6)", "glow: some(4), at: (5, 6),"),
    ] {
        let at = rewrite_with(&desc, &files, path, value, seeds).unwrap_or_else(|r| panic!("{r}"));
        let first = rewrite(&desc, &files, path, value).unwrap();
        assert!(at.text.contains(after), "{path}: {}", at.text);
        assert_eq!(at, first, "{path}");
        assert_eq!(&at.text[..at.span.0], &text[..at.span.0], "{path}");
        assert_eq!(
            &at.text[at.text.len() - (text.len() - at.span.1)..],
            &text[at.span.1..],
            "{path}"
        );
        assert_eq!(
            value_at(&[("light.scene".into(), at.text.clone())], path)
                .unwrap()
                .1
                .as_deref(),
            Some(value)
        );
    }
}

#[test]
fn a_field_left_out_of_a_written_record_is_inserted_with_its_separator() {
    insertion(Seeds::default());
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_insertion_without_its_separator_is_refused() {
    let seeded = std::panic::catch_unwind(|| insertion(Seeds(Some(Seed::InsertBare))));
    assert!(seeded.is_err(), "an insertion with no separator passes");
}

#[test]
fn what_has_no_characters_is_refused_by_its_reason() {
    let desc = light();
    let text = std::fs::read_to_string(format!("{TESTS}/rewrite/light.scene")).unwrap();
    let files = vec![("light.scene".to_string(), text.clone())];
    let why = |path: &str, value: &str| {
        rewrite(&desc, &files, path, value)
            .map(|_| ())
            .unwrap_err()
            .why
    };
    assert_eq!(why("Light/clear/at/0", "1"), Unwritable::LeftOut);
    assert_eq!(why("Light/clear/steps/2", "1"), Unwritable::Grows);
    assert_eq!(why("Light/storm/mode/edge", "1"), Unwritable::Variant);
    assert_eq!(why("Light/storm/glow/0", "1"), Unwritable::Variant);
    assert_eq!(why("Light/clear/sun/x", "1"), Unwritable::Step);
    assert_eq!(why("Light/clear/near/0", "1"), Unwritable::Step);
    assert_eq!(why("Light/noon/sun", "1"), Unwritable::Missing);
    assert_eq!(why("Dark/clear/sun", "1"), Unwritable::Missing);
    assert_eq!(why("Light", "1"), Unwritable::Path);
    assert_eq!(why("Light//sun", "1"), Unwritable::Path);
    for value in ["1, fog: 2", "1 // x", "1\n2", "{", "1 2", ""] {
        assert_eq!(
            why("Light/clear/sun", value),
            Unwritable::Value,
            "{value:?}"
        );
    }
    let d = rewrite(&desc, &files, "Light/clear/sun", "true")
        .unwrap_err()
        .refusals;
    assert_eq!(
        (d[0].fault.id, d[0].fault.at.as_str()),
        ("K-value-kind", "table of Light > clear > Light.sun")
    );
    let d = rewrite(&desc, &files, "Light/clear/sunn", "1")
        .unwrap_err()
        .refusals;
    assert_eq!(
        (d[0].fault.id, d[0].fault.nearest.as_deref()),
        ("K-field-unknown", Some("sun"))
    );
}

#[test]
fn paths_validate_before_lookup_and_indices_have_one_spelling() {
    let desc = light();
    let text = std::fs::read_to_string(format!("{TESTS}/rewrite/light.scene")).unwrap();
    let files = vec![("light.scene".to_string(), text)];
    assert_eq!(
        rewrite(&desc, &files, "Light/clear/colour/00", "2")
            .unwrap()
            .text,
        rewrite(&desc, &files, "Light/clear/colour/0", "2")
            .unwrap()
            .text
    );
    assert_eq!(
        canonical_path("Light/clear/colour/00").unwrap(),
        "Light/clear/colour/0"
    );
    for path in [
        "Light/clear/fill: 1, fade",
        "Light/clear/colour/+0",
        "Light/clear/colour/-1",
        "Light/clear/colour/0x0",
        "Light/clear/sun/",
        "Light/clear/../sun",
    ] {
        assert_eq!(
            rewrite(&desc, &files, path, "2s").unwrap_err().why,
            Unwritable::Path,
            "{path}"
        );
    }
}
