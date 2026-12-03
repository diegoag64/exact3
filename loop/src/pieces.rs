//! Additive ceilings and the transitions that make union merges safe.
use std::collections::{BTreeMap, BTreeSet};
use toml::{Table, Value};

type Growth = (i64, String);
type Rows = BTreeMap<String, Row>;

struct Row {
    base: Option<i64>,
    growth: Option<Vec<Growth>>,
    metadata: Table,
    total: Option<usize>,
}

impl Row {
    fn parse(mut metadata: Table) -> Result<Self, &'static str> {
        let invalid = "state a nonnegative base and distinct [integer, reason] growths";
        let base = metadata
            .remove("ceiling")
            .map(|b| b.as_integer().filter(|b| *b >= 0).ok_or(invalid))
            .transpose()?;
        let growth: Option<Vec<Growth>> =
            metadata.remove("grow").map(Value::try_into).transpose().map_err(|_| invalid)?;
        let entries = growth.as_deref().unwrap_or_default();
        if growth.is_some() && base.is_none()
            || entries.iter().any(|(_, reason)| reason.trim().is_empty())
            || entries.iter().collect::<BTreeSet<_>>().len() != entries.len()
        {
            return Err(invalid);
        }
        let total = base
            .map(|b| {
                let sum = entries.iter().fold(i128::from(b), |sum, (n, _)| sum + i128::from(*n));
                usize::try_from(sum).map_err(|_| "ceiling sum must fit a nonnegative count")
            })
            .transpose()?;
        Ok(Self { base, growth, metadata, total })
    }
}

fn error(path: &str, reason: &str) -> String {
    format!("pieces.toml#piece[{path}]: {reason}")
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
        let row =
            Row::parse(piece.as_table().unwrap().clone()).map_err(|reason| error(path, reason))?;
        if result.insert(path.into(), row).is_some() {
            return Err(error(path, "duplicate row; keep one row per piece"));
        }
    }
    Ok(result)
}

pub(crate) const REPLAY: &str = "loop/src/hourly/replay-ceilings.toml";
pub(crate) const REPLAY_PATHS: crate::hourly::timings::Locations =
    crate::hourly::timings::Locations([REPLAY, "loop/tables/replay-ceilings.toml"]);
pub(crate) const REPLAY_SECTIONS: [&str; 3] = ["seconds", "shared_writers", "measured_seconds"];
pub(crate) fn replay_bounds(file: &str, text: &str) -> Result<[usize; 3], String> {
    let table: Table = toml::from_str(text).map_err(|e| format!("{file}: {e}"))?;
    let mut bounds = [0; 3];
    for (bound, name) in bounds.iter_mut().zip(REPLAY_SECTIONS) {
        let error = |reason| format!("{file}#{name}: {reason}");
        let row = table
            .get(name)
            .and_then(Value::as_table)
            .ok_or_else(|| error("retain this bound table"))?
            .clone();
        *bound = Row::parse(row).map_err(error)?.total.ok_or_else(|| error("state the base"))?;
    }
    Ok(bounds)
}

pub fn validate(text: &str) -> Result<(), String> {
    rows(text).map(|_| ())
}

pub fn ceilings(text: &str) -> Result<BTreeMap<String, usize>, String> {
    Ok(rows(text)?.into_iter().filter_map(|(path, row)| Some((path, row.total?))).collect())
}

pub fn transition(before: &str, after: &str) -> Result<(), String> {
    let new = rows(after)?;
    for (path, a) in rows(before)? {
        let Some(b) = new.get(&path).filter(|b| a.base.is_some() && b.base.is_some()) else {
            continue;
        };
        let mut retained = b.growth.iter().flatten();
        let appends =
            a.base == b.base && a.growth.iter().flatten().all(|entry| retained.any(|r| r == entry));
        if !appends
            && !(b.base.map(|n| n as usize) == a.total
                && b.growth.as_deref() == Some(&[])
                && a.metadata == b.metadata)
        {
            return Err(error(&path, "retain existing growths in order without editing them; fold only an otherwise unchanged row to its sum with grow = []"));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "pieces_tests.rs"]
mod tests;
