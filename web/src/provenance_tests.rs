//! A declaration's range runs from its first token through its last, its children included,
//! on one line or several; the development table and the compiler's map say the same.
use super::*;
use crate::{build, regressions_tests::fixture};

/// A one-line declaration, one over three lines, and one nested with a child of its own.
const SOURCE: &str = "component App\n  view\n    column testId=\"outer\"\n      text \"one\"\n      text \"three\"\n        testId=\"three\"\n        aria-label=\"Three lines\"\n      column\n        text \"inner\"\n";

/// Each element's path, and the source text its declaration covers.
const DECLARED: [(&str, &str); 5] = [
    ("/#0", "column testId=\"outer\"\n      text \"one\"\n      text \"three\"\n        testId=\"three\"\n        aria-label=\"Three lines\"\n      column\n        text \"inner\""),
    ("/#0/0", "text \"one\""),
    ("/#0/1", "text \"three\"\n        testId=\"three\"\n        aria-label=\"Three lines\""),
    ("/#0/2", "column\n        text \"inner\""),
    ("/#0/2/0", "text \"inner\""),
];

/// Every element whose place does not cover exactly its declaration, by path.
fn wrong(table: &Provenance) -> Vec<String> {
    let mut out = vec![];
    for (path, text) in DECLARED {
        let Some(at) = table.elements.get(path) else {
            out.push(format!("{path}: no place"));
            continue;
        };
        let covered = SOURCE.get(at.start..at.end).unwrap_or_default();
        if covered != text {
            out.push(format!("{path}: covers {covered:?}"));
        }
    }
    out
}

fn built() -> Provenance {
    let (_temp, request) = fixture(SOURCE);
    let result = build(&request);
    assert_eq!(
        result.verdict,
        exact_op::Verdict::Pass,
        "{:?}",
        result.findings
    );
    let bytes = std::fs::read(request.out.join("provenance.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
#[ignore = "hourly: a declaration covers its last token on one line and several"]
fn a_declaration_covers_its_last_token_on_one_line_and_several() {
    assert_eq!(wrong(&built()), Vec::<String>::new());
}

/// Seed: a range one token short, ending before the last attribute.
#[test]
fn seeded_a_range_one_token_short_is_refused() {
    let mut table = built();
    let at = table.elements.get_mut("/#0/1").unwrap();
    at.end = SOURCE.find("aria-label").unwrap() + "aria-label=".len();
    assert_eq!(wrong(&table).len(), 1, "{:?}", wrong(&table));
}

/// Seed: a multiline range that ends on its first line.
#[test]
fn seeded_a_multiline_range_ending_on_its_first_line_is_refused() {
    let mut table = built();
    let at = table.elements.get_mut("/#0/1").unwrap();
    at.end = SOURCE.find("text \"three\"").unwrap() + "text \"three\"".len();
    assert_eq!(wrong(&table).len(), 1, "{:?}", wrong(&table));
}
