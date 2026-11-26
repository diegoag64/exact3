use super::*;
fn specimen(code: u64, resource: u64) -> (Ledger, Size) {
    (
        [("code".into(), code), ("resource:plan".into(), resource)].into(),
        Size {
            executable_bytes: code,
            bundle_bytes: code + resource,
            owed: None,
        },
    )
}

#[test]
fn either_total_over_its_ceiling_fails_and_prints_the_table() {
    let (recorded, ceiling) = specimen(1000, 1000);
    for (code, resource, field) in [
        (1001, 999, "executable_bytes"),
        (1000, 1001, "bundle_bytes"),
    ] {
        let (measured, actual) = specimen(code, resource);
        let result = check_size("hello", &measured, &recorded, &actual, &ceiling);
        assert!(result
            .failures
            .iter()
            .any(|f| f.contains(field) && f.contains("difference +1")));
        assert!(result
            .failures
            .last()
            .unwrap()
            .contains(&ledger::table("hello", &measured)));
        let group = if code > 1000 { "code" } else { "resource:plan" };
        assert!(result.failures.last().unwrap().contains(&format!(
            "hello {group}: recorded 1000, measured 1001, difference +1 bytes"
        )));
        assert!(result.advice.is_empty());
    }
}

#[test]
fn shrinkage_passes_with_advice_and_the_tables_to_write() {
    let (recorded, ceiling) = specimen(1000, 1000);
    let (measured, actual) = specimen(980, 1000);
    let result = check_size("hello", &measured, &recorded, &actual, &ceiling);
    assert!(result.failures.is_empty());
    // Executable is 2% smaller; bundle is exactly 1% smaller, so only one advice.
    assert_eq!(result.advice.len(), 2);
    assert!(result.advice[0].contains("device.hello.executable_bytes"));
    assert!(result.advice[0].contains("difference -20"));
    assert!(result.advice[1].contains(&ledger::table("hello", &measured)));
    assert!(
        result.advice[1].contains("[device.hello]\nexecutable_bytes = 980\nbundle_bytes = 1980")
    );
    let (measured, actual) = specimen(1000, 970);
    let result = check_size("hello", &measured, &recorded, &actual, &ceiling);
    assert!(result.failures.is_empty());
    assert!(result.advice[0].contains("device.hello.bundle_bytes"));
}

#[test]
fn small_shrinkage_or_equal_totals_pass_without_advice() {
    let (recorded, ceiling) = specimen(1000, 1000);
    for code in [990, 999, 1000] {
        let (measured, actual) = specimen(code, 1000);
        let result = check_size("hello", &measured, &recorded, &actual, &ceiling);
        assert!(result.failures.is_empty());
        assert!(result.advice.is_empty());
    }
}

#[test]
fn group_growth_failure_keeps_attribution_and_the_table() {
    let (recorded, ceiling) = specimen(1000, 1000);
    let (measured, actual) = specimen(1257, 743);
    let result = check_size("hello", &measured, &recorded, &actual, &ceiling);
    assert!(result.failures[0].contains("code: recorded 1000, measured 1257, difference +257"));
    assert!(result
        .failures
        .last()
        .unwrap()
        .contains(&ledger::table("hello", &measured)));
}

#[test]
fn a_proxy_far_above_earlier_readings_passes_and_remains_in_the_result() {
    let limits: Ratchets = toml::from_str(include_str!("../../ratchets.toml")).unwrap();
    let ledgers: BTreeMap<String, Ledger> =
        toml::from_str(include_str!("../../ledger.toml")).unwrap();
    // Seed a slow shared host through the same acceptance path as the simulator suite.
    let reading = json!({
        "hello": {"samplesMs": vec![10000.; 10], "medianMs": 10000., "spreadMs": 0.},
        "reference": {"samplesMs": vec![9000.; 10], "medianMs": 9000., "spreadMs": 0.},
        "difference": {"samplesMs": vec![1000.; 10], "medianMs": 1000., "spreadMs": 0.}
    });
    let mut evidence = json!({"launchProxy": reading});
    for (name, size) in [
        ("hello", limits.device.hello),
        ("reference", limits.device.reference),
    ] {
        let code = ledgers[name]["swift:ExactHello"];
        let measured: Ledger = [
            ("swift:ExactHello".into(), code),
            (ledger::UNOWNED.into(), size.executable_bytes - code),
            (
                "resource:fixture".into(),
                size.bundle_bytes - size.executable_bytes,
            ),
        ]
        .into();
        evidence[name] = json!({"executable_bytes": size.executable_bytes,
                "bundle_bytes": size.bundle_bytes, "ledger": measured});
    }
    check(&mut evidence).unwrap();
    assert_eq!(evidence["ratchets"]["pass"], true);
    let outcome = crate::qualification_outcome(evidence, vec![]);
    assert!(outcome.findings.is_empty());
    assert_eq!(outcome.result["launchProxy"], reading);
}

