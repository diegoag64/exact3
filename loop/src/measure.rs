//! Processor readings and byte-preserving row updates.
use crate::gate::build_command;
use crate::process::{command_output, shell, Output};
use crate::units::{Unit, Units};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

pub(crate) fn reading(
    unit: &Unit,
    mut execute: impl FnMut(&str, bool) -> Result<Output, String>,
) -> Result<Output, String> {
    let build = build_command(&unit.check);
    let check = (unit.check.as_str(), false, true);
    let mut cpu = 0;
    let mut elapsed = 0;
    for (step, building, last) in unit
        .prepare
        .as_deref()
        .map(|s| (s, s.split(" && ").any(|p| build_command(p).is_some()), false))
        .into_iter()
        .chain(build.as_deref().map(|s| (s, true, s == unit.check)))
        .chain((build.as_deref() != Some(&unit.check)).then_some(check))
    {
        let mut output = command_output(execute(step, building))?;
        elapsed += output.elapsed_ms;
        if !building {
            cpu += output.cpu_ms;
        }
        output.cpu_ms = cpu;
        output.elapsed_ms = elapsed;
        if !output.success || last {
            return Ok(output);
        }
    }
    unreachable!()
}

/// Five fresh readings; all checks must pass before any table is written.
pub fn measure(root: &Path, ids: &[String], check: bool) -> Result<serde_json::Value, String> {
    ids.first().ok_or("measure needs one or more complete row ids")?;
    let units = Units::load_for(root, None, true)?;
    crate::gate::deps_files(&units.build, crate::BUILD_FILES)?;
    let mut measurements = Vec::new();
    let mut failures = Vec::new();
    let mut files = BTreeMap::new();
    let mut done = std::collections::BTreeSet::new();
    for id in ids {
        let unit = units
            .units
            .iter()
            .find(|u| u.id == *id && !id.starts_with("default:"))
            .ok_or_else(|| format!("{id}: no declared row; use its file#table[index] id"))?;
        if !done.insert((&unit.prepare, &unit.check)) {
            continue;
        }
        let mut readings_ms = Vec::new();
        for _ in 0..5 {
            let deadline = Instant::now() + Duration::from_secs(1200);
            let output = reading(unit, |step, _| shell(root, step, deadline))?;
            readings_ms.push(output.cpu_ms);
            if !output.success {
                let log = crate::process::tail(&output.log, 2000);
                failures.push(format!("{}: unit-failed: {log}", unit.id));
            }
        }
        let measured_ms = *readings_ms.iter().max().unwrap();
        let budget_ms = measured_ms.saturating_mul(2).max(1).div_ceil(100) * 100;
        for row in units.units.iter().filter(|u| {
            u.prepare == unit.prepare && u.check == unit.check && !u.id.starts_with("default:")
        }) {
            let (file, at) = row.id.split_once('#').unwrap();
            let raw = std::fs::read_to_string(root.join(file)).map_err(|e| e.to_string())?;
            let doc = files
                .entry(file.to_string())
                .or_insert(raw.parse::<toml_edit::DocumentMut>().map_err(|e| e.to_string())?);
            let mut table = doc.as_item_mut();
            for part in at.split(['.', '[', ']']).filter(|p| !p.is_empty()) {
                table = match part.parse::<usize>() {
                    Ok(i) => table.get_mut(i),
                    Err(_) => table.get_mut(part),
                }
                .ok_or_else(|| format!("{}: row cannot be edited", row.id))?;
            }
            for (key, value) in [("measured_ms", measured_ms), ("budget_ms", budget_ms)] {
                let decor = table.get(key).and_then(|v| v.as_value()).map(|v| v.decor().clone());
                table[key] = toml_edit::value(value as i64);
                if let Some(decor) = decor {
                    *table[key].as_value_mut().unwrap().decor_mut() = decor;
                }
            }
            measurements.push(serde_json::json!({"unit": row.id, "readings_ms": readings_ms, "measured_ms": measured_ms, "budget_ms": budget_ms}));
        }
    }
    if failures.is_empty() && !check {
        for (file, raw) in &files {
            std::fs::write(root.join(file), raw.to_string()).map_err(|e| e.to_string())?;
        }
    }
    Ok(
        serde_json::json!({"passed": failures.is_empty(), "check": check, "measurements": measurements, "failures": failures}),
    )
}
