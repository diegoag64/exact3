//! Reading a control family with one block rule left out of every block
//! frame: a seed that deletes the rule (LLP 1177.010 W1). Only a development
//! build can leave a rule out.
use super::inline::harness;
#[cfg(debug_assertions)]
use crate::geometry::Comparison;
use crate::{
    captures::{data_path, document_digest, parse_frames},
    document::Node,
    engine::{read_for, Reading},
    geometry::Frames,
};

/// The capture's frames for one control of a family, and the engine's.
pub(super) fn frames(family: &str, cases: &[(String, Node)], node: &Node) -> (Frames, Frames) {
    let capture = std::fs::read_to_string(data_path(&format!("controls-{family}.tsv"))).unwrap();
    let (_, row) = cases
        .iter()
        .zip(capture.lines())
        .find(|((_, case), _)| case == node)
        .unwrap();
    let mut fields = row.split('\t').skip(1);
    assert_eq!(fields.next().unwrap(), document_digest(harness(), node));
    let expected = parse_frames(0, fields).unwrap();
    let Reading::Frames(actual) = read_for(harness(), node).unwrap() else {
        panic!("no frames");
    };
    (expected, actual)
}

/// The engine's frames for a control with the rule left out.
#[cfg(debug_assertions)]
pub(super) fn frames_omitting(node: &Node, rule: exact_layout_block::BlockRule) -> Frames {
    let seeds = crate::engine::Seeds {
        omitted: Some(rule),
        ..Default::default()
    };
    match crate::engine::read_seeded_for(harness(), node, seeds).unwrap() {
        Reading::Frames(frames) => frames,
        _ => panic!("no frames"),
    }
}

/// The controls of a family that differ from their capture with the rule
/// left out, each with its first difference. A control the engine does not
/// read as frames with the rule left out is no witness: it fails the seed.
#[cfg(debug_assertions)]
pub(super) fn omitting(
    family: &str,
    cases: &[(String, Node)],
    rule: exact_layout_block::BlockRule,
) -> Vec<(String, Comparison)> {
    let capture = std::fs::read_to_string(data_path(&format!("controls-{family}.tsv"))).unwrap();
    assert_eq!(capture.lines().count(), cases.len());
    let mut turned = Vec::new();
    for ((name, node), row) in cases.iter().zip(capture.lines()) {
        let mut fields = row.split('\t');
        assert_eq!(fields.next().unwrap(), name);
        assert_eq!(fields.next().unwrap(), document_digest(harness(), node));
        let expected = parse_frames(0, fields).unwrap();
        let seeds = crate::engine::Seeds {
            omitted: Some(rule),
            ..Default::default()
        };
        let result = match crate::engine::read_seeded_for(harness(), node, seeds) {
            Ok(Reading::Frames(actual)) => crate::geometry::compare_all(&expected, &actual),
            other => panic!("{name} is not read as frames with {rule:?} left out: {other:?}"),
        };
        if result.unpublished > 0 || result.difference.is_some() {
            turned.push((name.clone(), result));
        }
    }
    turned
}

/// Asserts that a named control turned, first differing at the box and field.
#[cfg(debug_assertions)]
pub(super) fn turns(turned: &[(String, Comparison)], name: &str, node: usize, edge: &str) {
    let (_, result) = turned
        .iter()
        .find(|(case, _)| case == name)
        .unwrap_or_else(|| panic!("{name} did not turn"));
    let difference = result.difference.as_ref().unwrap();
    assert_eq!((difference.node, difference.edge), (node, edge), "{name}");
}

/// Asserts that a seed turns exactly the controls kept in the tree for it,
/// each by the differing edge kept with its name: a row a control that
/// matches its capture with every rule applied and differs with the rule
/// left out, holding the first differing box, its field, the browser's
/// value and the seeded one. A control the rule's absence leaves
/// unpublished, or unread, fails the seed; so does a seed that turns none.
#[cfg(debug_assertions)]
pub(super) fn turns_exactly(
    family: &str,
    cases: &[(String, Node)],
    rule: exact_layout_block::BlockRule,
    file: &str,
) {
    let differing: std::collections::HashSet<String> =
        super::inline::compare(family, cases, |_| {})
            .into_iter()
            .map(|(name, _)| name)
            .collect();
    let mut rows = String::new();
    for (name, result) in omitting(family, cases, rule) {
        if differing.contains(&name) {
            continue;
        }
        assert_eq!(
            result.unpublished, 0,
            "{name} is left unpublished with {rule:?} left out"
        );
        let difference = result.difference.unwrap();
        rows.push_str(&format!("{family}\t{name}\t{difference}\n"));
    }
    assert!(!rows.is_empty(), "{rule:?} turns no control of {family}");
    println!(
        "{rule:?} turns {} controls of {family}",
        rows.lines().count()
    );
    super::inline::matches_kept(&format!("block-seeds/{file}.tsv"), &rows);
}