#[test]
fn named_code_ceilings_are_independent_of_the_aggregate_ceiling() {
    let recorded: Ledger = [("a".into(), 600), ("b".into(), 600)].into();
    let (_, ceiling) = specimen(1000, 0);
    for (a, b, failure) in [
        (500, 500, None),
        (601, 399, Some("code ceiling")),
        (500, 501, Some("executable_bytes")),
    ] {
        let measured: Ledger = [("a".into(), a), ("b".into(), b)].into();
        let (_, actual) = specimen(a + b, 0);
        let result = check_size("hello", &measured, &recorded, &actual, &ceiling);
        if let Some(message) = failure {
            assert!(
                result.failures.iter().any(|f| f.contains(message)),
                "{:?}",
                result.failures
            );
        } else {
            assert!(result.failures.is_empty(), "{:?}", result.failures);
        }
    }
}

#[test]
fn interim_hello_records_its_owed_ceiling() {
    let value: toml::Value = toml::from_str(include_str!("../../ratchets.toml")).unwrap();
    assert_eq!(
        value["device"]["hello"]
            .get("owed")
            .and_then(toml::Value::as_integer),
        Some(3781968)
    );
}

#[test]
fn removing_owed_seed_is_refused_while_engine_is_interim() {
    let path = root().join("apple/ratchets.toml");
    let text = std::fs::read_to_string(path).unwrap();
    let stripped = text
        .lines()
        .filter(|l| !l.starts_with("owed ="))
        .collect::<Vec<_>>()
        .join("\n");
    let limits: Ratchets = toml::from_str(&stripped).unwrap();
    assert!(byte_debt(limits.device.hello.owed, true, 4118864)
        .unwrap_err()
        .contains("restore the M0 ceiling"));
    assert_eq!(
        byte_debt(Some(3781968), true, 4118864).unwrap()["debt"],
        336896
    );
}

#[test]
fn current_main_attribution_is_used_and_still_refuses_group_growth() {
    let limits: Ratchets = toml::from_str(include_str!("../../ratchets.toml")).unwrap();
    let recorded: BTreeMap<String, Ledger> =
        toml::from_str(include_str!("../../ledger.toml")).unwrap();
    let mut evidence = json!({});
    for (name, size) in [
        ("hello", limits.device.hello),
        ("reference", limits.device.reference),
    ] {
        let mut ledger = recorded[name].clone();
        let code = ledger::executable_bytes(&ledger) - ledger[ledger::UNOWNED];
        ledger.insert(ledger::UNOWNED.into(), size.executable_bytes - code);
        ledger.retain(|key, _| !key.starts_with("resource:"));
        ledger.insert(
            "resource:fixture".into(),
            size.bundle_bytes - size.executable_bytes,
        );
        evidence[name] = json!({"executable_bytes":size.executable_bytes,"bundle_bytes":size.bundle_bytes,"ledger":ledger});
    }
    let mut main: Ledger = serde_json::from_value(evidence["hello"]["ledger"].clone()).unwrap();
    let group = "rust:exact_num";
    *main.get_mut(group).unwrap() += 1;
    *main.get_mut(ledger::UNOWNED).unwrap() -= 1;
    evidence["hello"]["ledger"][group] = main[group].into();
    evidence["hello"]["ledger"][ledger::UNOWNED] = main[ledger::UNOWNED].into();
    assert!(check(&mut evidence.clone())
        .unwrap_err()
        .to_string()
        .contains(group));
    let main = [("hello".into(), main)].into();
    check_against(&mut evidence, &main).unwrap();
    let value = evidence["hello"]["ledger"][group].as_u64().unwrap();
    evidence["hello"]["ledger"][group] = (value + 1).into();
    let residual = evidence["hello"]["ledger"][ledger::UNOWNED]
        .as_u64()
        .unwrap();
    evidence["hello"]["ledger"][ledger::UNOWNED] = (residual - 1).into();
    let refusal = check_against(&mut evidence, &main).unwrap_err().to_string();
    assert!(
        refusal.contains(group) && refusal.contains("difference +1"),
        "{refusal}"
    );
}
