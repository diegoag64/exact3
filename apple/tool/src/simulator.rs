use crate::{build::Product, root, run, sdk_tool, strings, Failure, Result, SUITE};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Seek},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        mpsc::{self, Receiver},
        Mutex,
    },
    time::{Duration, Instant, SystemTime},
};

/// The app's entry events, its refusal line, and the system's request to confirm an open.
const EVENTS: &str = "subsystem == \"org.exact.skeleton\" OR eventMessage BEGINSWITH \"Exact refused\" OR (process == \"SpringBoard\" AND eventMessage CONTAINS \"Received request to activate alertItem\")";

/// One event observed while a URL was opened.
#[derive(Debug)]
pub enum Seen {
    /// The app logged this JSON event, from this PID.
    App(Value, i32),
    /// The app logged a refusal line.
    Refusal(String),
    /// SpringBoard presented this alert before the app was called.
    SystemAlert(String),
}

/// A log stream on the simulator, started before the action it observes.
pub struct Events {
    child: Child,
    lines: Receiver<String>,
}

impl Events {
    /// Waits for the next event, bounded by a timeout that names what it waited for.
    pub fn next(&self, until: Instant, waiting_for: &str) -> Result<Seen> {
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let line = self
                .lines
                .recv_timeout(left)
                .map_err(|_| format!("no {waiting_for} was logged before the timeout"))?;
            let Ok(event) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let message = event["eventMessage"].as_str().unwrap_or_default();
            if event["subsystem"] == "org.exact.skeleton" {
                let pid = event["processID"].as_i64().unwrap_or(0) as i32;
                let value = serde_json::from_str(message)
                    .map_err(|e| format!("app event is not JSON ({e}): {message}"))?;
                return Ok(Seen::App(value, pid));
            }
            if message.starts_with("Exact refused") {
                return Ok(Seen::Refusal(message.into()));
            }
            if message.contains("alertItem") {
                return Ok(Seen::SystemAlert(message.into()));
            }
        }
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The simulator commands used by a lease must end even when CoreSimulator stalls.
pub fn simctl(args: &[&str]) -> Result<String> {
    let seconds = if args.first() == Some(&"bootstatus") {
        90
    } else {
        30
    };
    let mut command = Command::new("xcrun");
    command.arg("simctl").args(args).current_dir(root());
    simctl_until(command, &args.join(" "), Duration::from_secs(seconds))
}

fn simctl_until(mut command: Command, stage: &str, limit: Duration) -> Result<String> {
    let stamp = SystemTime::UNIX_EPOCH
        .elapsed()
        .map_err(|e| e.to_string())?
        .as_nanos();
    let capture = |stream| -> Result<fs::File> {
        let thread = std::thread::current().id();
        let path = std::env::temp_dir().join(format!(
            "exact-simctl-{}-{thread:?}-{stamp}-{stream}",
            std::process::id()
        ));
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| format!("capture simctl {stage}: {e}"))?;
        fs::remove_file(path).map_err(|e| format!("unlink simctl {stage} capture: {e}"))?;
        Ok(file)
    };
    let mut stdout = capture("stdout")?;
    let mut stderr = capture("stderr")?;
    let mut child = command
        .stdout(stdout.try_clone().map_err(|e| e.to_string())?)
        .stderr(stderr.try_clone().map_err(|e| e.to_string())?)
        .spawn()
        .map_err(|e| {
            Failure::environment(format!("cannot start simctl {stage}: {e}; check Xcode"))
        })?;
    let status = wait_for_simctl(&mut child, stage, limit)?;
    let read = |file: &mut fs::File| {
        let mut bytes = Vec::new();
        file.rewind()
            .and_then(|_| file.read_to_end(&mut bytes))
            .map_err(|e| format!("read simctl {stage}: {e}"))?;
        Ok::<_, String>(bytes)
    };
    let stdout = read(&mut stdout)?;
    if !status.success() {
        return Err(Failure::Internal(format!(
            "simctl {stage} refused ({status}):\n{}\n{}",
            String::from_utf8_lossy(&stdout),
            String::from_utf8_lossy(&read(&mut stderr)?)
        )));
    }
    Ok(String::from_utf8_lossy(&stdout).trim().into())
}

