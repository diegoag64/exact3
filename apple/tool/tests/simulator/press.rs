
fn shown_presses(row: &Value) -> Check {
    let expected = row["presses"].as_array().cloned().unwrap_or_default();
    let turns = row["turns"].as_array().ok_or("missing engine turns")?;
    let mut actual = vec![];
    for turn in turns {
        let event = &turn["cause"]["Event"];
        if event.get("Press").is_some() {
            return Err("press lacks the shown revision and generation".into());
        }
        if let Some(shown) = event.get("Shown") {
            if let Some(press) = shown["input"].get("Press") {
                let receipt = json!({"node":press["node"], "revision":shown["revision"], "generation":shown["generation"]});
                if shown["generation"].as_u64().is_none_or(|n| n == 0) {
                    return Err("shown press generation is zero; submit the generation held by the applier".into());
                }
                actual.push(receipt);
            }
        }
    }
    check(actual == expected, "shown press revision and generation differ from what the applier held")
}

#[test]
fn shown_press_seed_fails_only_the_identity_check() {
    let expected = vec![json!({"name":"quiet", "texts":{}, "url":"/", "objects":[], "backs":0})];
    let row = json!({"name":"quiet", "texts":{}, "url":"/", "objects":[],
        "checks":[], "accessibility":[], "expectedAccessibility":[],
        "presses":[{"revision":9,"generation":3,"node":7}],
        "turns":[{"cause":{"Event":{"Shown":{"revision":9,"generation":3,"input":{"Press":{"node":7}}}}}}],
        "refusal":"", "presenterFailure":""});
    let mut record = json!({"notes":[row]});
    assert!(compare(&record, &expected).is_ok());
    for (field, bad, message) in [
        ("generation", 0, "shown press generation is zero"),
        ("generation", 2, "shown press revision and generation differ"),
        ("revision", 8, "shown press revision and generation differ"),
    ] {
        let mut seed = record.clone();
        seed["notes"][0]["turns"][0]["cause"]["Event"]["Shown"][field] = json!(bad);
        let error = compare(&seed, &expected).unwrap_err();
        assert_eq!(error.lines().count(), 1, "seed must fail nowhere else: {error}");
        assert!(error.starts_with(message), "{error}");
    }
    record["notes"][0]["turns"][0]["cause"]["Event"] = json!({"Press":{"node":7}});
    assert_eq!(compare(&record, &expected).unwrap_err(), "press lacks the shown revision and generation");
}
