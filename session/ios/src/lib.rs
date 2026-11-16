//! One development notes app on a simulator created for one session (LLP 1172.025 A2a, A7).
#![forbid(unsafe_code)]
use exact_apple_tool::{
    build::{self, Product},
    simulator::Simulator,
};
use exact_diag::{ids, Applicability, Fix};
use exact_session_host::{About, Answer, Answered, Diagnostic, Host, Record, Revisions};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
pub struct Ios {
    about: About,
    device: Option<Simulator>,
    product: Product,
    pid: i32,
    stream: Option<BufReader<UnixStream>>,
    socket: PathBuf,
    lease: PathBuf,
    at: Revisions,
}
fn refused(message: impl Into<String>) -> Box<Diagnostic> {
    Box::new(
        Diagnostic::new(ids::CLI_INTERNAL, message.into()).fix(Fix::command(
            "Check the iOS host",
            Applicability::None,
            ["exact", "help", "open"],
        )),
    )
}
fn checked<T>(r: exact_apple_tool::Result<T>) -> Result<T, String> {
    r.map_err(|e| e.to_string())
}
impl Ios {
    /// Launch the repository's notes app. Output and the lease live under `root/session`.
    pub fn launch(session: &str, app: &Path, root: &Path) -> Result<Self, String> {
        if session.is_empty()
            || session.len() > 40
            || !session
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err("session id needs 1..40 ASCII letters, digits or hyphens".into());
        }
        if app.canonicalize().map_err(|e| e.to_string())?
            != exact_apple_tool::root().join("apps/notes")
        {
            return Err("the iOS carrier builds apps/notes only; pass its directory".into());
        }
        let out = root.join(session);
        fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        let lease = out.join("lease.json");
        let _held = exact_apple_tool::simulator::claim_lease(&lease, session)?;
        let mut stage = Instant::now();
        let mut mark = |name| {
            eprintln!("iOS {name}: {:.3}s", stage.elapsed().as_secs_f64());
            stage = Instant::now();
        };
        let result = (|| {
            checked(build::prebuild_resident())?;
            let product = checked(build::build_resident(session, &out))?;
            mark("build");
            let device = checked(Simulator::named(session))?;
            mark("device");
            exact_apple_tool::simulator::record_lease(&lease, session, Some(&device.id))?;
            let socket = PathBuf::from(format!("/tmp/ex3-ios-{session}.sock"));
            if socket.exists() {
                return Err(format!(
                    "socket {} already exists; inspect its lease",
                    socket.display()
                ));
            }
            checked(device.install(&product))?;
            mark("install");
            let mut host = Self {
                about: About {
                    host: "ios".into(),
                    platform: Some("ios".into()),
                    refuses: vec!["set-token".into()],
                },
                device: Some(device),
                product,
                pid: 0,
                stream: None,
                socket,
                lease: lease.clone(),
                at: Revisions::default(),
            };
            host.start()?;
            mark("launch");
            Ok(host)
        })();
        if result.is_err() {
            let _ = fs::remove_file(lease);
        }
        result
    }
    fn start(&mut self) -> Result<(), String> {
        self.start_with("")
    }
    fn start_with(&mut self, seed: &str) -> Result<(), String> {
        self.pid = checked(
            self.device.as_mut().ok_or("device closed")?.start(
                &self.product,
                &[
                    "--host-seed",
                    seed,
                    "--host-witness",
                    self.lease
                        .with_file_name("witness")
                        .to_str()
                        .ok_or("witness path is not UTF-8")?,
                    "--host-socket",
                    self.socket.to_str().ok_or("socket is not UTF-8")?,
                ],
            ),
        )?;
        let until = Instant::now() + Duration::from_secs(30);
        let stream = loop {
            match UnixStream::connect(&self.socket) {
                Ok(s) => break s,
                Err(e) if Instant::now() >= until => {
                    return Err(format!(
                        "listener did not connect: {e}; inspect the app log"
                    ))
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_secs(15)))
            .map_err(|e| e.to_string())?;
        self.stream = Some(BufReader::new(stream));
        Ok(())
    }
    fn exchange(&mut self, record: &Record) -> Result<Answered, Box<Diagnostic>> {
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| refused("iOS host is closed; launch a new host"))?;
        let mut bytes = serde_json::to_vec(record).map_err(|e| refused(e.to_string()))?;
        bytes.push(b'\n');
        stream
            .get_mut()
            .write_all(&bytes)
            .map_err(|e| refused(e.to_string()))?;
        let mut line = String::new();
        stream
            .read_line(&mut line)
            .map_err(|e| refused(e.to_string()))?;
        let value: Value = serde_json::from_str(&line).map_err(|e| refused(e.to_string()))?;
        if let Some(error) = value["error"].as_str() {
            return Err(refused(error));
        }
        self.at =
            serde_json::from_value(value["at"].clone()).map_err(|e| refused(e.to_string()))?;
        let answer: Result<Answered, String> =
            serde_json::from_value(value["result"].clone()).map_err(|e| refused(e.to_string()))?;
        let answer = answer.map_err(refused)?;
        if matches!(&answer, Answered::Texts(texts) if serde_json::to_value(texts).ok().as_ref() != Some(&value["platformTexts"]))
        {
            return Err(refused("platform-tree: texts bypassed the platform tree"));
        }
        Ok(answer)
    }
    fn relaunch(&mut self) -> Result<Answered, String> {
        let device = self.device.as_mut().ok_or("device closed")?;
        checked(device.stop(self.pid))?;
        self.pid = 0;
        self.stream = None;
        fs::remove_file(&self.socket).map_err(|e| e.to_string())?;
        checked(exact_apple_tool::run(
            "xcrun",
            &exact_apple_tool::strings(&[
                "simctl",
                "uninstall",
                &device.id,
                &self.product.identifier,
            ]),
        ))?;
        checked(device.install(&self.product))?;
        self.start()?;
        self.at = Revisions::default();
        Ok(Answered::Relaunched)
    }
    fn close(&mut self) -> Result<Answered, String> {
        self.stream = None;
        let device = self.device.as_mut().ok_or("device already closed")?;
        checked(device.delete())?;
        fs::remove_file(&self.lease).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(&self.socket);
        self.device = None;
        self.pid = 0;
        Ok(Answered::Closed)
    }
    pub fn device_id(&self) -> Option<&str> {
        self.device.as_ref().map(|d| d.id.as_str())
    }
}
impl Host for Ios {
    fn about(&self) -> &About {
        &self.about
    }
    fn send(&mut self, record: Record) -> Answer {
        let refuses = record
            .verb()
            .filter(|v| self.about.refuses.iter().any(|r| r == v));
        let result = if self.device.is_none() {
            Err(refused("iOS host is closed; launch a new host"))
        } else if let Some(verb) = refuses {
            Err(Box::new(self.about.refusal(verb)))
        } else {
            match record {
                Record::Relaunch => self.relaunch().map_err(refused),
                Record::Close => self.close().map_err(refused),
                _ => self.exchange(&record),
            }
        };
        Answer {
            at: self.at,
            result,
        }
    }
}
impl Drop for Ios {
    fn drop(&mut self) {
        if self.device.is_some() {
            let _ = self.close();
        }
    }
}

#[cfg(test)]
#[path = "../tests/support/seeds.rs"]
mod tests;
