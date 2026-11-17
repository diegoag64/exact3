//! Additive line ceilings and the transitions that make union merges safe.
use std::collections::{BTreeMap, BTreeSet};

type Rows = BTreeMap<String, toml::Value>;

fn error(path: &str, reason: &str) -> String {
    format!("pieces.toml#piece[{path}]: {reason}")
}

fn rows(text: &str) -> Result<Rows, String> {
    let table: toml::Value = toml::from_str(text).map_err(|e: toml::de::Error| {
        let prefix = &text[..e.span().map_or(0, |s| s.start)];
        let path = prefix
            .rsplit("[[piece]]")
            .next()
            .unwrap_or(prefix)
            .lines()
            .chain(text[prefix.len()..].split("[[piece]]").next().unwrap().lines())
            .find_map(|l| {
                let (key, value) = l.split_once('=')?;
                (key.trim() == "path").then(|| value.trim().trim_matches(['\'', '"']))
            })
            .unwrap_or("unknown");
        error(path, &format!("{e}; repair the row before merging"))
    })?;
    let mut result = Rows::new();
    if let Some(value) = table.get("piece") {
        for row in value.as_array().ok_or_else(|| error("unknown", "use [[piece]] rows"))? {
            let path = row
                .get("path")
                .and_then(|p| p.as_str())
                .ok_or_else(|| error("unknown", "name the row's path"))?;
            ceiling(row)?;
            if result.insert(path.into(), row.clone()).is_some() {
                return Err(error(path, "duplicate row; keep one row per piece"));
            }
        }
    }
    Ok(result)
}

/// The effective ceiling; exception rows have none. Legacy scalar rows have no growths.
fn ceiling(row: &toml::Value) -> Result<Option<usize>, String> {
    let path = row.get("path").and_then(|p| p.as_str()).unwrap_or("unknown");
    let Some(base) = row.get("ceiling") else {
        return if row.get("grow").is_some() {
            Err(error(path, "grow needs a ceiling base"))
        } else {
            Ok(None)
        };
    };
    let mut total = i128::from(
        base.as_integer()
            .filter(|b| *b >= 0)
            .ok_or_else(|| error(path, "ceiling must be a nonnegative integer"))?,
    );
    let mut seen = BTreeSet::new();
    for (amount, reason) in growths(row)? {
        if !seen.insert((amount, reason.clone())) {
            return Err(error(path, "duplicate growth; give each change its own reason"));
        }
        total += i128::from(amount);
    }
    usize::try_from(total)
        .map(Some)
        .map_err(|_| error(path, "ceiling sum must fit a nonnegative line count"))
}

fn growths(row: &toml::Value) -> Result<Vec<(i64, String)>, String> {
    let path = row.get("path").and_then(|p| p.as_str()).unwrap_or("unknown");
    let bad = || error(path, "grow must be a list of [integer, nonempty reason] pairs");
    let Some(grow) = row.get("grow") else { return Ok(Vec::new()) };
    grow.as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|g| {
            let pair = g.as_array().filter(|p| p.len() == 2).ok_or_else(bad)?;
            let amount = pair[0].as_integer().ok_or_else(bad)?;
            let reason = pair[1].as_str().filter(|r| !r.trim().is_empty()).ok_or_else(bad)?;
            Ok((amount, reason.into()))
        })
        .collect()
}

/// Validate syntax and all sums, including rows not selected by a change.
pub fn validate(text: &str) -> Result<(), String> {
    rows(text).map(|_| ())
}

/// Effective sums keyed by piece path, shared with the source-line check.
pub fn ceilings(text: &str) -> Result<BTreeMap<String, usize>, String> {
    rows(text)?
        .into_iter()
        .filter_map(|(path, row)| match ceiling(&row) {
            Ok(Some(n)) => Some(Ok((path, n))),
            Ok(None) => None,
            Err(e) => Some(Err(e)),
        })
        .collect()
}

