use crate::{build::Product, root, run, sdk_tool, strings, Failure, Result, SUITE};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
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

/// Owns only the simulator it creates and the PIDs it launches on that device.
pub struct Simulator {
    pub id: String,
    pids: Vec<i32>,
}

impl Simulator {
    pub fn create() -> Result<Self> {
        Self::named(&format!("applier-{}", std::process::id()))
    }
    pub fn named(session: &str) -> Result<Self> {
        let list: Value = serde_json::from_str(&sdk_tool(
            "xcrun",
            &strings(&["simctl", "list", "devices", "available", "-j"]),
        )?)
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
        let name = format!("exact3-{session}");
        let id = sdk_tool(
            "xcrun",
            &strings(&["simctl", "create", &name, model, runtime]),
        )?;
        let simulator = Self {
            id,
            pids: Vec::new(),
        };
        sdk_tool("xcrun", &strings(&["simctl", "boot", &simulator.id]))?;
        run(
            "xcrun",
            &strings(&["simctl", "bootstatus", &simulator.id, "-b"]),
        )?;
        Ok(simulator)
    }

    fn stop_all(&mut self) {
        for pid in std::mem::take(&mut self.pids) {
            let _ = crate::terminate(pid);
        }
    }
    pub fn delete(&mut self) -> Result<()> {
        self.stop_all();
        sdk_tool("xcrun", &strings(&["simctl", "shutdown", &self.id]))?;
        sdk_tool("xcrun", &strings(&["simctl", "delete", &self.id]))?;
        Ok(())
    }
    pub fn install(&self, product: &Product) -> Result<()> {
        sdk_tool(
            "xcrun",
            &strings(&[
                "simctl",
                "install",
                &self.id,
                &product.bundle.display().to_string(),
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
        sdk_tool("xcrun", &strings(&["simctl", "shutdown", &self.id]))?;
        sdk_tool("xcrun", &strings(&["simctl", "boot", &self.id]))?;
        sdk_tool("xcrun", &strings(&["simctl", "bootstatus", &self.id, "-b"]))?;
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
        let _ = run("xcrun", &strings(&["simctl", "shutdown", &self.id]));
        let _ = run("xcrun", &strings(&["simctl", "delete", &self.id]));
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
