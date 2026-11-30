//! Machine resources have one registry across worktrees (LLP 1172.025 A7).
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

pub fn now_ms() -> u64 {
    SystemTime::UNIX_EPOCH
        .elapsed()
        .expect("clock after epoch")
        .as_millis() as u64
}

/// The process start identity distinguishes a reused process id from a live holder.
pub fn process_identity(pid: u32) -> Result<Option<String>, String> {
    let out = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "lstart="])
        .output()
        .map_err(|e| format!("cannot inspect lease holder: {e}; restore ps"))?;
    let text = String::from_utf8(out.stdout)
        .map_err(|e| e.to_string())?
        .trim()
        .to_string();
    if !out.status.success() && out.status.code() != Some(1) {
        return Err("cannot inspect lease holder; check ps".into());
    }
    Ok((out.status.success() && !text.is_empty()).then_some(text))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    pub session: String,
    pub app: String,
    pub pid: u32,
    pub process: String,
}
impl Holder {
    pub fn current(session: &str, app: &Path) -> Result<Self, String> {
        let pid = std::process::id();
        let process = process_identity(pid)?.ok_or("cannot identify lease holder; check ps")?;
        Ok(Self {
            session: session.into(),
            app: app.display().to_string(),
            pid,
            process,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lease {
    pub resource: String,
    pub holder: Holder,
    pub taken_at_ms: u64,
    pub expires_at_ms: Option<u64>,
    pub alive: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Stored {
    #[serde(flatten)]
    lease: Lease,
    token: String,
}
impl Lease {
    fn alive(&mut self) -> Result<(), String> {
        self.alive = process_identity(self.holder.pid)?.as_ref() == Some(&self.holder.process);
        Ok(())
    }
    pub fn contention(&self) -> String {
        let wait = self.expires_at_ms.map_or("until released".into(), |t| {
            format!("{} ms to expiry", t.saturating_sub(now_ms()))
        });
        format!(
            "{} held by session {} ({}, pid {}); wait {wait}",
            self.resource, self.holder.session, self.holder.app, self.holder.pid
        )
    }
}

#[derive(Clone)]
pub struct Registry(PathBuf);
impl Registry {
    pub fn at(root: PathBuf) -> Self {
        Self(root)
    }
    pub fn machine() -> Result<Self, String> {
        let home =
            std::env::var_os("HOME").ok_or("HOME is absent; set it to locate machine leases")?;
        Ok(Self(PathBuf::from(home).join(".cache/exact3/leases")))
    }
    fn lock(&self) -> io::Result<File> {
        fs::create_dir_all(&self.0)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.0.join("lock"))?;
        file.lock()?;
        Ok(file)
    }
    fn path(&self, resource: &str) -> PathBuf {
        let key = resource.bytes().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        });
        self.0.join(format!("{key:016x}.json"))
    }
    fn read(path: &Path) -> Result<Stored, String> {
        let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("{}: {e}; repair this lease", path.display()))
    }
    fn read_live(path: &Path) -> Result<Stored, String> {
        let mut record = Self::read(path)?;
        record.lease.alive()?;
        Ok(record)
    }
    pub fn list(&self) -> Result<Vec<Lease>, String> {
        let _lock = self.lock().map_err(|e| e.to_string())?;
        let mut leases = vec![];
        for entry in fs::read_dir(&self.0).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().is_some_and(|e| e == "json") {
                leases.push(Self::read_live(&path)?.lease);
            }
        }
        leases.sort_by(|a, b| a.resource.cmp(&b.resource));
        Ok(leases)
    }
    pub fn claim(
        &self,
        resource: &str,
        holder: Holder,
        ttl_ms: Option<u64>,
    ) -> Result<Claim, String> {
        let _lock = self.lock().map_err(|e| e.to_string())?;
        let path = self.path(resource);
        let reclaimed = path.exists();
        if reclaimed {
            let old = Self::read_live(&path)?.lease;
            if old.resource != resource {
                return Err("lease key collision; use another resource name".into());
            }
            if old.alive && old.expires_at_ms.is_none_or(|t| t > now_ms()) {
                return Err(old.contention());
            }
        }
        let taken_at_ms = now_ms();
        let token = format!("{}-{:?}", std::process::id(), SystemTime::now());
        let lease = Lease {
            resource: resource.into(),
            holder,
            taken_at_ms,
            expires_at_ms: ttl_ms.map(|t| taken_at_ms.saturating_add(t)),
            alive: true,
        };
        let lease = Stored { lease, token };
        let next = path.with_extension("next");
        fs::write(
            &next,
            serde_json::to_vec(&lease).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        fs::rename(next, path).map_err(|e| e.to_string())?;
        Ok(Claim {
            registry: self.clone(),
            lease,
            reclaimed,
            released: false,
        })
    }
}

/// Release compares the ownership token under the same lock as claim and reclaim.
pub struct Claim {
    registry: Registry,
    lease: Stored,
    pub reclaimed: bool,
    released: bool,
}
impl Claim {
    pub fn resource(&self) -> &str {
        &self.lease.lease.resource
    }

    pub fn is_released(&self) -> bool {
        self.released
    }

    pub fn release(&mut self) -> Result<(), String> {
        if self.released {
            return Ok(());
        }
        let _lock = self.registry.lock().map_err(|e| e.to_string())?;
        let path = self.registry.path(&self.lease.lease.resource);
        if path.exists() && Registry::read(&path)?.token == self.lease.token {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        self.released = true;
        Ok(())
    }
}
impl Drop for Claim {
    fn drop(&mut self) {
        let _ = self.release();
    }
}