fn retained(old: &[(i64, String)], new: &[(i64, String)]) -> bool {
    let mut remaining = new.iter();
    old.iter().all(|entry| remaining.any(|candidate| candidate == entry))
}

/// Retain old growths in order, or fold an otherwise unchanged row to its exact sum.
pub fn transition(before: &str, after: &str) -> Result<(), String> {
    let (old, new) = (rows(before)?, rows(after)?);
    for (path, a) in &old {
        let Some(b) = new.get(path) else { continue };
        if a.get("ceiling").is_none() || b.get("ceiling").is_none() {
            continue;
        }
        let (ag, bg) = (growths(a)?, growths(b)?);
        if a.get("ceiling") == b.get("ceiling") && retained(&ag, &bg) {
            continue;
        }
        let mut folded = a.clone();
        folded["ceiling"] = toml::Value::Integer(
            ceiling(a)?
                .unwrap()
                .try_into()
                .map_err(|_| error(path, "folded base exceeds TOML integer range"))?,
        );
        folded.as_table_mut().unwrap().insert("grow".into(), toml::Value::Array(Vec::new()));
        if &folded != b {
            return Err(error(path, "retain existing growths in order without editing them; insert new entries anywhere; fold only an otherwise unchanged row to its sum with grow = []"));
        }
    }
    Ok(())
}

/// Concurrent edits retain old growths in order; a fold must meet no other edit.
pub(crate) fn concurrent(base: &str, main: &str, branch: &str) -> Result<(), String> {
    transition(base, main)?;
    transition(base, branch)?;
    let (base, main, branch) = (rows(base)?, rows(main)?, rows(branch)?);
    for (path, a) in base {
        let (Some(m), Some(b)) = (main.get(&path), branch.get(&path)) else { continue };
        if &a != m && &a != b {
            let (ag, mg, bg) = (growths(&a)?, growths(m)?, growths(b)?);
            if a.get("ceiling") != m.get("ceiling")
                || a.get("ceiling") != b.get("ceiling")
                || !retained(&ag, &mg)
                || !retained(&ag, &bg)
            {
                return Err(error(
                    &path,
                    "concurrent base change or fold; land a fold alone before appending growths",
                ));
            }
            if mg.iter().filter(|g| !ag.contains(g)).any(|g| bg.contains(g)) {
                return Err(error(
                    &path,
                    "concurrent growths share an entry; give each change a distinct reason",
                ));
            }
        }
    }
    Ok(())
}

/// A merged row must retain both parents' growths in order and their exact sum.
pub(crate) fn merged(base: &str, main: &str, branch: &str, output: &str) -> Result<(), String> {
    transition(main, output)?;
    transition(branch, output)?;
    let (base, main, branch, output) = (rows(base)?, rows(main)?, rows(branch)?, rows(output)?);
    for (path, a) in base {
        let (Some(m), Some(b)) = (main.get(&path), branch.get(&path)) else { continue };
        let Some(o) = output.get(&path) else {
            return Err(error(&path, "merged row is missing; retain both parents' growths"));
        };
        if let (Some(ac), Some(mc), Some(bc)) = (ceiling(&a)?, ceiling(m)?, ceiling(b)?) {
            let expected = mc as i128 + bc as i128 - ac as i128;
            if ceiling(o)?.map(|n| n as i128) != Some(expected) {
                return Err(error(
                    &path,
                    "merged sum loses or duplicates growth; retain both parents' entries",
                ));
            }
            let (ag, mg, bg) = (growths(&a)?, growths(m)?, growths(b)?);
            if a.get("ceiling") == m.get("ceiling")
                && a.get("ceiling") == b.get("ceiling")
                && retained(&ag, &mg)
                && retained(&ag, &bg)
            {
                let expected: BTreeSet<_> = mg.into_iter().chain(bg).collect();
                let actual: BTreeSet<_> = growths(o)?.into_iter().collect();
                if actual != expected {
                    return Err(error(
                        &path,
                        "merged row changes growth entries; retain exactly both parents' entries",
                    ));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "pieces_tests.rs"]
mod tests;
