//! A live OS lock cannot be stolen when its descriptive lease expires.
use crate::{read_json, write_json};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize)]
struct Holder {
    pid: u32,
    expires: u64,
}

pub(crate) struct Lease {
    _file: File,
    holder: PathBuf,
    expires: u64,
}

fn now() -> Result<u64, String> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs())
}

impl Lease {
    pub(crate) fn acquire(path: &Path, lifetime: Duration) -> Result<Self, String> {
        fs::create_dir_all(path.parent().ok_or("lock needs a parent directory")?)
            .map_err(|e| e.to_string())?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| e.to_string())?;
        let holder = path.with_extension("holder.json");
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
                let description = read_json::<Holder>(&holder)?
                    .map(|h| format!("holder PID {}, expiry {}", h.pid, h.expires))
                    .unwrap_or_else(|| "holder is acquiring the lease".into());
                return Err(format!("lock busy ({description}); retry after the holder exits; an expired live lock is never stolen"));
            }
        }
        #[cfg(not(unix))]
        return Err("leases require a Unix host".into());
        let expires = now()?.saturating_add(lifetime.as_secs());
        write_json(&holder, &Holder { pid: std::process::id(), expires })?;
        Ok(Self { _file: file, holder, expires })
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if now()? >= self.expires {
            return Err("lease expired; retry the operation with a fresh lease".into());
        }
        Ok(())
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.holder);
        // A concurrent fork can briefly inherit this open-file description before exec.
        // Explicit unlock releases our lease even while that duplicate is still open.
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            unsafe {
                libc::flock(self._file.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }
}
