//! The twelve tasks, each a directory under `tasks/`: `brief.md` (what the
//! author is given, the same in both arms), `accept.test.contract` (the
//! hidden acceptance script), `answers.json` (the server's answers, where
//! the feature asks one), and a reference solution per arm, `s.contract`
//! and `d.contract`.

use std::path::PathBuf;

/// Whether the natural way to write the feature reads a value after writing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    ReadAfterWrite,
    Other,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::ReadAfterWrite => "read-after-write",
            Kind::Other => "other",
        }
    }
}

/// The tasks, in order.
pub const TASKS: &[(&str, Kind)] = &[
    ("01-counter-message", Kind::ReadAfterWrite),
    ("02-append-count", Kind::ReadAfterWrite),
    ("03-clamp-warning", Kind::ReadAfterWrite),
    ("04-basket-delivery", Kind::ReadAfterWrite),
    ("05-move-select", Kind::ReadAfterWrite),
    ("06-toggle-history", Kind::ReadAfterWrite),
    ("07-register-failure", Kind::Other),
    ("08-form-validation", Kind::Other),
    ("09-library-screens", Kind::Other),
    ("10-reorder-list", Kind::Other),
    ("11-scoreboard-component", Kind::Other),
    ("12-repair-expenses", Kind::Other),
];

/// The three arms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arm {
    /// Snapshot reads, the language as it is.
    S,
    /// Draft reads, run through the rewrite.
    D,
    /// Snapshot reads, with read-after-assign refused at build.
    E,
}

impl Arm {
    pub fn parse(s: &str) -> Result<Arm, String> {
        match s {
            "S" | "s" => Ok(Arm::S),
            "D" | "d" => Ok(Arm::D),
            "E" | "e" => Ok(Arm::E),
            _ => Err(format!("arm `{s}`: S, D or E")),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Arm::S => "S",
            Arm::D => "D",
            Arm::E => "E",
        }
    }
}

/// One task's files.
pub struct Task {
    pub id: String,
    pub kind: Kind,
    pub brief: String,
    pub accept: String,
    pub answers: Vec<crate::accept::Answer>,
    pub s: String,
    pub d: String,
    pub e: String,
}

/// The trial's own directory.
pub fn here() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Load a task by its id or its number (`07`).
pub fn load(id: &str) -> Result<Task, String> {
    let (name, kind) = TASKS
        .iter()
        .find(|(n, _)| *n == id || n.split('-').next() == Some(id))
        .ok_or_else(|| format!("no task `{id}`: one of {:?}", TASKS.iter().map(|t| t.0).collect::<Vec<_>>()))?;
    let dir = here().join("tasks").join(name);
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).map_err(|e| format!("{name}/{f}: {e}"));
    let answers = match std::fs::read_to_string(dir.join("answers.json")) {
        Ok(j) => crate::accept::answers(&j)?,
        Err(_) => Vec::new(),
    };
    Ok(Task {
        id: name.to_string(),
        kind: *kind,
        brief: read("brief.md")?,
        accept: read("accept.test.contract")?,
        answers,
        s: read("s.contract")?,
        d: read("d.contract")?,
        e: read("e.contract")?,
    })
}

/// The guide for an arm: the shared text with the arm's paragraph on reads.
pub fn guide(arm: Arm) -> Result<String, String> {
    guide_for(arm, Guide::Full)
}

/// Which guide an author receives; omission leaves the shared guide unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guide { Full, NoRule }
impl Guide {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s { "full" => Ok(Self::Full), "norule" => Ok(Self::NoRule),
            _ => Err(format!("guide `{s}`: set DRAFT_TASKS_GUIDE to full or norule")) }
    }
    pub fn name(self) -> &'static str { match self { Self::Full => "full", Self::NoRule => "norule" } }
}

/// The arm paragraph is absent under `norule`, including all mention of `old`.
pub fn guide_for(arm: Arm, condition: Guide) -> Result<String, String> {
    let dir = here().join("guide");
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).map_err(|e| format!("guide/{f}: {e}"));
    if condition == Guide::NoRule { return Ok(read("guide.md")?.replace("{{rule}}", "")); }
    let rule = read(match arm {
        Arm::S => "rule-s.md",
        Arm::D => "rule-d.md",
        Arm::E => "rule-e.md",
    })?;
    Ok(read("guide.md")?.replace("{{rule}}", rule.trim_end()))
}
