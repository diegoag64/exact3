//! Carriers shared by the resident session and its board (LLP 1172.025 A2a).
use crate::{About, Answer, Applied, CapabilityInfo, Diagnostic, Host, Record, Revisions, Work};
use std::{collections::BTreeMap, path::Path, sync::Arc};

pub type Copy = Box<dyn Host>;
pub type BoundLaunch = Box<dyn Fn(&Path) -> Result<Copy, String> + Send>;
/// Launch on the app's current files, holding resources under the given directory.
pub type Launch = Arc<dyn Fn(&Path, &Path) -> Result<Copy, String> + Send + Sync>;

/// A local carrier can validate its candidate and let the source owner commit before adoption.
pub trait StagedStyle: Host {
    fn staged_style(
        &mut self,
        record: Record,
        source_digest: &str,
        commit: Box<dyn FnOnce() -> Result<(), String> + '_>,
    ) -> Result<StyleAccepted, (Revisions, Box<Diagnostic>)>;
}

/// A staged launch can opt in to scoped replay with a reply journal.
pub trait ScopedStyle: StagedStyle {
    fn calls(&mut self) -> &mut dyn HostedCalls;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayPoint {
    pub events: usize,
    pub edits: usize,
    pub answer: u64,
    pub pending_calls: bool,
}

pub type CheckReached<'a> = dyn Fn(String, &[Work<CapabilityInfo>]) -> Result<(), String> + 'a;

pub struct ReplayCheck<'a> {
    pub reached: &'a CheckReached<'a>,
    pub texts: &'a [(usize, String, Vec<String>)],
}

pub struct Reopened {
    pub at: Revisions,
    pub url: String,
    pub work: Vec<Work<CapabilityInfo>>,
}

/// Post a wake to the session owner.
pub type HostWake = Arc<dyn Fn() + Send + Sync>;

pub trait HostedCalls {
    fn replay_point(&self) -> ReplayPoint;
    fn observe(&mut self) -> Result<Reopened, String>;
    /// Rebuild a candidate from a held journal prefix. The live host remains authoritative
    /// until the candidate reproduces the recorded outcomes and observations.
    fn reopen(&mut self, point: ReplayPoint, check: ReplayCheck<'_>) -> Result<Reopened, String>;
    /// The session owner posts this host back to itself when a carrier notice arrives.
    fn set_wake(&mut self, wake: Option<HostWake>);
    /// Deliver from the carrier mailbox without waiting for another notice.
    fn wake(&mut self) -> Result<(), String>;
}

pub struct StyleAccepted {
    pub at: Revisions,
    pub applied: Applied,
    pub url: String,
    pub work: Vec<Work<CapabilityInfo>>,
}

type StagedLaunch<T> = Arc<dyn Fn(&Path, &Path) -> Result<T, String> + Send + Sync>;

#[derive(Clone)]
enum Carrier {
    Plain(Launch),
    Staged(StagedLaunch<Launched>),
}

pub enum Launched {
    Plain(Copy),
    Staged(Box<dyn StagedStyle>),
    Scoped(Box<dyn ScopedStyle>),
}

impl<T: StagedStyle + 'static> From<Box<T>> for Launched {
    fn from(host: Box<T>) -> Self {
        Self::Staged(host)
    }
}

impl From<Box<dyn StagedStyle>> for Launched {
    fn from(host: Box<dyn StagedStyle>) -> Self {
        Self::Staged(host)
    }
}

impl Launched {
    pub fn calls(&mut self) -> Option<&mut dyn HostedCalls> {
        match self {
            Self::Scoped(host) => Some(host.calls()),
            Self::Plain(_) | Self::Staged(_) => None,
        }
    }

    pub fn staged(&mut self) -> Option<&mut dyn StagedStyle> {
        match self {
            Self::Plain(_) => None,
            Self::Staged(host) => Some(host.as_mut()),
            Self::Scoped(host) => Some(host.as_mut()),
        }
    }
}

