use crate::{
    failure::check_failed,
    ledger::{self, Ledger},
    root, Failure, Result,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Compare Navigation's linked instruction section with the control reading.
#[doc(hidden)]
pub fn check_navigation_linked_text(map: &[u8], control: u64) -> Result<u64> {
    let size = linked_text_section(map, "__text")?;
    let growth = size.saturating_sub(control);
    if growth >= 100 {
        return Err(format!(
            "linked text {size} bytes exceeds the {control}-byte control by {growth}; require growth below 100 bytes"
        )
        .into());
    }
    Ok(size)
}

/// The two sections compared with Navigation's device control.
#[doc(hidden)]
pub fn navigation_linked_sections(map: &[u8]) -> Result<(u64, u64)> {
    Ok((
        linked_text_section(map, "__text")?,
        linked_text_section(map, "__unwind_info")?,
    ))
}

fn linked_text_section(map: &[u8], section: &str) -> Result<u64> {
    let mut lines = map.split(|byte| *byte == b'\n');
    if !lines.any(|line| line == b"# Sections:") {
        return Err("the linker emitted no section table".into());
    }
    let mut sizes = lines
        .skip_while(|line| line.starts_with(b"# Address\t"))
        .take_while(|line| !line.starts_with(b"# "))
        .filter_map(|line| {
            let mut fields = std::str::from_utf8(line).ok()?.split_whitespace();
            let (_, Some(size), Some("__TEXT"), Some(name), None) = (
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
                fields.next(),
            ) else {
                return None;
            };
            (name == section).then_some(size)
        });
    let size = sizes
        .next()
        .ok_or_else(|| format!("the linker emitted no __TEXT,{section} row"))?;
    if sizes.next().is_some() {
        return Err(format!("the linker emitted multiple __TEXT,{section} rows").into());
    }
    u64::from_str_radix(size.trim_start_matches("0x"), 16)
        .map_err(|_| format!("the linker emitted an invalid __TEXT,{section} size").into())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Size {
    executable_bytes: u64,
    bundle_bytes: u64,
    #[serde(default)]
    owed: Option<u64>,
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
    swift_lines: usize,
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
        if app == "notes" {
            return format!("write in apple/ledger.toml:\n{}\nnotes' total ceilings are the sums of this attribution; remove growth before recording it", ledger::table(app, measured));
        }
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

fn byte_debt(
    owed: Option<u64>,
    interim: bool,
    measured: u64,
) -> std::result::Result<Value, String> {
    if interim && owed.is_none() {
        return Err(
            "device.hello.owed is required while engine names an interim; restore the M0 ceiling"
                .into(),
        );
    }
    Ok(if let Some(owed) = owed {
        let debt = i128::from(measured) - i128::from(owed);
        eprintln!("hello interim byte debt: {measured} - {owed} = {debt} bytes");
        json!({"measured": measured, "owed": owed, "debt": debt})
    } else {
        Value::Null
    })
}

/// Totals and named code groups are ceilings; every byte remains attributed.
/// Shrinkage advice is returned as evidence, never as a finding.
pub fn check(evidence: &mut Value) -> Result<()> {
    check_against(evidence, &BTreeMap::new())
}

/// A current-main link map may supply attribution only after product identity has passed.
/// Total ceilings and complete measured attribution remain the recorded obligations.
pub fn check_against(evidence: &mut Value, main: &BTreeMap<String, Ledger>) -> Result<()> {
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
    let pieces: toml::Value = toml::from_str(
        &std::fs::read_to_string(root().join("pieces.toml")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let interim = pieces["piece"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["path"].as_str() == Some("engine") && p.get("interim").is_some());
    match byte_debt(
        limits.device.hello.owed,
        interim,
        evidence["hello"]["executable_bytes"]
            .as_u64()
            .ok_or("hello size missing")?,
    ) {
        Ok(debt) => evidence["byteDebt"] = debt,
        Err(error) => failures.push(error),
    }
    let mut products = vec![
        ("hello", limits.device.hello),
        ("reference", limits.device.reference),
    ];
    if evidence.get("notes").is_some() {
        let notes = ledgers
            .get("notes")
            .ok_or("apple/ledger.toml has no notes attribution; record it")?;
        products.push((
            "notes",
            Size {
                executable_bytes: ledger::executable_bytes(notes),
                bundle_bytes: notes.values().sum(),
                owed: None,
            },
        ));
    }
    for (name, size) in products {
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
        let sizes = check_size(
            name,
            &measured,
            main.get(name).unwrap_or(recorded),
            &actual,
            &size,
        );
        failures.extend(sizes.failures);
        advice.extend(sizes.advice);
    }
    let applier_files = vec![
        "Applier.swift",
        "Snapshot.swift",
        "Navigation.swift",
        "Style.swift",
        "Heading.swift",
        "Button.swift",
        "Control.swift",
        "Field.swift",
        "TextStyle.swift",
        "Typography.swift",
        "Dialogs.swift",
        "NativeAppearance.swift",
        "Snap.swift",
        "Href.swift",
        "Chrome.swift",
        "Viewport.swift",
        "NativeInput.swift",
        "ImageHost.swift",
    ];
    let swift_files: Vec<_> = applier_files
        .iter()
        .copied()
        .chain([
            "App.swift",
            "AppliedTree.swift",
            "Observation.swift",
            "Reference.swift",
            "ImageView.swift",
            "ImageLoader.swift",
            "Accessibility.swift",
            "TestIdentifiers.swift",
            "Reports.swift",
            "Wake.swift",
        ])
        .collect();
    for (name, files, limit) in [
        ("applier", applier_files, limits.applier_lines),
        ("Swift", swift_files, limits.swift_lines),
    ] {
        let lines: usize = files
            .iter()
            .map(|f| {
                std::fs::read_to_string(root().join("apple/swift").join(f))
                    .map(|s| s.lines().count())
            })
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
            .iter()
            .sum();
        if lines > limit {
            failures.push(format!(
                "{name} has {lines} lines, ceiling {limit}; reduce its source"
            ));
        }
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
#[path = "ratchets_tests.rs"]
mod tests;
