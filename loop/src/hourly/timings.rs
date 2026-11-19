use serde::Deserialize;
use std::collections::BTreeMap;

pub(crate) const FILE: &str = "loop/src/hourly/recorded.jsonl";
pub(super) const RECORDED: &str = include_str!("recorded.jsonl");

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Evidence {
    #[default]
    Measured,
    Apportioned,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Timing {
    pub command: String,
    pub build_prepare: Option<String>,
    pub seconds: f64,
    pub build_seconds: f64,
    #[serde(default)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub evidence: Evidence,
}

type Identity = (String, Option<String>);
pub(crate) struct Timings(BTreeMap<Identity, (usize, Timing)>);

impl Timings {
    pub(crate) fn parse(text: &str, mut count: impl FnMut()) -> Result<Self, String> {
        let mut rows = BTreeMap::new();
        for (i, line) in text.lines().enumerate() {
            count();
            let n = i + 1;
            let timing: Timing =
                serde_json::from_str(line).map_err(|e| format!("{FILE}:{n}: {e}"))?;
            if timing.seconds < 0.0 || timing.build_seconds < 0.0 {
                return Err(format!("{FILE}:{n}: record nonnegative phase durations"));
            }
            let id = (timing.command.clone(), timing.build_prepare.clone());
            if let Some((first, _)) = rows.get(&id) {
                return Err(format!("{FILE}:{first} and {FILE}:{n}: duplicate timing {id:?}; replace the original line"));
            }
            rows.insert(id, (n, timing));
        }
        Ok(Self(rows))
    }

    pub(super) fn get(&self, command: &str, prepare: Option<&str>) -> Option<&Timing> {
        self.0.get(&(command.into(), prepare.map(String::from))).map(|(_, timing)| timing)
    }

    #[cfg(test)]
    pub(super) fn values(&self) -> impl Iterator<Item = &Timing> {
        self.0.values().map(|(_, timing)| timing)
    }
}
