use super::{commands_for, unit_for, Command};
use crate::tree::Inputs;
use crate::units::{Unit, Units};
use crate::AppendLine;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const FILE: &str = "loop/src/hourly/recorded.jsonl";
pub(super) const RECORDED: &str = include_str!("recorded.jsonl");

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Evidence {
    #[default]
    Measured,
    Apportioned,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Timing {
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_prepare: Option<String>,
    pub seconds: f64,
    pub build_seconds: f64,
    #[serde(default)]
    pub evidence: Evidence,
}

type Identity = (String, Option<String>);
pub(crate) struct Timings(BTreeMap<Identity, Readings>);

#[derive(Default)]
struct Readings {
    measured: Option<(usize, Timing)>,
    apportioned: Option<(usize, Timing)>,
}

impl Readings {
    fn effective(&self) -> Option<&Timing> {
        self.measured.as_ref().or(self.apportioned.as_ref()).map(|(_, timing)| timing)
    }
}

pub(super) fn identity<'a>(
    command: &'a Command,
    unit: Option<&'a Unit>,
) -> (&'a str, Option<&'a str>) {
    (&command.command, unit.and_then(|u| u.build_prepare.as_deref()))
}

pub(super) fn collisions(units: &Units, commands: &[Command]) -> Vec<String> {
    let declarations = |command: &Command| {
        if command.units.is_empty() {
            return "loop/src/hourly.rs WORKSPACE".into();
        }
        command
            .units
            .iter()
            .map(|id| {
                let unit = units.units.iter().find(|u| u.id == *id).unwrap();
                unit.source.as_deref().filter(|file| !id.starts_with(file)).unwrap_or(id)
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut first: BTreeMap<_, &Command> = BTreeMap::new();
    let mut failures = Vec::new();
    for command in commands {
        let id = identity(command, unit_for(units, command));
        if let Some(prior) = first.get(&id) {
            failures.push(format!(
                "{} and {} share hourly timing identity {id:?}; distinguish their commands or group the declarations",
                declarations(prior),
                declarations(command),
            ));
        } else {
            first.insert(id, command);
        }
    }
    failures
}

fn changes_schedule(path: &str) -> bool {
    matches!(
        path,
        FILE | crate::units::SETTINGS
            | "loop/src/hourly.rs"
            | "loop/src/hourly/schedule.rs"
            | "loop/src/hourly/timings.rs"
            | "loop/src/gate.rs"
            | "loop/src/units.rs"
    ) || crate::units::file_unit(path).is_some()
        || path
            .strip_prefix("copied/")
            .is_some_and(|file| file.ends_with(".toml") && !file.contains('/'))
        || matches!(path.rsplit('/').next(), Some("Cargo.toml" | "Cargo.lock"))
}

pub(crate) struct Refusal<'a> {
    pub file: &'a str,
    pub reason: String,
    pub append: Option<AppendLine>,
}

pub(crate) fn refusals<'a>(
    units: &'a Units,
    inputs: &Inputs,
    changed: &[String],
    previous: impl FnOnce() -> Result<String, String>,
) -> Result<Vec<Refusal<'a>>, String> {
    if !changed.iter().any(|p| changes_schedule(p)) {
        return Ok(Vec::new());
    }
    // Repositories without a replay have no timing index to maintain.
    if !inputs.contains_key(FILE)
        && !inputs.contains_key(crate::pieces::REPLAY)
        && !changed.iter().any(|p| p == FILE)
    {
        return Ok(Vec::new());
    }
    let refusal = |reason| Refusal { file: FILE, reason, append: None };
    let bytes = inputs.get(FILE).map(|input| input.bytes()).transpose()?.unwrap_or_default();
    let parsed = std::str::from_utf8(bytes)
        .map_err(|e| format!("{FILE}: {e}"))
        .and_then(|text| Timings::parse(text, || {}).map(|timings| (text, timings)));
    let (text, timings) = match parsed {
        Ok(parsed) => parsed,
        Err(reason) => return Ok(vec![refusal(reason)]),
    };
    let commands = commands_for(units);
    let mut refusals: Vec<_> = collisions(units, &commands).into_iter().map(refusal).collect();
    if changed.iter().any(|p| p == FILE) {
        let previous = previous()?;
        let mut remaining = text.split_terminator('\n');
        if let Some(i) = previous
            .split_terminator('\n')
            .position(|line| !remaining.any(|candidate| candidate == line))
        {
            refusals.push(refusal(format!(
                "restore base timing line {}; retain every existing line in order",
                i + 1,
            )));
        }
    }
    let mut missing = BTreeSet::new();
    for scheduled in &commands {
        let unit = unit_for(units, scheduled);
        let id = identity(scheduled, unit);
        if timings.get(id).is_some() || !missing.insert(id) {
            continue;
        }
        let (command, build_prepare) = id;
        let file = unit.and_then(|u| u.source.as_deref()).unwrap_or(FILE);
        let timing = Timing {
            command: command.into(),
            build_prepare: build_prepare.map(str::to_string),
            seconds: unit.map_or(0.0, |unit| {
                unit.hourly_seconds.unwrap_or(unit.measured_ms.unwrap_or(0) as f64 / 1000.0)
            }),
            build_seconds: 0.0,
            evidence: Evidence::Apportioned,
        };
        refusals.push(Refusal {
            file,
            reason: "missing hourly reading; append the printed line".into(),
            append: Some(AppendLine {
                file: FILE.into(),
                line: serde_json::to_string(&timing).expect("serialize provisional timing"),
            }),
        });
    }
    Ok(refusals)
}

impl Timings {
    pub(crate) fn parse(text: &str, mut count: impl FnMut()) -> Result<Self, String> {
        let mut rows = BTreeMap::<_, Readings>::new();
        for (i, line) in text.lines().enumerate() {
            count();
            let n = i + 1;
            let timing: Timing =
                serde_json::from_str(line).map_err(|e| format!("{FILE}:{n}: {e}"))?;
            if timing.seconds < 0.0 || timing.build_seconds < 0.0 {
                return Err(format!("{FILE}:{n}: record nonnegative phase durations"));
            }
            let id = (timing.command.clone(), timing.build_prepare.clone());
            let readings = rows.entry(id).or_default();
            let slot = match timing.evidence {
                Evidence::Measured => &mut readings.measured,
                Evidence::Apportioned => &mut readings.apportioned,
            };
            if let Some((first, _)) = slot {
                let id = (&timing.command, &timing.build_prepare);
                return Err(format!("{FILE}:{first} and {FILE}:{n}: duplicate timing {id:?}; keep one reading of each evidence kind"));
            }
            *slot = Some((n, timing));
        }
        Ok(Self(rows))
    }

    pub(super) fn get(&self, (command, prepare): (&str, Option<&str>)) -> Option<&Timing> {
        self.0.get(&(command.into(), prepare.map(String::from))).and_then(Readings::effective)
    }

    #[cfg(test)]
    pub(super) fn values(&self) -> impl Iterator<Item = &Timing> {
        self.0.values().filter_map(Readings::effective)
    }
}