fn wait_for_simctl(
    child: &mut Child,
    stage: &str,
    limit: Duration,
) -> Result<std::process::ExitStatus> {
    let until = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            result => {
                let killed = child.kill();
                child
                    .wait()
                    .map_err(|e| format!("reap simctl {stage}: {e}"))?;
                if let Err(error) = result {
                    return Err(format!("inspect simctl {stage}: {error}").into());
                }
                if let Err(error) = killed {
                    if error.kind() != std::io::ErrorKind::InvalidInput {
                        return Err(format!("stop stalled simctl {stage}: {error}").into());
                    }
                }
                return Err(Failure::environment(format!(
                    "simctl {stage} exceeded its {limit:?} deadline; inspect CoreSimulator"
                )));
            }
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_simctl_wait_is_killed_and_reaped_at_the_deadline() {
        let mut child = Command::new("/bin/sh")
            .args([
                "-c",
                "kill -STOP $$; exec /usr/bin/xcrun simctl list devices -j",
            ])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let limit = Duration::from_millis(100);
        let before = Instant::now();
        let error = wait_for_simctl(&mut child, "bootstatus seeded-device -b", limit).unwrap_err();
        assert!(before.elapsed() < Duration::from_secs(5));
        assert!(
            error
                .to_string()
                .contains("bootstatus seeded-device -b exceeded its 100ms deadline"),
            "{error}"
        );
        assert!(child.try_wait().unwrap().is_some());
        assert!(exact_session_host::lease::process_identity(pid)
            .unwrap()
            .is_none());
    }
}

/// Delete a device this caller owns, including one whose boot failed.
pub fn dispose(id: &str) -> Result<()> {
    let shutdown = simctl(&["shutdown", id]);
    simctl(&["delete", id])
        .map(drop)
        .map_err(|delete| match shutdown {
            Ok(_) => delete,
            Err(shutdown) => format!("{shutdown}; {delete}").into(),
        })
}

/// Owns only the simulator it creates and the PIDs it launches on that device.
pub struct Simulator {
    pub id: String,
    pids: Vec<i32>,
    bundles: Mutex<Vec<PathBuf>>,
    name: String,
    model: String,
    runtime: String,
}

impl Simulator {
    pub fn create() -> Result<Self> {
        Self::named(&format!("applier-{}", std::process::id()))
    }
    pub fn named(session: &str) -> Result<Self> {
        let list: Value = serde_json::from_str(&simctl(&["list", "devices", "available", "-j"])?)
            .map_err(|e| e.to_string())?;
        let (runtime, devices) = list["devices"]
            .as_object()
            .ok_or("simulator device list is missing")?
            .iter()
            .filter(|(name, _)| name.contains("iOS"))
            .find(|(_, rows)| rows.as_array().is_some_and(|a| !a.is_empty()))
            .ok_or_else(|| {
                Failure::environment("no available iOS simulator; install an iOS runtime in Xcode")
            })?;
        let model = devices[0]["deviceTypeIdentifier"]
            .as_str()
            .ok_or("simulator model is missing")?;
        let mut simulator = Self {
            id: String::new(),
            pids: Vec::new(),
            bundles: Mutex::new(Vec::new()),
            name: format!("exact3-{session}"),
            model: model.into(),
            runtime: runtime.into(),
        };
        simulator.fresh_boot(2)?;
        Ok(simulator)
    }

    fn boot(&self) -> Result<()> {
        simctl(&["boot", &self.id])?;
        simctl(&["bootstatus", &self.id, "-b"])?;
        Ok(())
    }

    fn fresh_boot(&mut self, attempts: usize) -> Result<()> {
        for attempt in 1..=attempts {
            self.id = simctl(&["create", &self.name, &self.model, &self.runtime])?;
            let Err(error) = self.boot() else {
                return Ok(());
            };
            self.discard()
                .map_err(|cleanup| format!("{error}; cleanup failed: {cleanup}"))?;
            if attempt == attempts {
                return Err(error);
            }
        }
        unreachable!("the second attempt returns")
    }

