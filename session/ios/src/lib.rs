//! One development app on an exclusively leased simulator (LLP 1172.025 A2a, A7).
#![forbid(unsafe_code)]
use exact_apple_tool::build::{
    self,
    resident::{replay, Resident as Product},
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
mod design;
mod pool;
#[cfg(test)]
use exact_apple_tool::simulator::Simulator;
pub struct Ios {
    about: About,
    device: Option<pool::Device>,
    product: Product,
    pid: i32,
    stream: Option<BufReader<UnixStream>>,
    socket: PathBuf,
    lease: PathBuf,
    at: Revisions,
    seed: String,
    #[cfg(test)]
    presentation: Value,
}
fn refused(message: impl ToString) -> Box<Diagnostic> {
    let fix = Fix::command("Check iOS", Applicability::None, ["exact", "help", "open"]);
    Box::new(Diagnostic::new(ids::CLI_INTERNAL, message.to_string()).fix(fix))
}
fn checked<T, E: ToString>(r: Result<T, E>) -> Result<T, String> {
    r.map_err(|e| e.to_string())
}
impl Ios {
    pub fn launch_at(app: &Path, dir: &Path) -> Result<Self, String> {
        let parent = dir
            .parent()
            .ok_or("the iOS copy needs a session directory")?;
        let id = parent
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("the session needs a name")?;
        Self::launch(id, app, dir)
    }
    /// Launch the app. Output and the lease live under `root/session`.
    pub fn launch(session: &str, app: &Path, root: &Path) -> Result<Self, String> {
        Self::launch_on(session, app, root, || {
            PathBuf::from(format!(
                "/tmp/ex3-ios-{session}-{}-{}.sock",
                std::process::id(),
                exact_session_host::lease::now_ms()
            ))
        })
    }
    fn launch_on(
        session: &str,
        app: &Path,
        root: &Path,
        endpoint: impl FnOnce() -> PathBuf,
    ) -> Result<Self, String> {
        exact_session_host::stage::advance(root, "bundle assembly")?;
        checked(Product::check(session, app))?;
        let id = contract::Manifest::read(app)?.id;
        let valid =
            |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !id.split('.').all(valid) {
            return Err("open ios: invalid app.id; repair ASCII labels in app.json".into());
        }
        let (plan, map) =
            contract::compile_path_mapped(&app.join("app.contract")).map_err(|e| e.to_string())?;
        if let Some(name) = checked(Product::app_sources(&plan.encode()))?.first() {
            let resource = plan.resources.iter().find(|r| plan.str(r.source) == name);
            let resource = resource.ok_or("app source has no resource site")?;
            let declared = map.declared(plan.str(resource.name));
            let (file, site) = declared.ok_or("app source has no declared site")?;
            let file = file.strip_prefix(app).unwrap_or(file).display();
            let at = format!("{file}:{}:{}", site.line, site.col);
            return Err(format!(
                "open ios {id}: app-source `{name}` at {at}; supply an iOS app-source carrier"
            ));
        }
        let out = root.join(session);
        fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        let lease = out.join("lease.json");
        let holder = exact_session_host::lease::Holder::current(session, app)?;
        exact_apple_tool::simulator::record_lease(&lease, session, None)?;
        let result = (|| {
            let product = checked(Product::launch_with(session, &out, app, |name| {
                exact_session_host::stage::advance(root, name).map_err(Into::into)
            }))?;
            exact_session_host::stage::advance(root, "simulator lease")?;
            let device = pool::Device::lease(holder, &product.identifier, |name| {
                exact_session_host::stage::advance(root, name)
            })?;
            exact_apple_tool::simulator::record_lease(&lease, session, Some(&device.id))?;
            let socket = endpoint();
            if socket.exists() {
                let path = socket.display();
                return Err(format!("socket {path} already exists; inspect its lease"));
            }
            exact_session_host::stage::advance(root, "install")?;
            checked(device.install(&product))?;
            let mut host = Self {
                about: About {
                    design: exact_session_host::revision(app)?,
                    host: "ios".into(),
                    platform: Some("ios".into()),
                    refuses: vec!["set-style".into()],
                },
                device: Some(device),
                product,
                pid: 0,
                stream: None,
                socket,
                lease: lease.clone(),
                at: Revisions::default(),
                seed: String::new(),
                #[cfg(test)]
                presentation: Value::Null,
            };
            exact_session_host::stage::advance(root, "launch")?;
            host.start()?;
            Ok(host)
        })();
        if result.is_err() {
            let _ = fs::remove_file(lease);
        }
        result
    }
    fn start(&mut self) -> Result<(), String> {
        self.start_with(&self.seed.clone())
    }
    fn start_with(&mut self, seed: &str) -> Result<(), String> {
        self.seed = seed.into();
        let witness = self.lease.with_file_name("witness");
        self.pid = checked(self.device.as_mut().ok_or("device closed")?.start(
            &self.product,
            &[
                "--host-seed",
                seed,
                "--host-witness",
                witness.to_str().ok_or("witness path is not UTF-8")?,
                "--host-socket",
                self.socket.to_str().ok_or("socket is not UTF-8")?,
            ],
        ))?;
        let until = Instant::now() + Duration::from_secs(30);
        let stream = loop {
            match UnixStream::connect(&self.socket) {
                Ok(s) => break s,
                Err(e) if Instant::now() >= until => {
                    return Err(format!("listener did not connect: {e}; inspect the log"))
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        checked(stream.set_read_timeout(Some(Duration::from_secs(15))))?;
        checked(stream.set_write_timeout(Some(Duration::from_secs(15))))?;
        self.stream = Some(BufReader::new(stream));
        Ok(())
    }
    fn exchange(&mut self, record: &Record) -> Result<Answered, Box<Diagnostic>> {
        self.exchange_wire(serde_json::to_value(record).map_err(refused)?)
    }
    fn exchange_wire(&mut self, wire: Value) -> Result<Answered, Box<Diagnostic>> {
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| refused("iOS host is closed; launch a new host"))?;
        writeln!(stream.get_mut(), "{wire}").map_err(refused)?;
        let mut line = String::new();
        stream.read_line(&mut line).map_err(refused)?;
        let value: Value = serde_json::from_str(&line).map_err(refused)?;
        #[cfg(test)]
        {
            self.presentation = value["platformNodes"].clone();
        }
        if let Some(error) = value["error"].as_str() {
            if wire.get("texts").is_some() {
                return Err(Box::new(Diagnostic::new(ids::SESSION_REFUSED, error).fix(
                    Fix::command(
                        "Show visible content",
                        Applicability::None,
                        ["exact", "show", "ios"],
                    ),
                )));
            }
            return Err(refused(error));
        }
        self.at = serde_json::from_value(value["at"].clone()).map_err(refused)?;
        let answer: Result<Answered, String> =
            serde_json::from_value(value["result"].clone()).map_err(refused)?;
        let answer = answer.map_err(refused)?;
        if matches!(&answer, Answered::Texts(texts) if serde_json::to_value(texts).ok().as_ref() != Some(&value["platformTexts"]))
        {
            return Err(refused("platform-tree: texts bypassed the platform tree"));
        }
        if matches!(&answer, Answered::Style(style) if serde_json::to_value(style).ok().as_ref() != Some(&value["platformStyle"]))
        {
            return Err(refused("platform-colour: Style bypassed the UIKit object"));
        }
        Ok(answer)
    }
    fn restart(&mut self, edited: Option<build::Product>) -> Result<Answered, String> {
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
        checked(device.install(edited.as_ref().unwrap_or(&self.product)))?;
        self.start()?;
        self.at = Revisions::default();
        Ok(Answered::Relaunched)
    }
    fn edit(&mut self, name: &str, value: &str) -> Result<Answered, Box<Diagnostic>> {
        let source = self.lease.parent().unwrap().join("source/app.contract");
        let prepared = design::prepare(&self.product.bundle, &source, name, value)
            .map_err(|e| Box::new(Diagnostic::new(ids::SESSION_REFUSED, e)))?;
        if let Some((text, publication)) = prepared {
            let revision = self.at.applied;
            if self.seed == "reload-kept" {
                let product = self.product.edit(name, value).map_err(refused)?;
                self.restart(Some(product)).map_err(refused)?;
                let journal = self.product.journal.clone();
                replay(&journal, |r| self.exchange(r))?;
            }
            let mut wire = serde_json::to_value(Record::SetToken {
                name: name.into(),
                value: value.into(),
            })
            .map_err(refused)?;
            wire["set_token"]["publication"] = serde_json::json!(publication);
            let answer = self.exchange_wire(wire)?;
            if self.at.applied > revision || self.seed == "reload-kept" {
                fs::write(source.with_extension("forma"), text).map_err(refused)?;
                return Ok(answer);
            }
        }
        let product = self.product.edit(name, value).map_err(|e| {
            Box::new(Diagnostic::new(
                ids::SESSION_REFUSED,
                format!("token `{name}`: {e}"),
            ))
        })?;
        self.restart(Some(product)).map_err(refused)?;
        let journal = self.product.journal.clone();
        replay(&journal, |r| self.exchange(r))?;
        self.exchange(&Record::SetToken {
            name: name.into(),
            value: value.into(),
        })
    }
    fn close(&mut self) -> Result<Answered, String> {
        self.stream = None;
        let device = self.device.as_mut().ok_or("device already closed")?;
        checked(device.delete())?;
        fs::remove_file(&self.lease).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(&self.socket);
        self.device = None;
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
        let stated = record
            .verb()
            .filter(|v| self.about.refuses.iter().any(|r| r == v));
        let result = if self.device.is_none() {
            Err(refused("iOS host is closed; launch a new host"))
        } else if let Some(verb) = stated {
            Err(Box::new(self.about.refusal(verb)))
        } else {
            match record {
                Record::Build => Err(Box::new(
                    Diagnostic::new(
                        ids::SESSION_WHY_UNANSWERED,
                        "the iOS carrier has no build-target record; read its build output",
                    )
                    .fix(Fix::command(
                        "Read why",
                        Applicability::None,
                        ["exact", "help", "why"],
                    )),
                )),
                Record::Relaunch => checked(self.product.reset())
                    .and_then(|_| self.restart(None))
                    .map_err(refused),
                Record::SetToken { name, value } => self.edit(&name, &value),
                Record::Close => self.close().map_err(refused),
                _ => {
                    let answer = self.exchange(&record);
                    if let Ok(a) = &answer {
                        self.product.record(record, a);
                    }
                    answer
                }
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
mod list_tests;
#[cfg(test)]
mod resident_tests;
#[cfg(test)]
#[path = "../tests/support/seeds.rs"]
mod tests;
