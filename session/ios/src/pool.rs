//! Only durable creation intents and the machine registry authorize device operations.
use exact_apple_tool::build::Product;
use exact_session_host::lease::{now_ms, Claim, Holder, Registry};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

const PREFIX: &str = "exact3-session-pool-v1-";
const LIMIT: usize = 2;
const IDLE_MS: u64 = 600_000;

#[derive(Debug)]
enum TakeError {
    Occupied(String),
    Failed(String),
}

impl From<String> for TakeError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

impl From<&str> for TakeError {
    fn from(message: &str) -> Self {
        Self::Failed(message.into())
    }
}

impl From<TakeError> for String {
    fn from(error: TakeError) -> Self {
        match error {
            TakeError::Occupied(message) | TakeError::Failed(message) => message,
        }
    }
}

trait Simctl {
    fn run(&self, args: &[&str]) -> Result<String, String>;
}
struct Platform;
impl Simctl for Platform {
    fn run(&self, args: &[&str]) -> Result<String, String> {
        exact_apple_tool::run(
            "xcrun",
            &exact_apple_tool::strings(&[&["simctl"], args].concat()),
        )
        .map_err(|e| e.to_string())
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Row {
    name: String,
    id: String,
    app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    alternate: Option<String>,
    container: Option<PathBuf>,
    idle: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    disposable: bool,
}
impl Row {
    fn resource(&self) -> String {
        format!("simulator:pool:{}", self.id)
    }
}
struct Pool<B> {
    root: PathBuf,
    registry: Registry,
    sim: B,
}
impl Pool<Platform> {
    fn machine() -> Result<Self, String> {
        let home =
            std::env::var_os("HOME").ok_or("HOME is absent; set it to locate simulator leases")?;
        Ok(Self {
            root: PathBuf::from(home).join(".cache/exact3/simulator-pool-v1"),
            registry: Registry::machine()?,
            sim: Platform,
        })
    }
}
impl<B: Simctl> Pool<B> {
    fn lock(&self) -> Result<File, String> {
        fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.root.join("lock"))
            .map_err(|e| e.to_string())?;
        file.lock().map_err(|e| e.to_string())?;
        Ok(file)
    }
    fn path(&self, row: &Row) -> PathBuf {
        self.root.join(format!("{}.json", row.name))
    }
    fn save(&self, row: &Row) -> Result<(), String> {
        let next = self.path(row).with_extension("next");
        fs::write(&next, serde_json::to_vec(row).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        fs::rename(next, self.path(row)).map_err(|e| e.to_string())
    }
    fn rows(&self) -> Result<Vec<Row>, String> {
        let mut rows = vec![];
        for entry in fs::read_dir(&self.root).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().is_some_and(|e| e == "json") {
                let row: Row = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
                    .map_err(|e| {
                        format!("invalid simulator ownership: {e}; repair the pool record")
                    })?;
                if !row.name.starts_with(PREFIX) || self.path(&row) != path {
                    return Err(
                        "simulator ownership name is invalid; repair the pool record".into(),
                    );
                }
                rows.push(row);
            }
        }
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(rows)
    }
    fn devices(&self) -> Result<Value, String> {
        serde_json::from_str(&self.sim.run(&["list", "devices", "-j"])?).map_err(|e| e.to_string())
    }
    fn device<'a>(&self, row: &Row, list: &'a Value) -> Result<Option<&'a Value>, String> {
        // A test device may only be reaped after its creation returned an id.
        if row.disposable && row.id.is_empty() {
            return Ok(None);
        }
        let found = list["devices"]
            .as_object()
            .ok_or("simulator list has no devices")?
            .values()
            .filter_map(Value::as_array)
            .flatten()
            .find(|d| {
                if row.id.is_empty() {
                    d["name"] == row.name
                } else {
                    d["udid"] == row.id
                }
            });
        if found.is_some_and(|d| d["name"] != row.name) || !row.name.starts_with(PREFIX) {
            return Err(
                "simulator ownership differs from its creation intent; inspect the pool record"
                    .into(),
            );
        }
        Ok(found)
    }
    fn clean(&self, row: &mut Row) -> Result<(), String> {
        for app in row.app.clone().into_iter().chain(row.alternate.clone()) {
            // A crash can precede install or follow uninstall. Only an absent app is benign.
            match self.sim.run(&["get_app_container", &row.id, &app, "data"]) {
                Ok(path) => {
                    let path = PathBuf::from(path);
                    self.container(row, &path)?;
                    row.container = Some(path);
                    self.save(row)?;
                    self.sim.run(&["uninstall", &row.id, &app])?;
                }
                Err(e) if e.contains("No such file or directory") => {}
                Err(e) => return Err(e),
            }
            if let Some(path) = &row.container {
                self.container(row, path)?;
                if path.exists() {
                    fs::remove_dir_all(path).map_err(|e| e.to_string())?;
                }
            }
        }
        if row.app.is_some() {
            self.sim.run(&["keychain", &row.id, "reset"])?;
            self.sim.run(&["pbcopy", &row.id])?;
            row.app = None;
            row.alternate = None;
            row.container = None;
            self.save(row)?;
        }
        Ok(())
    }
    fn container(&self, row: &Row, path: &Path) -> Result<(), String> {
        let suffix = format!("{}/data/Containers/Data/Application/", row.id);
        if !path.is_absolute()
            || !path.to_string_lossy().contains(&suffix)
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(
                "app container is outside the leased simulator; inspect its ownership".into(),
            );
        }
        Ok(())
    }
    fn delete(&self, row: &Row, device: &Value) -> Result<(), String> {
        let mut row = row.clone();
        row.id = device["udid"]
            .as_str()
            .ok_or("simulator id is missing")?
            .into();
        let _claim = self.registry.claim(
            &row.resource(),
            Holder::current("pool-cleanup", &self.root)?,
            None,
        )?;
        if device["state"] == "Booted" {
            self.sim.run(&["shutdown", &row.id])?;
        }
        self.sim.run(&["delete", &row.id])?;
        fs::remove_file(self.path(&row)).map_err(|e| e.to_string())
    }
    fn take(
        &self,
        holder: Holder,
        app: &str,
        now: u64,
        disposable: bool,
        mut stage: impl FnMut(&str) -> Result<(), String>,
    ) -> Result<(Row, Claim), TakeError> {
        let _lock = self.lock()?;
        let list = self.devices()?;
        let leases = self.registry.list()?;
        let mut free = vec![];
        let mut count = 0;
        let mut busy = vec![];
        for mut row in self.rows()? {
            let Some(device) = self.device(&row, &list)? else {
                fs::remove_file(self.path(&row)).map_err(|e| e.to_string())?;
                continue;
            };
            if row.id.is_empty() {
                row.id = device["udid"]
                    .as_str()
                    .ok_or("simulator id is missing")?
                    .into();
                self.save(&row)?;
            }
            if let Some(lease) = leases
                .iter()
                .find(|l| l.resource == row.resource() && l.alive)
            {
                busy.push(lease.contention());
                count += 1;
            } else if row.disposable || row.idle != 0 && now.saturating_sub(row.idle) >= IDLE_MS {
                self.delete(&row, device)?;
            } else {
                if !disposable {
                    free.push((row, device.clone()));
                }
                count += 1;
            }
        }
        // An idle record is clean; prefer it to any interrupted boot or dirty holder.
        free.sort_by_key(|(r, d)| u8::from(r.idle == 0) + 2 * u8::from(d["state"] != "Booted"));
        let (mut row, booted) = if let Some((row, device)) = free.into_iter().next() {
            let booted = device["state"] == "Booted";
            (row, booted)
        } else {
            if count >= LIMIT {
                if busy.is_empty() {
                    return Err(format!(
                        "simulator pool limit {LIMIT}: idle devices remain; wait for their cleanup before requesting a disposable device"
                    ).into());
                }
                return Err(TakeError::Occupied(format!(
                    "simulator pool limit {LIMIT}: {}; close existing iOS hosts to free a device slot",
                    busy.join("; ")
                )));
            }
            let mut row = Row {
                name: format!("{PREFIX}{}-{now}-{count}", std::process::id()),
                id: String::new(),
                app: None,
                alternate: None,
                container: None,
                idle: 0,
                disposable,
            };
            let (runtime, device) = list["devices"]
                .as_object()
                .ok_or("simulator list is missing")?
                .iter()
                .filter(|(r, _)| r.contains("iOS"))
                .find_map(|(r, d)| {
                    d.as_array()?
                        .iter()
                        .find(|d| d["isAvailable"] != false)
                        .map(|d| (r, d))
                })
                .ok_or("no available iOS simulator; install an iOS runtime in Xcode")?;
            let model = device["deviceTypeIdentifier"]
                .as_str()
                .ok_or("simulator model is missing")?;
            stage("simulator create")?;
            // Persist the unique creation name before the SDK can create a device.
            self.save(&row)?;
            row.id = self.sim.run(&["create", &row.name, model, runtime])?;
            self.save(&row)?;
            (row, false)
        };
        let claim = self.registry.claim(&row.resource(), holder, None)?;
        if !booted {
            if row.app.is_some() {
                self.sim.run(&["erase", &row.id])?;
            }
            stage("simulator boot")?;
            self.sim.run(&["boot", &row.id])?;
        }
        // Only assignment or a cleaned idle record witnesses a completed boot.
        if !booted || row.app.is_none() && row.idle == 0 {
            stage("simulator bootstatus")?;
            self.sim.run(&["bootstatus", &row.id, "-b"])?;
        }
        self.clean(&mut row)?;
        row.app = Some(app.into());
        row.idle = 0;
        self.save(&row)?;
        Ok((row, claim))
    }
    fn release(&self, row: &mut Row, claim: &mut Claim, now: u64) -> Result<(), String> {
        let _lock = self.lock()?;
        let list = self.devices()?;
        let device = self
            .device(row, &list)?
            .ok_or("leased simulator is missing; inspect its ownership")?;
        if row.disposable {
            claim.release()?;
            self.delete(row, device)?;
        } else {
            self.clean(row)?;
            row.idle = now;
            self.save(row)?;
            claim.release()?;
        }
        let live = self
            .registry
            .list()?
            .iter()
            .any(|l| l.resource.starts_with("simulator:pool:") && l.alive);
        for row in self.rows()? {
            if !live || row.idle != 0 && now.saturating_sub(row.idle) >= IDLE_MS {
                if let Some(device) = self.device(&row, &list)? {
                    self.delete(&row, device)?;
                }
            }
        }
        Ok(())
    }
}

