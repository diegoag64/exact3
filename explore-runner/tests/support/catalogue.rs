use super::{Schedule, known_findings};

/// The subscription findings retained as regressions with their controls.
pub const STREAM_REGRESSIONS: [(&str, &str, &str); 2] = [
    (
        "stream-skips-sequence",
        include_str!("../streams/stream-skips-sequence.schedule"),
        include_str!("../streams/stream-skips-sequence.control"),
    ),
    (
        "stream-repeats-sequence",
        include_str!("../streams/stream-repeats-sequence.schedule"),
        include_str!("../streams/stream-repeats-sequence.control"),
    ),
];

/// Schedules still used by both implementations' checks.
pub fn catalogue_replays() -> Result<Vec<(String, crate::HostPolicy, Schedule, Schedule)>, String> {
    let mut cases: Vec<_> = known_findings()?
        .into_iter()
        .map(|row| (row.name, row.host, row.schedule, row.control))
        .collect();
    for (name, schedule, control) in STREAM_REGRESSIONS {
        cases.push((
            name.into(),
            crate::HostPolicy::Discard,
            Schedule::from_text(schedule)?,
            Schedule::from_text(control)?,
        ));
    }
    Ok(cases)
}
