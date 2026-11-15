use crate::{
    failure::check_failed,
    ledger::{self, Ledger},
    root, Failure, Result,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Size {
    executable_bytes: u64,
    bundle_bytes: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair<T> {
    hello: T,
    reference: T,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ratchets {
    device: Pair<Size>,
    applier_lines: usize,
}

#[derive(Default)]
struct SizeCheck {
    failures: Vec<String>,
    advice: Vec<String>,
}

fn check_size(
    app: &str,
    measured: &Ledger,
    recorded: &Ledger,
    actual: &Size,
    ceiling: &Size,
) -> SizeCheck {
    let mut result = SizeCheck {
        failures: ledger::check(
            app,
            measured,
            recorded,
            actual.executable_bytes,
            actual.bundle_bytes,
        ),
        ..SizeCheck::default()
    };
    for (field, now, limit) in [
        (
            "executable_bytes",
            actual.executable_bytes,
            ceiling.executable_bytes,
        ),
        ("bundle_bytes", actual.bundle_bytes, ceiling.bundle_bytes),
    ] {
        if now > limit {
            result.failures.push(format!(
                "device.{app}.{field}: recorded {limit}, measured {now}, difference +{} bytes exceeds its ceiling; remove bytes",
                now - limit
            ));
        } else if u128::from(limit - now) * 100 > u128::from(limit) {
            result.advice.push(format!(
                "device.{app}.{field}: recorded {limit}, measured {now}, difference -{} bytes is more than 1% under its ceiling; consider lowering the ceiling",
                limit - now
            ));
        }
    }
    let table = || {
        format!(
        "write in apple/ledger.toml:\n{}\nwrite in apple/ratchets.toml:\n[device.{app}]\nexecutable_bytes = {}\nbundle_bytes = {}",
        ledger::table(app, measured), actual.executable_bytes, actual.bundle_bytes
    )
    };
    if !result.failures.is_empty() {
        let growth: Vec<_> = measured
            .iter()
            .filter_map(|(group, &now)| {
                let &was = recorded.get(group)?;
                (now > was).then(|| {
                    format!(
                        "{app} {group}: recorded {was}, measured {now}, difference +{} bytes",
                        now - was
                    )
                })
            })
            .collect();
        result.failures.push(format!(
            "{}\nattribute the change, then {}",
            growth.join("\n"),
            table()
        ));
    }
    if !result.advice.is_empty() {
        result.advice.push(table());
    }
    result
}

/// Totals are ceilings; groups allow small growth while preserving exact attribution.
/// Shrinkage advice is returned as evidence, never as a finding.
pub fn check(evidence: &mut Value) -> Result<()> {
    let text = std::fs::read_to_string(root().join("apple/ratchets.toml"))
        .map_err(|e| format!("read ratchets: {e}"))?;
    let limits: Ratchets = toml::from_str(&text).map_err(|e| format!("parse ratchets: {e}"))?;
    let ledgers: BTreeMap<String, Ledger> = toml::from_str(
        &std::fs::read_to_string(root().join("apple/ledger.toml"))
            .map_err(|e| format!("read ledger: {e}"))?,
    )
    .map_err(|e| format!("parse ledger: {e}"))?;
    let mut failures = Vec::new();
    let mut advice = Vec::new();
    for (name, size) in [
        ("hello", limits.device.hello),
        ("reference", limits.device.reference),
    ] {
        let actual: Size = serde_json::from_value(json!({
            "executable_bytes": evidence[name]["executable_bytes"],
            "bundle_bytes": evidence[name]["bundle_bytes"],
        }))
        .map_err(|e| format!("{name}'s measured sizes are missing: {e}"))?;
        let measured: Ledger = serde_json::from_value(evidence[name]["ledger"].clone())
            .map_err(|e| format!("{name}.ledger is missing: {e}"))?;
        let recorded = ledgers.get(name).ok_or_else(|| {
            format!("apple/ledger.toml has no {name} table; record its attribution")
        })?;
        let sizes = check_size(name, &measured, recorded, &actual, &size);
        failures.extend(sizes.failures);
        advice.extend(sizes.advice);
    }
    let lines = include_str!("../../swift/Applier.swift").lines().count();
    if lines > limits.applier_lines || lines >= 500 {
        failures.push(format!(
            "applier has {lines} lines, ceiling {}; reduce the applier",
            limits.applier_lines
        ));
    }
    evidence["ratchets"] = json!({"pass": failures.is_empty(), "advice": advice});
    if failures.is_empty() {
        Ok(())
    } else {
        let rerun = [
            "cargo",
            "test",
            "-p",
            "exact-apple-tool",
            "--test",
            "ratchets",
            "--",
            "--ignored",
        ];
        Err(Failure::Findings(
            failures.iter().map(|f| check_failed(f, &rerun)).collect(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn specimen(code: u64, resource: u64) -> (Ledger, Size) {
        (
            [("code".into(), code), ("resource:plan".into(), resource)].into(),
            Size {
                executable_bytes: code,
                bundle_bytes: code + resource,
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
            assert_eq!(result.failures.len(), 2);
            assert!(result.failures[0].contains(field));
            assert!(result.failures[0].contains("difference +1"));
            assert!(result.failures[1].contains(&ledger::table("hello", &measured)));
            let group = if code > 1000 { "code" } else { "resource:plan" };
            assert!(result.failures[1].contains(&format!(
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
        assert!(result.advice[1]
            .contains("[device.hello]\nexecutable_bytes = 980\nbundle_bytes = 1980"));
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
            evidence[name] = json!({"executable_bytes": size.executable_bytes,
                "bundle_bytes": size.bundle_bytes, "ledger": ledgers[name]});
        }
        check(&mut evidence).unwrap();
        assert_eq!(evidence["ratchets"]["pass"], true);
        let outcome = crate::qualification_outcome(evidence, vec![]);
        assert!(outcome.findings.is_empty());
        assert_eq!(outcome.result["launchProxy"], reading);
    }

    #[test]
    fn the_recorded_ledger_sums_to_the_recorded_sizes() {
        let text = std::fs::read_to_string(root().join("apple/ratchets.toml")).unwrap();
        let limits: Ratchets = toml::from_str(&text).unwrap();
        let ledgers: std::collections::BTreeMap<String, Ledger> =
            toml::from_str(&std::fs::read_to_string(root().join("apple/ledger.toml")).unwrap())
                .unwrap();
        for (name, size) in [
            ("hello", &limits.device.hello),
            ("reference", &limits.device.reference),
        ] {
            let recorded = &ledgers[name];
            assert_eq!(ledger::executable_bytes(recorded), size.executable_bytes);
            assert_eq!(recorded.values().sum::<u64>(), size.bundle_bytes);
        }
    }
}
