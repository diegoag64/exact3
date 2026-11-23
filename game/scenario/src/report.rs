use exact_game_core::{Cue, Message, Tick};
use std::fmt::{self, Write as _};
/// The verdict for one authored line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Status {
    Passed,
    Failed,
    Refused,
    Unverified,
}
impl Status {
    fn word(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "FAILED",
            Self::Refused => "REFUSED",
            Self::Unverified => "unverified",
        }
    }
}
/// One line and what the run saw there.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct LineReport {
    pub position: usize,
    pub text: String,
    pub status: Status,
    pub seen: String,
}
impl LineReport {
    pub fn new(
        position: usize,
        text: impl Into<String>,
        status: Status,
        seen: impl Into<String>,
    ) -> Self {
        let (text, seen) = (text.into(), seen.into());
        Self {
            position,
            text,
            status,
            seen,
        }
    }
}
/// Counts of all verdicts. Their sum is always the number of scenario lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Summary {
    pub passed: usize,
    pub failed: usize,
    pub refused: usize,
    pub unverified: usize,
}
impl Summary {
    pub fn new(passed: usize, failed: usize, refused: usize, unverified: usize) -> Self {
        Self {
            passed,
            failed,
            refused,
            unverified,
        }
    }
    pub(crate) fn add(&mut self, status: Status) {
        match status {
            Status::Passed => self.passed += 1,
            Status::Failed => self.failed += 1,
            Status::Refused => self.refused += 1,
            Status::Unverified => self.unverified += 1,
        }
    }
}
/// The build and execution facts that proved a pin.
#[derive(Clone, Debug, PartialEq, Eq, exact_game_core::Data)]
#[non_exhaustive]
pub struct PinEvidence {
    #[data(owned)]
    pub profile: String,
    #[data(owned)]
    pub target: String,
    pub hostless: bool,
}
impl PinEvidence {
    pub fn new(profile: impl Into<String>, target: impl Into<String>, hostless: bool) -> Self {
        let (profile, target) = (profile.into(), target.into());
        Self {
            profile,
            target,
            hostless,
        }
    }
    pub(crate) fn here() -> Self {
        Self::new(
            if cfg!(debug_assertions) {
                "development"
            } else {
                "release"
            },
            target_triple(),
            true,
        )
    }
}
fn target_triple() -> String {
    let arch = std::env::consts::ARCH;
    let tail = if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
        "unknown-unknown"
    } else if cfg!(all(
        target_arch = "wasm32",
        target_os = "wasi",
        target_env = "p1"
    )) {
        "wasip1"
    } else if cfg!(all(target_vendor = "apple", target_os = "macos")) {
        "apple-darwin"
    } else if cfg!(all(target_vendor = "apple", target_os = "ios")) {
        if cfg!(target_abi = "sim") {
            "apple-ios-sim"
        } else if cfg!(target_abi = "macabi") {
            "apple-ios-macabi"
        } else {
            "apple-ios"
        }
    } else if cfg!(all(target_vendor = "apple", target_os = "tvos")) {
        if cfg!(target_abi = "sim") {
            "apple-tvos-sim"
        } else {
            "apple-tvos"
        }
    } else if cfg!(all(target_vendor = "apple", target_os = "watchos")) {
        if cfg!(target_abi = "sim") {
            "apple-watchos-sim"
        } else {
            "apple-watchos"
        }
    } else if cfg!(all(target_vendor = "apple", target_os = "visionos")) {
        if cfg!(target_abi = "sim") {
            "apple-visionos-sim"
        } else {
            "apple-visionos"
        }
    } else if cfg!(target_os = "linux") {
        if cfg!(target_env = "musl") {
            "unknown-linux-musl"
        } else {
            "unknown-linux-gnu"
        }
    } else if cfg!(target_os = "windows") {
        if cfg!(target_env = "msvc") {
            "pc-windows-msvc"
        } else {
            "pc-windows-gnu"
        }
    } else {
        std::env::consts::OS
    };
    format!("{arch}-{tail}")
}
/// A pin encountered by the run, including values recorded for an empty pin.
#[derive(Clone, Debug, PartialEq, Eq, exact_game_core::Data)]
#[non_exhaustive]
pub struct PinReport {
    pub position: u64,
    pub tick: Tick,
    pub world: u64,
    pub emitted: u64,
    pub evidence: PinEvidence,
}
impl PinReport {
    pub fn new(position: u64, tick: Tick, world: u64, emitted: u64, evidence: PinEvidence) -> Self {
        Self {
            position,
            tick,
            world,
            emitted,
            evidence,
        }
    }
}
/// Whether the world was opened far enough to evaluate authored lines.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RunOutcome {
    Opened,
    Refused { why: String },
}
impl RunOutcome {
    pub fn opened() -> Self {
        Self::Opened
    }
    pub fn refused(why: impl Into<String>) -> Self {
        Self::Refused { why: why.into() }
    }
    pub fn refusal(&self) -> Option<&str> {
        match self {
            Self::Opened => None,
            Self::Refused { why } => Some(why),
        }
    }
}
/// One message or cue handed to the run, in delivery order.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum JournalEntry {
    Message(Message),
    Cue {
        kind: String,
        cue: Cue,
        replayed: bool,
    },
}
impl JournalEntry {
    pub fn message(message: Message) -> Self {
        Self::Message(message)
    }
    pub fn cue(kind: impl Into<String>, cue: Cue, replayed: bool) -> Self {
        Self::Cue {
            kind: kind.into(),
            cue,
            replayed,
        }
    }
    pub fn tick(&self) -> Tick {
        match self {
            Self::Message(message) => message.tick,
            Self::Cue { cue, .. } => cue.key.tick,
        }
    }
}
/// The complete result. `stopping_save` opens the exact tick at which execution
/// stopped, including a failed expectation's world.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Report {
    name: String,
    outcome: RunOutcome,
    pub lines: Vec<LineReport>,
    pub summary: Summary,
    pub opened_at: Tick,
    pub stopped_at: Tick,
    pub stopping_save: Vec<u8>,
    pub pins: Vec<PinReport>,
    pub journal: Vec<JournalEntry>,
    pub refusal_details: Vec<String>,
}
impl Report {
    pub fn opened(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            outcome: RunOutcome::Opened,
            lines: Vec::new(),
            summary: Summary::default(),
            opened_at: Tick(0),
            stopped_at: Tick(0),
            stopping_save: Vec::new(),
            pins: Vec::new(),
            journal: Vec::new(),
            refusal_details: Vec::new(),
        }
    }
    pub fn refused(name: impl Into<String>, why: impl Into<String>) -> Self {
        let mut report = Self::opened(name);
        report.outcome = RunOutcome::refused(why);
        report
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn lines(&self) -> &[LineReport] {
        &self.lines
    }
    pub fn outcome(&self) -> &RunOutcome {
        &self.outcome
    }
    pub fn journal(&self) -> &[JournalEntry] {
        &self.journal
    }
    /// Stable bytes used by repeat and cross-target checks.
    pub fn bytes(&self) -> Vec<u8> {
        self.to_string().into_bytes()
    }
    /// Panics with the readable report when the run was refused or any line
    /// failed or was refused.
    pub fn assert(&self) {
        assert!(
            matches!(self.outcome, RunOutcome::Opened)
                && self.summary.failed == 0
                && self.summary.refused == 0,
            "{self}"
        );
    }
    pub(crate) fn push(&mut self, line: LineReport) {
        self.summary.add(line.status);
        self.lines.push(line);
    }
}
impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let refused = self.outcome.refusal();
        let first = self
            .lines
            .iter()
            .position(|line| matches!(line.status, Status::Failed | Status::Refused));
        if let Some(why) = refused {
            writeln!(f, "REFUSED run — {why}")?;
        } else if let Some(first) = first {
            write_line(f, &self.lines[first])?;
        }
        writeln!(
            f,
            "{} scenario `{}` at tick {}; stopped at tick {}",
            if refused.is_some() {
                "refused"
            } else {
                "opened"
            },
            self.name,
            self.opened_at.0,
            self.stopped_at.0
        )?;
        for (index, line) in self.lines.iter().enumerate() {
            if refused.is_some() || Some(index) != first {
                write_line(f, line)?;
            }
        }
        for detail in &self.refusal_details {
            writeln!(f, "refusal: {detail}")?;
        }
        write!(
            f,
            "summary: {} passed, {} failed, {} refused, {} unverified; save {} bytes",
            self.summary.passed,
            self.summary.failed,
            self.summary.refused,
            self.summary.unverified,
            self.stopping_save.len()
        )
    }
}
fn write_line(f: &mut fmt::Formatter<'_>, line: &LineReport) -> fmt::Result {
    writeln!(
        f,
        "{} {:02} {} — {}",
        line.status.word(),
        line.position,
        line.text,
        line.seen
    )
}
pub(crate) fn joined<T: fmt::Display>(values: impl IntoIterator<Item = T>) -> String {
    let mut out = String::new();
    for (index, value) in values.into_iter().enumerate() {
        if index != 0 {
            out.push_str(", ");
        }
        let _ = write!(out, "{value}");
    }
    if out.is_empty() {
        out.push_str("none");
    }
    out
}
