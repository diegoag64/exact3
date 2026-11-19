//! Additive ceilings and the transitions that make union merges safe.
use std::collections::{BTreeMap, BTreeSet};
use toml::{Table, Value};

type Growth = (i64, String);
pub(crate) type Rows = BTreeMap<String, Row>;

#[derive(PartialEq)]
pub(crate) struct Row {
    base: Option<i64>,
    growth: Option<Vec<Growth>>,
    metadata: Table,
    pub(crate) total: Option<usize>,
}

impl Row {
    fn parse(path: &str, mut metadata: Table, key: &str) -> Result<Self, String> {
        let invalid =
            || error(path, "state a nonnegative base and distinct [integer, reason] growths");
        let base = metadata
            .remove(key)
            .map(|b| b.as_integer().filter(|b| *b >= 0).ok_or_else(invalid))
            .transpose()?;
        let growth: Option<Vec<Growth>> =
            metadata.remove("grow").map(Value::try_into).transpose().map_err(|_| invalid())?;
        let entries = growth.as_deref().unwrap_or_default();
        if growth.is_some() && base.is_none()
            || entries.iter().any(|(_, reason)| reason.trim().is_empty())
            || entries.iter().collect::<BTreeSet<_>>().len() != entries.len()
        {
            return Err(invalid());
        }
        let total = base
            .map(|b| {
                let sum = entries.iter().fold(i128::from(b), |sum, (n, _)| sum + i128::from(*n));
                usize::try_from(sum)
                    .map_err(|_| error(path, "ceiling sum must fit a nonnegative count"))
            })
            .transpose()?;
        Ok(Self { base, growth, metadata, total })
    }

    fn entries(&self) -> &[Growth] {
        self.growth.as_deref().unwrap_or_default()
    }

    fn extends(&self, old: &Self) -> bool {
        let mut remaining = self.entries().iter();
        self.base == old.base
            && old.entries().iter().all(|entry| remaining.any(|candidate| candidate == entry))
    }
}

fn error(path: &str, reason: &str) -> String {
    let label = if path.contains('#') { path.into() } else { format!("pieces.toml#piece[{path}]") };
    format!("{label}: {reason}")
}

fn rows(text: &str) -> Result<Rows, String> {
    let table: Table = toml::from_str(text).map_err(|e: toml::de::Error| {
        let at = e.span().map_or(0, |s| s.start);
        let start = text[..at].rfind("[[piece]]").unwrap_or(0);
        let end = text[at..].find("[[piece]]").map_or(text.len(), |i| at + i);
        let path = text[start..end]
            .lines()
            .find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == "path").then(|| value.trim().trim_matches(['\'', '"']))
            })
            .unwrap_or("unknown");
        error(path, &format!("{e}; repair the row before merging"))
    })?;
    let Some(pieces) = table.get("piece") else { return Ok(Rows::new()) };
    let mut result = Rows::new();
    for piece in pieces.as_array().ok_or_else(|| error("unknown", "use [[piece]] rows"))? {
        let path = piece
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| error("unknown", "name the row's path"))?;
        let row = Row::parse(path, piece.as_table().unwrap().clone(), "ceiling")?;
        if result.insert(path.into(), row).is_some() {
            return Err(error(path, "duplicate row; keep one row per piece"));
        }
    }
    Ok(result)
}

pub(crate) const REPLAY: &str = "loop/src/hourly/replay-ceilings.toml";
pub(crate) const BOUNDS: [&str; 3] = ["pieces.toml", crate::units::SETTINGS, REPLAY];

pub(crate) fn records(file: &str, text: &str) -> Result<Rows, String> {
    if file == "pieces.toml" {
        return rows(text);
    }
    let table: Table = toml::from_str(text).map_err(|e| format!("{file}: {e}"))?;
    if file == crate::units::SETTINGS {
        return table
            .get("settings")
            .and_then(|s| s.get("loop_exception"))
            .into_iter()
            .map(|row| record(file, "loop_exception", row.clone(), "measured_ms"))
            .collect();
    }
    table.into_iter().map(|(name, row)| record(file, &name, row, "ceiling")).collect()
}

fn record(file: &str, name: &str, row: Value, key: &str) -> Result<(String, Row), String> {
    let path = format!("{file}#{name}");
    let row: Table = row.try_into().map_err(|_| error(&path, "expected a bound table"))?;
    let row = Row::parse(&path, row, key)?;
    row.base.ok_or_else(|| error(&path, "state the base"))?;
    Ok((path, row))
}

pub fn validate(text: &str) -> Result<(), String> {
    rows(text).map(|_| ())
}

pub fn ceilings(text: &str) -> Result<BTreeMap<String, usize>, String> {
    Ok(rows(text)?.into_iter().filter_map(|(path, row)| Some((path, row.total?))).collect())
}

pub fn transition(before: &str, after: &str) -> Result<(), String> {
    transition_rows(&rows(before)?, &rows(after)?)
}

fn transition_rows(old: &Rows, new: &Rows) -> Result<(), String> {
    for (path, a) in old {
        let Some(b) = new.get(path).filter(|b| a.base.is_some() && b.base.is_some()) else {
            continue;
        };
        if !b.extends(a)
            && !(b.base.map(|n| n as usize) == a.total
                && b.growth.as_deref() == Some(&[])
                && a.metadata == b.metadata)
        {
            return Err(error(path, "retain existing growths in order without editing them; fold only an otherwise unchanged row to its sum with grow = []"));
        }
    }
    Ok(())
}

pub(crate) fn concurrent(base: &Rows, main: &Rows, branch: &Rows) -> Result<(), String> {
    transition_rows(base, main)?;
    transition_rows(base, branch)?;
    for (path, a) in base {
        let (Some(m), Some(b)) = (main.get(path), branch.get(path)) else { continue };
        if a != m && a != b {
            if !m.extends(a) || !b.extends(a) {
                return Err(error(
                    path,
                    "concurrent base change or fold; land a fold alone before appending growths",
                ));
            }
            if m.entries()
                .iter()
                .filter(|g| !a.entries().contains(g))
                .any(|g| b.entries().contains(g))
            {
                return Err(error(
                    path,
                    "concurrent growths share an entry; give each change a distinct reason",
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn merged(base: &Rows, main: &Rows, branch: &Rows, output: &Rows) -> Result<(), String> {
    transition_rows(main, output)?;
    transition_rows(branch, output)?;
    for (path, a) in base {
        let (Some(m), Some(b)) = (main.get(path), branch.get(path)) else { continue };
        let o = output
            .get(path)
            .ok_or_else(|| error(path, "merged row is missing; retain both parents' growths"))?;
        if let (Some(ac), Some(mc), Some(bc)) = (a.total, m.total, b.total) {
            if o.total.map(|n| n as i128) != Some(mc as i128 + bc as i128 - ac as i128) {
                return Err(error(
                    path,
                    "merged sum loses or duplicates growth; retain both parents' entries",
                ));
            }
            if m.extends(a)
                && b.extends(a)
                && o.entries().iter().collect::<BTreeSet<_>>()
                    != m.entries().iter().chain(b.entries()).collect()
            {
                return Err(error(
                    path,
                    "merged row changes growth entries; retain exactly both parents' entries",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "pieces_tests.rs"]
mod tests;
