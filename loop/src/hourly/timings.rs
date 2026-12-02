use super::{commands_for, replay::Projection, unit_for, Command};
use crate::pieces::{replay_bounds, REPLAY, REPLAY_SECTIONS};
use crate::tree::Inputs;
use crate::units::{Unit, Units};
use crate::AppendLine;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const FILE: &str = "loop/src/hourly/recorded.jsonl";
pub(super) const RECORDED: &str = include_str!("recorded.jsonl");
pub(super) const MAX_PHASE_SECONDS: f64 = 86_400.0;
// Leave room for rounding the sum to an integer in both the ceiling and TOML growth types.
const MAX_RECORD_SECONDS: f64 = (1_u64 << if usize::BITS < 64 { 31 } else { 52 }) as f64;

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

pub(super) fn identity<T>(command: T, unit: Option<&Unit>) -> (T, Option<&str>) {
    (command, unit.and_then(|u| u.build_prepare.as_deref().or(u.tool_build.as_deref())))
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
        let id = identity(command.command.as_str(), unit_for(units, command));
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

pub(super) fn unit_file(path: &str) -> bool {
    path == crate::units::SETTINGS
        || crate::units::file_unit(path).is_some()
        || path
            .strip_prefix("copied/")
            .is_some_and(|file| file.ends_with(".toml") && !file.contains('/'))
}

fn changes_replay_input(path: &str) -> bool {
    matches!(
        path,
        FILE | REPLAY
            | "loop/src/hourly.rs"
            | "loop/src/hourly/artifacts.rs"
            | "loop/src/hourly/artifacts/workspaces.rs"
            | "loop/src/hourly/replay.rs"
            | "loop/src/hourly/schedule.rs"
            | "loop/src/hourly/timings.rs"
            | "loop/src/gate.rs"
            | "loop/src/units.rs"
    ) || matches!(path.rsplit('/').next(), Some("Cargo.toml" | "Cargo.lock"))
        || unit_file(path)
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
    work: &crate::work::Work,
) -> Result<Vec<Refusal<'a>>, String> {
    if !changed.iter().any(|p| changes_replay_input(p)) {
        return Ok(Vec::new());
    }
    // Repositories without a replay have no timing index to maintain.
    let ceilings = inputs.get(REPLAY);
    let replay = ceilings.is_some() || changed.iter().any(|p| p == REPLAY);
    if !inputs.contains_key(FILE) && !replay && !changed.iter().any(|p| p == FILE) {
        return Ok(Vec::new());
    }
    let refusal = |reason| Refusal { file: FILE, reason, append: None };
    let bytes = inputs.get(FILE).map(|input| input.bytes()).transpose()?.unwrap_or_default();
    let parsed = std::str::from_utf8(bytes).map_err(|e| format!("{FILE}: {e}")).and_then(|text| {
        Timings::parse(text, || work.add(|counts| counts.replay_timing_lines += 1))
            .map(|timings| (text, timings))
    });
    let (text, timings) = match parsed {
        Ok(parsed) => parsed,
        Err(reason) => return Ok(vec![refusal(reason)]),
    };
    let commands = commands_for(units, crate::units::Platform::Macos);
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
    let mut rows = Vec::new();
    for scheduled in &commands {
        let unit = unit_for(units, scheduled);
        let id = identity(scheduled.command.as_str(), unit);
        if let Some(timing) = timings.get(id) {
            if replay {
                rows.push(timing);
            }
            continue;
        }
        if !missing.insert(id) {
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
    if replay {
        let bounds = ceilings
            .ok_or_else(|| "restore the replay ceiling tables".into())
            .and_then(|input| input.bytes())
            .and_then(|bytes| std::str::from_utf8(bytes).map_err(|error| error.to_string()))
            .and_then(replay_bounds);
        let complete = refusals.is_empty();
        let mut report = |reason| refusals.push(Refusal { file: REPLAY, reason, append: None });
        match bounds {
            Ok([full_limit, writer_limit, measured_limit]) if complete => {
                let (early, [full, measured]) =
                    Projection::from_record(units, &commands, &timings, &rows);
                let [full_section, writer_section, measured_section] = REPLAY_SECTIONS;
                let writers = full.shared_writers().count();
                let writer_overrun = (writers > writer_limit).then(|| {
                    let growth = writers - writer_limit;
                    format!("[{writer_section}] {writers} shared writers above the {writer_limit} writer ceiling; append [{growth}, \"Name the rows that add shared writers\"] to [{writer_section}].grow")
                });
                for reason in full
                    .overrun(&early, full_section, full_limit, work)
                    .into_iter()
                    .chain(writer_overrun)
                    .chain(measured.overrun(&early, measured_section, measured_limit, work))
                {
                    report(reason);
                }
            }
            Err(reason) => report(reason),
            _ => {}
        }
    }
    Ok(refusals)
}

impl Timings {
    pub(crate) fn parse(text: &str, mut count: impl FnMut()) -> Result<Self, String> {
        let mut rows = BTreeMap::<_, Readings>::new();
        let mut total = 0.0;
        for (i, line) in text.lines().enumerate() {
            count();
            let n = i + 1;
            let timing: Timing =
                serde_json::from_str(line).map_err(|e| format!("{FILE}:{n}: {e}"))?;
            for (phase, seconds) in
                [("seconds", timing.seconds), ("build_seconds", timing.build_seconds)]
            {
                if !(0.0..=MAX_PHASE_SECONDS).contains(&seconds) {
                    return Err(format!("{FILE}:{n}: record finite {phase} from 0 through {MAX_PHASE_SECONDS} seconds, got {seconds}"));
                }
                total += seconds;
            }
            if total > MAX_RECORD_SECONDS {
                return Err(format!("{FILE}:{n}: phase totals exceed {MAX_RECORD_SECONDS} seconds and cannot be used for replay growth; check the timing values"));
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
