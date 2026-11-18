use super::super::*;
use std::collections::BTreeSet;

fn diagnostic(text: &str) -> String {
    let mut result = String::new();
    let mut parts = text.split("0x");
    result.push_str(parts.next().unwrap());
    for part in parts {
        result.push_str("0xADDRESS");
        result.push_str(part.trim_start_matches(|c: char| c.is_ascii_hexdigit()));
    }
    result
}
// An awaited observation is one refusal, never permission for a case to fail arbitrarily.
fn qualify_with(cases: &[Value], rows: &[Value], awaited: &[Value]) -> Vec<String> {
    let wanted: BTreeSet<_> = cases.iter().map(|c| c["name"].as_str().unwrap()).collect();
    let mut seen = BTreeSet::new();
    let mut failures = vec![];
    if wanted.len() != cases.len() {
        failures.push("submitted names are duplicated".into());
    }
    for row in rows {
        let Some(name) = row["name"].as_str() else {
            failures.push("result has no name".into());
            continue;
        };
        if !wanted.contains(name) {
            failures.push(format!("unexpected case {name}"));
        }
        if !seen.insert(name) {
            failures.push(format!("duplicate case {name}"));
        }
        let Some(errors) = row["failures"].as_array() else {
            failures.push(format!("{name}: missing observations"));
            continue;
        };
        let expected: Vec<_> = awaited.iter().filter(|e| e["case"] == name).collect();
        let mut used = BTreeSet::new();
        for error in errors {
            let found = expected.iter().enumerate().find(|(i, e)| {
                !used.contains(i)
                    && e["step"] == error["step"]
                    && e["observation"] == error["observation"]
                    && error["diagnostic"].as_str().is_some_and(|d| {
                        diagnostic(d) == diagnostic(e["diagnostic"].as_str().unwrap())
                    })
            });
            if let Some((i, _)) = found {
                used.insert(i);
            } else {
                failures.push(format!("{name}: unexpected {error}"));
            }
        }
        for (i, e) in expected.iter().enumerate() {
            if !used.contains(&i) {
                failures.push(format!("{name}: awaited observation no longer fails: {e}"));
            }
        }
    }
    for name in wanted.difference(&seen) {
        failures.push(format!("missing case {name}"));
    }
    failures
}
pub(crate) fn qualify(cases: &[Value], rows: &[Value]) -> Vec<String> {
    let table: toml::Value = toml::from_str(include_str!("../../../awaited.toml")).unwrap();
    let entries: Vec<Value> = table
        .get("failure")
        .and_then(toml::Value::as_array)
        .map(|a| a.iter().map(|v| serde_json::to_value(v).unwrap()).collect())
        .unwrap_or_default();
    qualify_with(cases, rows, &entries)
}
#[test]
fn expected_failure_cannot_hide_an_unrelated_failure_or_missing_case() {
    let cases = vec![json!({"name":"entry"})];
    let error = json!({"step":1,"observation":"accessibility","diagnostic":"names differ"});
    let awaited = vec![
        json!({"case":"entry","step":1,"observation":"accessibility","diagnostic":"names differ"}),
    ];
    let row = json!({"name":"entry","failures":[error]});
    assert!(qualify_with(&cases, std::slice::from_ref(&row), &awaited).is_empty());
    for rows in [
        vec![],
        vec![row.clone(), row.clone()],
        vec![json!({"name":"other","failures":[]})],
        vec![json!({"name":"entry","failures":[]})],
        vec![
            json!({"name":"entry","failures":[error,json!({"step":1,"observation":"hit","diagnostic":"wrong target"})]}),
        ],
    ] {
        assert!(
            !qualify_with(&cases, &rows, &awaited).is_empty(),
            "seed escaped: {rows:?}"
        );
    }
    let mut wrong = row.clone();
    wrong["failures"][0]["step"] = json!(2);
    assert!(!qualify_with(&cases, &[wrong], &awaited).is_empty());
    let mut wrong = row;
    wrong["failures"][0]["observation"] = json!("hit");
    assert!(!qualify_with(&cases, &[wrong], &awaited).is_empty());
}