impl Host for Launched {
    fn about(&self) -> &About {
        match self {
            Self::Plain(host) => host.about(),
            Self::Staged(host) => host.about(),
            Self::Scoped(host) => host.about(),
        }
    }

    fn send(&mut self, record: Record) -> Answer {
        match self {
            Self::Plain(host) => host.send(record),
            Self::Staged(host) => host.send(record),
            Self::Scoped(host) => host.send(record),
        }
    }
}

#[derive(Clone, Default)]
pub struct Hosts(BTreeMap<String, Carrier>);
impl Hosts {
    pub fn carrier(mut self, name: &str, launch: Launch) -> Self {
        self.0.insert(name.into(), Carrier::Plain(launch));
        self
    }
    pub fn carrier_with_staged_style<T: Into<Launched> + 'static>(
        mut self,
        name: &str,
        launch: StagedLaunch<T>,
    ) -> Self {
        let launch = Arc::new(move |app: &Path, dir: &Path| launch(app, dir).map(Into::into));
        self.0.insert(name.into(), Carrier::Staged(launch));
        self
    }
    /// A carrier already bound to its app, for callers holding one session's files.
    pub fn with(self, name: &str, launch: BoundLaunch) -> Self {
        let launch = std::sync::Mutex::new(launch);
        self.carrier(
            name,
            Arc::new(move |_, dir| launch.lock().map_err(|e| e.to_string())?(dir)),
        )
    }
    pub fn carries(&self, host: &str) -> bool {
        self.0.contains_key(host)
    }
    /// `name` is independent of the carrier, so `web#detail` can run beside `web#list`.
    pub fn launch(&self, host: &str, app: &Path, dir: &Path) -> Result<Copy, String> {
        Ok(match self.launch_resident(host, app, dir)? {
            Launched::Plain(host) => host,
            Launched::Staged(host) => host,
            Launched::Scoped(host) => host,
        })
    }
    pub fn launch_resident(&self, host: &str, app: &Path, dir: &Path) -> Result<Launched, String> {
        let launch = self
            .0
            .get(host)
            .ok_or_else(|| format!("no carrier `{host}`; register it before launching"))?;
        let copy = match launch {
            Carrier::Plain(launch) => Launched::Plain(launch(app, dir)?),
            Carrier::Staged(launch) => launch(app, dir)?,
        };
        if copy.about().host != host {
            return Err(format!("`{host}` states it is `{}`", copy.about().host));
        }
        Ok(copy)
    }
}

/// The revision a launch reads. A missing optional design is distinct from an empty one;
/// an unreadable source or design refuses launch rather than manufacturing a revision.
pub fn revision(app: &Path) -> Result<String, String> {
    let read = |file| match std::fs::read(app.join(file)) {
        Ok(bytes) => Ok(bytes),
        Err(e) if file == "app.forma" && e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(format!("{file}: {e}; repair the app before launching")),
    };
    Ok(revision_of(&read("app.forma")?, &read("app.contract")?))
}

/// A carrier's in-memory design and source use the same revision as a fresh launch.
pub fn revision_of(design: &[u8], source: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for bytes in [design, source] {
        for byte in bytes.iter().chain(&[0xff]) {
            hash = (hash ^ *byte as u64).wrapping_mul(0x100000001b3);
        }
    }
    format!("{hash:016x}")
}

/// Check and write one token edit, publishing it to one host or the board's live copies.
/// The checked design is restored when publication refuses it.
pub fn edit_token(
    app: &Path,
    token: &str,
    value: &str,
    publish: impl FnOnce() -> Result<(), String>,
) -> Result<(Vec<String>, String), String> {
    let edit = contract::forma_params::edit_design_token(
        &app.join("app.contract"),
        token,
        value,
        |_, _| publish(),
    )?;
    Ok((edit.changed_lines(), revision(app)?))
}
