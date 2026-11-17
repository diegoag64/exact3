//! A publication's existing key and the work its carrier actually performed.
use serde::{Deserialize, Serialize};
use std::fmt::{self, Display, Formatter};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildRecord {
    pub target: String,
    /// The publication receipt's input key, never another cache key.
    pub key: String,
    pub previous_key: Option<String>,
    pub steps: Vec<BuildStep>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildStep {
    pub name: String,
    pub status: BuildStatus,
    pub inputs: Vec<BuildInput>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildStatus {
    Rebuilt,
    Reused,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildInput {
    pub file: String,
    /// The changed old source range, one-based, end exclusive; absent for binary inputs.
    pub range: Option<[u32; 4]>,
}
impl Display for BuildRecord {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        writeln!(f, "target {}", self.target)?;
        if self.steps.iter().all(|s| s.status == BuildStatus::Reused) {
            writeln!(f, "  did not rebuild; unchanged key {}", self.key)?;
        } else {
            writeln!(f, "  key {}", self.key)?;
        }
        if let Some(key) = &self.previous_key {
            writeln!(f, "  previous key {key}")?;
        }
        for step in &self.steps {
            let status = match step.status {
                BuildStatus::Rebuilt => "rebuilt",
                BuildStatus::Reused => "reused",
            };
            writeln!(f, "  step {} {status}", step.name)?;
            if step.status == BuildStatus::Rebuilt && step.inputs.is_empty() {
                writeln!(f, "    input absent")?;
            }
            for input in &step.inputs {
                write!(f, "    input {}", input.file)?;
                if let Some([line, col, end_line, end_col]) = input.range {
                    write!(f, ":{line}:{col}-{end_line}:{end_col}")?;
                }
                writeln!(f, " changed")?;
            }
        }
        Ok(())
    }
}
