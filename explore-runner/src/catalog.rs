use exact_model::Schedule;

/// A completion-admission observation, classified by the host it requires.
pub struct KnownFinding {
    pub name: String,
    pub class: FindingClass,
    pub host: crate::HostPolicy,
    pub law: String,
    pub app: String,
    pub detail: String,
    pub schedule: Schedule,
    pub control: Schedule,
    pub evidence: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindingClass {
    Runner,
    InterfaceHazard,
}

impl FindingClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Runner => "runner",
            Self::InterfaceHazard => "interface-hazard",
        }
    }
}

pub fn known_findings() -> Result<Vec<KnownFinding>, String> {
    let table: toml::Value = include_str!("../known.toml")
        .parse()
        .map_err(|e| format!("Repair known.toml: {e}"))?;
    let rows = table
        .get("finding")
        .and_then(toml::Value::as_array)
        .ok_or("Declare [[finding]] entries in known.toml.")?;
    rows.iter()
        .map(|row| {
            let text = |key| {
                row.get(key)
                    .and_then(toml::Value::as_str)
                    .ok_or_else(|| format!("Finding needs {key}."))
            };
            Ok(KnownFinding {
                name: text("name")?.into(),
                class: match text("class")? {
                    "runner" => FindingClass::Runner,
                    "interface-hazard" => FindingClass::InterfaceHazard,
                    _ => return Err("Use finding class runner or interface-hazard.".into()),
                },
                host: crate::HostPolicy::parse(text("host")?)?,
                law: text("law")?.into(),
                app: text("app")?.into(),
                detail: text("detail")?.into(),
                schedule: Schedule::from_text(text("schedule")?)?,
                control: Schedule::from_text(text("control")?)?,
                evidence: text("evidence")?.into(),
            })
        })
        .collect()
}

impl KnownFinding {
    pub fn matches(
        &self,
        app: exact_model::fixtures::Fixture,
        schedule: &Schedule,
        law: exact_explore::Law,
    ) -> bool {
        self.schedule.scenario == app as u16
            && schedule.scenario == app as u16
            && self.law == format!("{law:?}")
            && self.schedule.commands == schedule.commands
    }
}

/// Recovery gaps are matched as narrowly as findings, apart from the replay seed.
pub fn recovery_gap(failure: &exact_explore::Failure) -> Option<String> {
    if failure.law != exact_explore::Law::DurableOnceOrUnknown {
        return None;
    }
    let table: toml::Value = include_str!("../known.toml")
        .parse()
        .expect("validated catalogue");
    table.get("gap")?.as_array()?.iter().find_map(|row| {
        let schedule = Schedule::from_text(row.get("schedule")?.as_str()?).ok()?;
        (schedule.scenario == failure.schedule.scenario
            && schedule.commands == failure.schedule.commands)
            .then(|| row.get("name")?.as_str().map(str::to_owned))
            .flatten()
    })
}

#[path = "../tests/support/catalogue.rs"]
mod catalogue;
pub use catalogue::*;
