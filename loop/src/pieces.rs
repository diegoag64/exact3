//! Source ceilings for pieces and additive bounds for dependency replay.
use crate::tree::{prefetch, Inputs};
pub use exact_piece_table::{ceilings, transition, validate};
use exact_piece_table::{is_counted, revision_transition, source_lines};
use std::collections::BTreeMap;
use toml::{Table, Value};

pub(crate) fn check_transition(
    before: &str,
    after: &str,
    message: &str,
    inputs: &Inputs,
) -> Result<(), String> {
    let mut revision = revision_transition(before, after, message)?;
    let mut failures = std::mem::take(&mut revision.failures);
    let mut counts = BTreeMap::<_, usize>::new();
    let files: Vec<_> = inputs
        .iter()
        .filter_map(|(file, input)| {
            let path = revision.source_owner(file)?;
            is_counted(file).then_some((path, file, input))
        })
        .collect();
    prefetch(files.iter().map(|(_, _, input)| *input))?;
    for (path, file, input) in files {
        let input = input.link.as_ref().map_or(Some(input), |(_, target)| inputs.get(target));
        let input = input.ok_or_else(|| format!("{file}: link to a tracked source file"))?;
        let text = std::str::from_utf8(input.bytes()?)
            .map_err(|_| format!("{file}: restore a readable source file"))?;
        *counts.entry(path).or_default() += source_lines(file, text);
    }
    for (path, lines) in counts {
        let limit = revision.checked_ceilings[path];
        if lines > limit {
            failures.push(format!("piece[{path}]: {lines} source lines exceed ceiling {limit}; raise it to {lines} or delete lines"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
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
        *bound = exact_piece_table::ceiling(row)
            .map_err(error)?
            .ok_or_else(|| error("state the base"))?;
    }
    Ok(bounds)
}

#[cfg(test)]
mod tests;