    fn discard(&mut self) -> Result<()> {
        if !self.id.is_empty() {
            dispose(&self.id)?;
            self.id.clear();
        }
        Ok(())
    }

    fn stop_all(&mut self) {
        for pid in std::mem::take(&mut self.pids) {
            let _ = crate::terminate(pid);
        }
    }
    pub fn delete(&mut self) -> Result<()> {
        self.stop_all();
        self.discard()
    }

    pub fn install(&self, product: &Product) -> Result<()> {
        self.install_bundle(&product.bundle)?;
        let mut bundles = self
            .bundles
            .lock()
            .map_err(|_| "simulator bundle list was interrupted")?;
        if !bundles.contains(&product.bundle) {
            bundles.push(product.bundle.clone());
        }
        Ok(())
    }

    fn install_bundle(&self, bundle: &std::path::Path) -> Result<()> {
        sdk_tool(
            "xcrun",
            &strings(&[
                "simctl",
                "install",
                &self.id,
                bundle.to_str().ok_or("bundle path is not UTF-8")?,
            ]),
        )?;
        Ok(())
    }

    /// Launches with these arguments and records the PID; it does not wait for the app.
    pub fn start(&mut self, product: &Product, arguments: &[&str]) -> Result<i32> {
        let mut args = strings(&["simctl", "launch", &self.id, &product.identifier]);
        args.extend(arguments.iter().map(|s| s.to_string()));
        let answer = run("xcrun", &args)?;
        let pid: i32 = answer
            .rsplit(':')
            .next()
            .ok_or("launch returned no PID")?
            .trim()
            .parse()
            .map_err(|_| "launch returned an invalid PID")?;
        self.pids.push(pid);
        Ok(pid)
    }

    /// The app's Documents directory, where it writes its tree documents.
    pub fn documents(&self, product: &Product) -> Result<PathBuf> {
        let directory = sdk_tool(
            "xcrun",
            &strings(&[
                "simctl",
                "get_app_container",
                &self.id,
                &product.identifier,
                "data",
            ]),
        )?;
        Ok(PathBuf::from(directory).join("Documents"))
    }

    /// Launches with a tree request and waits for the tree the app writes.
    pub fn launch(
        &mut self,
        product: &Product,
        name: &str,
        arguments: &[&str],
    ) -> Result<(Value, i32)> {
        let documents = self.documents(product)?;
        for stale in [
            name.to_string(),
            format!("after-{name}"),
            format!("{name}.free"),
        ] {
            if documents.join(&stale).exists() {
                fs::remove_file(documents.join(&stale)).map_err(|e| e.to_string())?;
            }
        }
        let pid = self.start(product, &[&["--tree", name], arguments].concat())?;
        Ok((self.tree(product, name, pid)?, pid))
    }

    /// Waits for the tree document `name` from this PID and keeps a copy as evidence.
    pub fn tree(&self, product: &Product, name: &str, pid: i32) -> Result<Value> {
        self.tree_in(&self.documents(product)?, name, pid)
    }

