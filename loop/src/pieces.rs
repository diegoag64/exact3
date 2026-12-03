//! Replay bounds use the additive ceiling rules of the pieces table.
pub use exact_piece_table::{ceilings, transition, validate};
use toml::{Table, Value};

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
