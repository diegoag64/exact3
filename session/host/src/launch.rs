//! Carriers shared by the resident session and its board (LLP 1172.025 A2a).
use crate::Host;
use std::{collections::BTreeMap, path::Path, sync::Arc};

pub type Copy = Box<dyn Host>;
pub type BoundLaunch = Box<dyn Fn(&Path) -> Result<Copy, String> + Send>;
/// Launch on the app's current files, holding resources under the given directory.
pub type Launch = Arc<dyn Fn(&Path, &Path) -> Result<Copy, String> + Send + Sync>;

#[derive(Clone, Default)]
pub struct Hosts(BTreeMap<String, Launch>);
impl Hosts {
    pub fn carrier(mut self, name: &str, launch: Launch) -> Self {
        self.0.insert(name.into(), launch);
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
        let launch = self
            .0
            .get(host)
            .ok_or_else(|| format!("no carrier `{host}`; register it before launching"))?;
        let copy = launch(app, dir)?;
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
