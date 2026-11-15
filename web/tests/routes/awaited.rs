use super::{generate, json, Value};
pub fn observations() -> Vec<Value> {
    [generate::NOTES, generate::FIXTURE, generate::GATES].into_iter().map(|subject| {
        let dir = tempfile::tempdir().unwrap();
        let r = exact_static_web::build(&exact_static_web::Build {
            app: generate::root().join(subject), out: dir.path().join("site"),
            development: false, fragment: None,
        });
        json!({"check":format!("routes-publication/{subject}"),"exit":r.exit_code,"findings":r.findings})
    }).collect()
}
pub fn validate(rows: &[Value], results: &[Value]) -> Vec<String> {
    let mut failures = vec![];
    for r in results {
        let matches: Vec<_> = rows.iter().filter(|w| w["check"] == r["check"]).collect();
        let ds = r["findings"].as_array().unwrap();
        if matches.is_empty() {
            if r["exit"] != 0 { failures.push(format!("{}: unlisted refusal {ds:?}", r["check"])); }
        } else if matches.len() != 1 || r["exit"] == 0 || ds.len() != 1
            || ds[0]["id"] != matches[0]["id"] || ds[0]["message"] != matches[0]["reason"] {
            failures.push(format!("{}: awaited refusal changed or passed: {ds:?}", r["check"]));
        }
    }
    for w in rows {
        if !results.iter().any(|r| r["check"] == w["check"]) {
            failures.push(format!("{}: stale awaited check", w["check"]));
        }
    }
    failures
}
#[test]
fn seeded_routes_awaited_stale_missing_and_wrong_reason() {
    let rows: Vec<Value> = serde_json::from_str(include_str!("../routes-awaited.json")).unwrap();
    let results = observations();
    assert!(validate(&rows, &results).is_empty());
    for seed in ["stale", "missing", "wrong reason", "passing"] {
        let mut mutant = rows.clone(); let mut actual = results.clone();
        match seed {
            "stale" => mutant.push(json!({"check":"removed-check","id":"web.static-required","reason":"removed"})),
            "missing" => { mutant.remove(0); },
            "wrong reason" => mutant[0]["reason"] = json!("another refusal"),
            _ => { actual[0]["exit"] = json!(0); actual[0]["findings"] = json!([]); },
        }
        assert!(!validate(&mutant, &actual).is_empty(), "{seed}");
        println!("awaited seed refused: {seed}");
    }
}
