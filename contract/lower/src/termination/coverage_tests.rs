use super::CODE_COLUMNS;
use serde_json::{json, Value};
use std::collections::BTreeSet;

fn check(format: &Value) -> Result<(), String> {
    let declared: BTreeSet<_> = std::iter::once(("header", &format["header"]))
        .chain(
            format["tables"]
                .as_array()
                .unwrap()
                .iter()
                .map(|table| (table["name"].as_str().unwrap(), &table["fields"])),
        )
        .flat_map(|(table, fields)| {
            fields
                .as_array()
                .unwrap()
                .iter()
                .filter(|field| field["codec"] == "code")
                .map(move |field| (table, field["name"].as_str().unwrap()))
        })
        .collect();
    let covered: BTreeSet<_> = CODE_COLUMNS
        .iter()
        .flat_map(|&(table, fields)| fields.iter().map(move |&field| (table, field)))
        .collect();
    let missing: Vec<_> = declared.difference(&covered).collect();
    let stale: Vec<_> = covered.difference(&declared).collect();
    if missing.is_empty() && stale.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "unclassified code columns {missing:?}, stale coverage columns {stale:?}"
        ))
    }
}

#[test]
fn code_columns_require_termination_coverage() {
    let mut format: Value =
        serde_json::from_str(include_str!("../../../../plan/tables/format.json")).unwrap();
    check(&format).unwrap();
    let table = format["tables"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|table| table["name"] == "timers")
        .unwrap();
    table["fields"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "unchecked_callback", "codec": "code"}));
    let refusal = check(&format).unwrap_err();
    assert_eq!(refusal, "unclassified code columns [(\"timers\", \"unchecked_callback\")], stale coverage columns []");
    println!("seed refused: {refusal}");
}