    /// Reads a checkpoint in a container already resolved for this launch.
    pub fn tree_in(&self, documents: &std::path::Path, name: &str, pid: i32) -> Result<Value> {
        let path = documents.join(name);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) {
            if let Ok(bytes) = fs::read(&path) {
                let value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                let out = root().join("target/skelios/evidence");
                fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                fs::write(out.join(name), bytes).map_err(|e| e.to_string())?;
                return Ok(value);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(Failure::finding(
            format!("PID {pid} wrote no {name} within 30 s; inspect its simulator log"),
            SUITE,
        ))
    }

    /// Lets an app holding two sessions for `name` free the first.
    pub fn free_first(&self, product: &Product, name: &str) -> Result<()> {
        let path = self.documents(product)?.join(format!("{name}.free"));
        fs::write(&path, b"").map_err(|e| format!("write {}: {e}", path.display()).into())
    }

    /// Sets the preferred content size category, which a running app receives as a trait change.
    pub fn content_size(&self, category: &str) -> Result<()> {
        sdk_tool(
            "xcrun",
            &strings(&["simctl", "ui", &self.id, "content_size", category]),
        )
        .map(|_| ())
    }

    /// Streams the app's and the system's events; returns once the stream is filtering.
    pub fn events(&self) -> Result<Events> {
        let mut child = Command::new("xcrun")
            .args([
                "simctl", "spawn", &self.id, "log", "stream", "--style", "ndjson",
            ])
            .args(["--level", "default", "--predicate", EVENTS])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Failure::environment(format!("cannot stream the simulator log: {e}")))?;
        let stdout = child.stdout.take().ok_or("log stream has no output")?;
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(|l| l.ok()) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        let events = Events { child, lines };
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match events.lines.recv_timeout(left) {
                Ok(line) if line.starts_with("Filtering the log data") => return Ok(events),
                Ok(_) => {}
                Err(_) => {
                    return Err(Failure::environment(
                        "the simulator's log stream did not start filtering within 15 s",
                    ))
                }
            }
        }
    }

    pub fn open_url(&self, url: &str) -> Result<()> {
        run("xcrun", &strings(&["simctl", "openurl", &self.id, url]))?;
        Ok(())
    }

    /// Records a PID that a URL launch started on this simulator, so that it can be stopped.
    pub fn adopt(&mut self, pid: i32) {
        if pid > 0 && !self.pids.contains(&pid) {
            self.pids.push(pid);
        }
    }

    /// Stops recorded PIDs and reboots this simulator, dismissing any system alert.
    pub fn restart(&mut self) -> Result<()> {
        self.stop_all();
        simctl(&["shutdown", &self.id])?;
        let Err(error) = self.boot() else {
            return Ok(());
        };
        self.discard()
            .map_err(|cleanup| format!("{error}; cleanup failed: {cleanup}"))?;
        self.fresh_boot(1)?;
        let bundles = self
            .bundles
            .get_mut()
            .map_err(|_| "simulator bundle list was interrupted")?
            .clone();
        for bundle in bundles {
            self.install_bundle(&bundle)?;
        }
        Ok(())
    }

    pub fn stop(&mut self, pid: i32) -> Result<()> {
        let index = self
            .pids
            .iter()
            .position(|p| *p == pid)
            .ok_or("refusing to stop a PID this operation did not launch")?;
        crate::terminate(pid)?;
        self.pids.remove(index);
        Ok(())
    }

    pub fn screenshot(&self, name: &str) -> Result<PathBuf> {
        let path = root().join("target/skelios/evidence").join(name);
        sdk_tool(
            "xcrun",
            &strings(&[
                "simctl",
                "io",
                &self.id,
                "screenshot",
                &path.display().to_string(),
            ]),
        )?;
        Ok(path)
    }
}

impl Drop for Simulator {
    fn drop(&mut self) {
        self.stop_all();
        let _ = self.discard();
    }
}

/// Read leases without touching the devices they name.
pub fn leases(root: &std::path::Path) -> std::result::Result<Vec<Value>, String> {
    let mut leases = vec![];
    for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path().join("lease.json");
        if path.is_file() {
            leases.push(
                serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?,
            )
        }
    }
    Ok(leases)
}

pub fn leases_command() {
    let mut args = std::env::args().skip(1);
    let result = match (args.next().as_deref(), args.next(), args.next()) {
        (Some("leases"), Some(root), None) => leases(std::path::Path::new(&root)),
        _ => Err("use exact-session-ios leases <output-root>".into()),
    };
    match result {
        Ok(leases) => println!("{}", serde_json::to_string(&leases).unwrap()),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
    }
}

pub fn record_lease(
    path: &std::path::Path,
    holder: &str,
    device: Option<&str>,
) -> std::result::Result<(), String> {
    let expires = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs()
        + 3600;
    fs::write(path,serde_json::json!({"holder":holder,"pid":std::process::id(),"expires":expires,"device":device}).to_string()).map_err(|e|e.to_string())
}

pub fn claim_lease(path: &std::path::Path, holder: &str) -> std::result::Result<fs::File, String> {
    let file=fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e|{
        let held=fs::read_to_string(path).unwrap_or_else(|_|"unreadable lease".into());
        format!("lease {}: {e}; holder and expiry: {held}; wait for its expiry or ask its holder to close",path.display())
    })?;
    if let Err(error) = record_lease(path, holder, None) {
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(file)
}