pub(super) struct Device {
    pub id: String,
    pool: Pool<Platform>,
    row: Row,
    claim: Claim,
    pids: Vec<i32>,
    closed: bool,
}
impl Device {
    pub fn lease(
        holder: Holder,
        app: &str,
        disposable: bool,
        stage: impl FnMut(&str) -> Result<(), String>,
    ) -> Result<Self, String> {
        let pool = Pool::machine()?;
        #[cfg(not(test))]
        let taken = pool.take(holder, app, now_ms(), disposable, stage);
        #[cfg(test)]
        let taken = {
            let mut stage = stage;
            tests::take_with_hourly_wait(|| {
                pool.take(holder.clone(), app, now_ms(), disposable, &mut stage)
            })
        };
        let (row, claim) = taken?;
        Ok(Self {
            id: row.id.clone(),
            pool,
            row,
            claim,
            pids: vec![],
            closed: false,
        })
    }
    pub fn install(&mut self, product: &Product) -> Result<(), String> {
        if self.row.app.as_ref() != Some(&product.identifier)
            && self.row.alternate.as_ref() != Some(&product.identifier)
        {
            if self.row.alternate.is_some() {
                return Err(
                    "the lease holds two bundle slots; retire the edit before installing".into(),
                );
            }
            let _lock = self.pool.lock()?;
            self.row.alternate = Some(product.identifier.clone());
            self.pool.save(&self.row)?;
        }
        self.pool
            .sim
            .run(&[
                "install",
                &self.id,
                product.bundle.to_str().ok_or("bundle is not UTF-8")?,
            ])
            .map(|_| ())
    }
    pub fn uninstall(&mut self, identifier: &str, pid: i32) -> Result<(), String> {
        if ![&self.row.app, &self.row.alternate]
            .into_iter()
            .any(|app| app.as_deref() == Some(identifier))
        {
            return Err(
                "bundle is outside the leased simulator slots; inspect its ownership".into(),
            );
        }
        self.pool.sim.run(&["uninstall", &self.id, identifier])?;
        self.pids.retain(|&p| p != pid);
        Ok(())
    }
    pub fn ensure_uninstalled(&mut self, identifier: &str, pid: i32) -> Result<(), String> {
        match self.uninstall(identifier, pid) {
            Ok(()) => Ok(()),
            Err(error) => {
                match self
                    .pool
                    .sim
                    .run(&["get_app_container", &self.id, identifier, "data"])
                {
                    Err(absent) if absent.contains("No such file or directory") => {
                        self.pids.retain(|&p| p != pid);
                        Ok(())
                    }
                    _ => Err(error),
                }
            }
        }
    }
    pub fn live(&self, pid: i32) -> Result<(), String> {
        if self.pids.contains(&pid)
            && exact_session_host::lease::process_identity(pid as u32)?.is_some()
        {
            Ok(())
        } else {
            Err("the recorded process has exited".into())
        }
    }
    #[cfg(test)]
    pub fn documents(&self, product: &Product) -> Result<PathBuf, String> {
        self.pool
            .sim
            .run(&["get_app_container", &self.id, &product.identifier, "data"])
            .map(|p| PathBuf::from(p).join("Documents"))
    }
    fn launch(&self, identifier: &str, args: &[&str]) -> Result<i32, String> {
        let output = self
            .pool
            .sim
            .run(&[&["launch", &self.id, identifier], args].concat())?;
        output
            .rsplit(':')
            .next()
            .ok_or("launch returned no PID")?
            .trim()
            .parse()
            .map_err(|_| "launch returned an invalid PID".into())
    }
    pub fn start(&mut self, product: &Product, args: &[&str]) -> Result<i32, String> {
        let pid = self.launch(&product.identifier, args)?;
        self.pids.push(pid);
        Ok(pid)
    }
    pub fn foreground(&mut self, identifier: &str, pid: i32, args: &[&str]) -> Result<(), String> {
        self.live(pid)?;
        let resumed = self.launch(identifier, args)?;
        if resumed == pid {
            return self.live(pid);
        }
        self.pids.push(resumed);
        self.stop(resumed)?;
        Err("the previous process exited before it could return to the foreground".into())
    }
    pub fn stop(&mut self, pid: i32) -> Result<(), String> {
        let index = self
            .pids
            .iter()
            .position(|p| *p == pid)
            .ok_or("refusing to stop an unrecorded PID")?;
        exact_apple_tool::terminate(pid).map_err(|e| e.to_string())?;
        self.pids.remove(index);
        Ok(())
    }
    pub fn delete(&mut self) -> Result<(), String> {
        self.pool
            .release(&mut self.row, &mut self.claim, now_ms())?;
        self.pids.clear(); // Uninstall ends the host; a future PID reuse carries no authority.
        self.closed = true;
        Ok(())
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.delete();
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
