use serde_json::{json, Value};

pub fn warm_failures(stages: &[Value]) -> Vec<String> {
    let mut failures = Vec::new();
    if stages.iter().any(|s| s["name"] == "compile") {
        failures.push("warm open compiles".into());
    }
    for name in ["install", "launch", "first scene"] {
        if !stages.iter().any(|s| s["name"] == name) {
            failures.push(format!("missing {name}"));
        }
    }
    failures
}
#[test]
fn warm_stage_acceptance_refuses_a_compile_or_a_missing_effect() {
    let control: Vec<_> = [
        "bundle assembly",
        "simulator boot",
        "install",
        "launch",
        "first scene",
    ]
    .into_iter()
    .map(|name| json!({"name":name}))
    .collect();
    assert!(warm_failures(&control).is_empty());
    let mut compiled = control.clone();
    compiled.push(json!({"name":"compile"}));
    assert!(warm_failures(&compiled).contains(&"warm open compiles".into()));
    for name in ["install", "launch", "first scene"] {
        let seed: Vec<_> = control
            .iter()
            .filter(|s| s["name"] != name)
            .cloned()
            .collect();
        assert!(warm_failures(&seed).contains(&format!("missing {name}")));
    }
}
