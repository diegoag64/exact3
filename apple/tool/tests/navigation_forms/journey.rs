#[path = "observer.rs"]
mod observer;
pub use observer::install;

use exact_apple_tool::{root, Result};
use serde_json::json;
use std::{
    fs::{self, File},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub fn check(device: &str, profiles: &[(&str, &str)], out: &Path) -> Result<()> {
    if profiles.is_empty() {
        return Err("no Navigation and Forms publication could be installed".into());
    }
    created(fs::create_dir_all(out))?;
    if profiles.iter().any(|(name, _)| {
        name.starts_with("back-") || name.starts_with("frames-") || name.starts_with("guard-only-")
    }) {
        exact_apple_tool::run(
            "xcrun",
            &[
                "swiftc".into(),
                "-parse-as-library".into(),
                root()
                    .join("apple/tool/tests/navigation_forms/BackFrames.swift")
                    .display()
                    .to_string(),
                "-o".into(),
                out.join("BackFrames").display().to_string(),
            ],
        )?;
    }
    let mut replies = Replies::start(device, out, profiles)?;
    let log = observer::observe(
        device,
        out,
        concat!(
            include_str!("Observe.swift"),
            include_str!("GuardOnly.swift")
        ),
        "NAVIGATION FORMS ",
    )?;
    replies.running()?;
    for (name, _) in profiles {
        if name.starts_with("guard-only-") {
            let prefix = format!("NAVIGATION FORMS GUARD ONLY {name}:");
            let rows = log
                .lines()
                .filter(|line| line.trim_start().starts_with(&prefix))
                .count();
            if rows != 1 {
                return Err(format!("{name}: expected one Back result, saw {rows}").into());
            }
        }
        if !matches!(*name, "development" | "release") {
            continue;
        }
        for leg in 'a'..='l' {
            let prefix = format!("NAVIGATION FORMS {name} {leg} ");
            let rows = log
                .lines()
                .filter(|line| line.trim_start().starts_with(&prefix))
                .count();
            if rows != 1 {
                return Err(
                    format!("{name} leg {leg}: expected one XCTest result, saw {rows}").into(),
                );
            }
        }
    }
    Ok(())
}

fn created<T>(result: std::io::Result<T>) -> Result<T> {
    result.map_err(|error| error.to_string().into())
}

struct Replies(Child);

impl Replies {
    fn start(device: &str, out: &Path, profiles: &[(&str, &str)]) -> Result<Self> {
        let log = out.join("replies.log");
        let stdout = created(File::create(&log))?;
        let stderr = created(stdout.try_clone())?;
        let workspace = root();
        let profiles: Vec<_> = profiles
            .iter()
            .map(|(name, identifier)| json!({ "name": name, "identifier": identifier }))
            .collect();
        let mut server = Self(created(
            Command::new("bun")
                .arg(workspace.join("apple/tool/tests/navigation_forms/replies.mjs"))
                .arg(workspace.join("apps/navigation-forms"))
                .arg(json!(profiles).to_string())
                .arg(workspace.join("apple/awaited.toml"))
                .arg(device)
                .arg(out)
                .stdin(Stdio::null())
                .stdout(stdout)
                .stderr(stderr)
                .spawn(),
        )?);
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let output = created(fs::read_to_string(&log))?;
            if output.contains("Navigation and Forms replies listening on 43189") {
                server.running()?;
                return Ok(server);
            }
            if server.0.try_wait().map_err(|e| e.to_string())?.is_some() || Instant::now() >= until
            {
                return Err(format!(
                    "reply server did not bind the Contract's loopback port 43189: {output}"
                )
                .into());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    fn running(&mut self) -> Result<()> {
        match created(self.0.try_wait())? {
            None => Ok(()),
            Some(status) => Err(format!("reply server exited during the journey: {status}").into()),
        }
    }
}

impl Drop for Replies {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
