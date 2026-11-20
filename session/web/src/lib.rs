//! A page and its byte-stream carrier, owned by one session (LLP 1172.025 A2a, A7).
#![forbid(unsafe_code)]
use exact_session::authored::{Shift, Sources};
use exact_session_host::selection::Candidate as SelectionCandidate;
use exact_session_host::{About, Answer, Answered, Diagnostic, Host, Record, Revisions};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
mod build;

pub struct Web {
    build: exact_session_host::BuildRecord,
    launch_key: String,
    opened: bool,
    about: About,
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    dir: PathBuf,
    design: exact_static_web::Design,
    sources: Sources,
    launched_sources: Sources,
    shifts: Vec<Shift>,
    current_design: String,
    launched_design: String,
    at: Revisions,
    closed: bool,
    _leases: Vec<exact_session_host::lease::Claim>,
}
enum Candidate<'a> {
    Replay,
    Source(exact_session_host::CheckedStyle<'a>),
    Design(exact_session_host::CheckedToken<'a>),
}

impl Web {
    pub fn launch_at(app: &Path, dir: &Path) -> Result<Self, String> {
        let parent = dir
            .parent()
            .ok_or("the web copy needs a parent directory")?;
        let id = dir
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("the web copy needs a name")?;
        Self::launch(app, parent, id)
    }
    /// `scratch/session_id` is an exclusive lease containing publication, profile and port.
    /// The browser starts blank; the first Open boots the app, as the engine host does.
    pub fn launch(app: &Path, scratch: &Path, session_id: &str) -> Result<Self, String> {
        let helper = helper_at(
            &std::env::current_exe().map_err(|e| e.to_string())?,
            Path::new(env!("CARGO_MANIFEST_DIR")),
        )?;
        Self::start(app, scratch, session_id, &helper)
    }
    fn start(app: &Path, scratch: &Path, session_id: &str, helper: &Path) -> Result<Self, String> {
        let sources = Sources::read(app)?;
        let source = sources
            .text("app.contract")
            .ok_or("Read the launched source; restore app.contract")?;
        let selected_design = sources.app_design()?;
        let design_path = selected_design.map(|(path, _)| path.to_owned());
        let current_design = selected_design.map_or_else(String::new, |(_, text)| text.to_owned());
        let launched_design = current_design.clone();
        let mut design = exact_static_web::Design::read_session(
            sources.root().to_owned(),
            source.to_owned(),
            design_path,
            current_design.clone(),
            sources.local_imports()?,
        );
        let source_revision =
            exact_session_host::revision_of(current_design.as_bytes(), design.source().as_bytes());
        if session_id.is_empty()
            || !session_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_#".contains(&b))
        {
            return Err("Use a nonempty session id containing letters, digits, - or _".into());
        }
        let dir = scratch.join(session_id);
        let registry = exact_session_host::lease::Registry::machine()?;
        let holder = exact_session_host::lease::Holder::current(
            scratch
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(session_id),
            app,
        )?;
        let directory = registry.claim(
            &format!("web-directory:{}", dir.display()),
            holder.clone(),
            None,
        )?;
        if directory.reclaimed && dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        }
        std::fs::create_dir(&dir).map_err(|e| {
            format!("Session {session_id} lease: {e}; close its holder or use another id")
        })?;
        let publication = dir.join("publication");
        exact_session_host::stage::advance(&dir, "compile")?;
        let built = design.publish(&publication);
        if built.exit_code != 0 {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(format!("Development publication: {:?}", built.findings));
        }
        let build = build::launched(
            format!("{session_id}/publication"),
            build::key(&built.receipt.input["inputs_sha256"])?,
        );
        exact_session_host::stage::advance(&dir, "launch")?;
        let spawned = Command::new("bun")
            .arg(helper)
            .arg(&dir)
            .arg(session_id)
            .arg(sources.revision())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(format!("Start Bun: {e}; install Bun"));
            }
        };
        let (input, output) = (
            child.stdin.take().unwrap(),
            BufReader::new(child.stdout.take().unwrap()),
        );
        let about = About {
            design: source_revision,
            host: "web".into(),
            platform: Some("web".into()),
            refuses: vec!["clock".into()],
        };
        let mut host = Self {
            launch_key: build.key.clone(),
            opened: false,
            build,
            about,
            child,
            input,
            output,
            dir,
            design,
            launched_sources: sources.clone(),
            shifts: Vec::new(),
            sources,
            current_design,
            launched_design,
            at: Revisions::default(),
            closed: false,
            _leases: vec![directory],
        };
        let ready = host.read()?;
        let port = ready["port"]
            .as_u64()
            .and_then(|port| u16::try_from(port).ok())
            .filter(|&port| port != 0)
            .ok_or_else(|| {
                format!("Web launch: {ready}; check the browser and carrier installation")
            })?;
        host._leases
            .push(registry.claim(&format!("port:{port}"), holder, None)?);
        Ok(host)
    }
    fn read(&mut self) -> Result<serde_json::Value, String> {
        exact_session::api::receive(&mut self.output)
            .map_err(|e| format!("Web carrier did not answer: {e}"))?
            .ok_or_else(|| "Web carrier closed before answering".into())
    }
    fn acknowledge_edit(&mut self, accepted: bool) -> Result<(), String> {
        exact_session::api::send(
            &mut self.input,
            &serde_json::json!({"accept_edit": accepted}),
        )
        .map_err(|e| format!("Send web edit decision: {e}"))?;
        let reply = self.read()?;
        if reply["editAcknowledged"] == true {
            Ok(())
        } else {
            Err(format!("Web edit decision: {reply}"))
        }
    }
    fn exchange(
        &mut self,
        record: &Record,
        mut candidate: Candidate<'_>,
    ) -> Result<Answer, String> {
        let measuring = matches!(record, Record::SetStyle { .. } | Record::SetToken { .. });
        let stage = || {
            measuring
                .then(exact_static_web::edit_timing::start)
                .flatten()
        };
        let mut wire = serde_json::to_value(record).map_err(|e| e.to_string())?;
        if let Record::PublishedSite(id) = record {
            wire["published_site"] =
                serde_json::json!({"id": id, "source_revision": self.sources.revision()});
        }
        if matches!(record, Record::Selected { .. }) {
            wire["selected"]["source_revision"] = serde_json::json!(self.sources.revision());
        }
        if let Record::SelectNode(candidate) = record {
            let wire = &mut wire["select_node"];
            wire["source_revision"] = serde_json::json!(self.sources.revision());
            if let SelectionCandidate::Site(identity) = candidate {
                let mut here = identity.clone();
                let mut launched = identity.clone();
                let here = self
                    .shifts
                    .iter()
                    .try_for_each(|shift| shift.apply(&mut here))
                    .and_then(|()| self.sources.resolve(&here));
                let launched = self
                    .shifts
                    .iter()
                    .rev()
                    .try_for_each(|shift| shift.revert(&mut launched))
                    .and_then(|()| self.launched_sources.resolve(&launched));
                wire["site"] = serde_json::json!({
                    "keys": identity.keys,
                    "here": here,
                    "launched": launched,
                });
            }
        }
        let (mut design, mut source) = (None, None);
        let mut publication = None;
        if let Record::SetToken { name, value, range } = record {
            let mut checked = self
                .design
                .prepare_ranged_token_edit(name, value, range.as_ref())?;
            if let Candidate::Design(write) = &mut candidate {
                (write.stage)(&self.current_design, &checked.design)?;
            }
            publication = Some((
                build::key(&checked.table["inputs_sha256"])?,
                exact_session_host::BuildInput::changed(
                    "app.forma",
                    &self.current_design,
                    &checked.design,
                ),
            ));
            wire["set_token"]["publication"] = std::mem::take(&mut checked.table);
            design = Some(checked);
        }
        if let Candidate::Source(write) = &candidate {
            let path = &write.compiled.path;
            let file = self
                .sources
                .name_at(path)
                .ok_or("The edited file is outside this publication; reopen the page")?;
            let input_file = path
                .strip_prefix(self.design.app())
                .unwrap_or(path)
                .to_string_lossy();
            let input =
                exact_session_host::BuildInput::changed(&input_file, write.before, write.after);
            let mut checked = self
                .design
                .prepare_checked_source_edit(write.after.to_owned(), Some(write.compiled))?;
            publication = Some((build::key(&checked.table["inputs_sha256"])?, input));
            wire["set_style"]["publication"] = std::mem::take(&mut checked.table);
            source = Some((
                checked,
                file.to_owned(),
                write.after,
                Shift::new(file, write.before, write.after, write.range),
            ));
        }
        let transport = stage();
        let mut line = serde_json::to_vec(&wire).map_err(|e| e.to_string())?;
        line.push(b'\n');
        if transport.is_some() {
            exact_static_web::edit_timing::finish(
                transport,
                "serialize edit",
                serde_json::json!({"bytes":line.len()}),
            );
        }
        let claim = match &candidate {
            Candidate::Design(write) => Some(write.claim),
            Candidate::Source(write) => Some(write.claim),
            Candidate::Replay => None,
        };
        if claim.is_some_and(|claim| !claim()) {
            return Ok(exact_session_host::superseded_edit(
                self.at,
                record.verb().expect("edit verb"),
            ));
        }
        self.input
            .write_all(&line)
            .and_then(|_| self.input.flush())
            .map_err(|e| e.to_string())?;
        let reply = self.read()?;
        if let Some(message) = reply["inputRefusal"].as_str() {
            let id = if reply["missingInput"] == true {
                exact_diag::ids::SESSION_NO_TARGET
            } else {
                exact_diag::ids::SESSION_REFUSED
            };
            let verb = record
                .verb()
                .ok_or("a browser input refusal must name a verb")?;
            return Ok(self.refused_for(id, message.into(), verb));
        }
        if let Some(error) = reply["error"].as_str() {
            return Err(error.into());
        }
        let mut answer: Answer =
            serde_json::from_value(reply).map_err(|e| format!("Web answer: {e}"))?;
        if let (
            Record::SelectNode(SelectionCandidate::Target(_)),
            Ok(Answered::SelectionRead(Ok(found))),
        ) = (record, &mut answer.result)
        {
            let sources = if found.source_revision == self.sources.revision() {
                &self.sources
            } else if found.source_revision == self.launched_sources.revision() {
                &self.launched_sources
            } else {
                return Err("the page supplied an unknown source revision; reopen it".into());
            };
            found.identity = sources.identity(
                found.place(),
                found
                    .node
                    .keys
                    .clone()
                    .ok_or("the node has no row keys; reopen the page")?,
                found.node.test_id.as_deref(),
            );
            if found.identity.is_none() {
                return Err("the declaration's source is absent; reopen the app".into());
            }
        }
        if matches!(
            answer.result,
            Ok(Answered::StyleSet(_) | Answered::TokenSet(_))
        ) {
            let accepted = (|| {
                let (key, input) = publication
                    .ok_or("accepted edit has no publication receipt; reopen the page")?;
                if matches!(answer.result, Ok(Answered::TokenSet(_))) {
                    let checked = design.ok_or("the token edit carries no checked design")?;
                    let text = checked.design.clone();
                    self.design.accept_token_edit(checked)?;
                    self.sources.accept("app.forma", &text);
                    self.current_design = text;
                } else {
                    let (checked, file, text, shift) =
                        source.ok_or("the style edit carries no checked source")?;
                    self.design.accept_source(checked)?;
                    self.sources.accept(&file, text);
                    self.shifts.push(shift);
                }
                build::edited(&mut self.build, key, input);
                Ok::<_, String>(())
            })();
            if let Err(error) = self.acknowledge_edit(accepted.is_ok()) {
                eprintln!("{error}. Reopen the web host before the next edit.");
            }
            accepted?;
        } else if matches!(record, Record::Open(_)) && answer.result.is_ok() {
            if self.opened {
                build::reused(&mut self.build);
            }
            self.opened = true;
        }
        if matches!(answer.result, Ok(Answered::Relaunched)) {
            self.build.previous_key = Some(std::mem::replace(
                &mut self.build.key,
                self.launch_key.clone(),
            ));
            self.build.steps = vec![exact_session_host::BuildStep {
                name: "publication".into(),
                status: exact_session_host::BuildStatus::Reused,
                inputs: vec![],
                reason: None,
            }];
            self.opened = false;
            self.design.reset();
            self.sources = self.launched_sources.clone();
            self.shifts.clear();
            self.current_design = self.launched_design.clone();
        }
        if !matches!(record, Record::SelectNode(_)) {
            self.about.design = exact_session_host::revision_of(
                self.current_design.as_bytes(),
                self.design.source().as_bytes(),
            );
        }
        Ok(answer)
    }
    fn refused(&self, id: exact_diag::Id, message: String) -> Answer {
        let verb = match id.name {
            "session.refused" | "session.no-target" => "set-token",
            _ => "reopen",
        };
        self.refused_for(id, message, verb)
    }
    fn refused_for(&self, id: exact_diag::Id, message: String, verb: &str) -> Answer {
        let fix = exact_diag::Fix::command(
            "Read this operation",
            exact_diag::Applicability::None,
            ["exact", "help", verb],
        );
        let d = Diagnostic::new(id, message).fix(fix);
        Answer {
            at: self.at,
            result: Err(Box::new(d)),
        }
    }
}
impl Host for Web {
    fn about(&self) -> &About {
        &self.about
    }
    fn send(&mut self, record: Record) -> Answer {
        if self.closed {
            return self.refused(
                exact_diag::ids::CLI_INTERNAL,
                "The web host is closed; launch a new host".into(),
            );
        }
        if record == Record::Build {
            return Answer {
                at: self.at,
                result: Ok(Answered::Build(self.build.clone())),
            };
        }
        if let Some(verb) = record
            .verb()
            .filter(|v| self.about.refuses.iter().any(|r| r == v))
        {
            return Answer {
                at: self.at,
                result: Err(Box::new(self.about.refusal(verb))),
            };
        }
        if let Record::SetStyle {
            test_id,
            property,
            value,
        } = &record
        {
            let beginning = exact_static_web::edit_timing::start();
            let overlays = self.design.source_overlays();
            let edit = match exact_session::edit::locate_in(
                self.design.app(),
                test_id,
                property,
                value,
                &overlays,
            ) {
                Ok(edit) => edit,
                Err(r) => {
                    let id = if matches!(r, exact_session::edit::Refusal::Target(_)) {
                        exact_diag::ids::SESSION_NO_TARGET
                    } else {
                        exact_diag::ids::SESSION_REFUSED
                    };
                    return self.refused(id, r.message().into());
                }
            };
            if beginning.is_some() {
                exact_static_web::edit_timing::finish(
                    beginning,
                    "locate source literal",
                    serde_json::json!({"source_bytes":edit.after.len()}),
                );
            }
            let compiled = self
                .design
                .with_held_design(|| exact_session::edit::mapped(&edit));
            let compiled = match compiled {
                Ok(compiled) => compiled,
                Err(error) => {
                    return self.refused(exact_diag::ids::SESSION_REFUSED, error.to_string())
                }
            };
            return self.answer_edit(
                record,
                Candidate::Source(exact_session_host::CheckedStyle {
                    before: &edit.before,
                    after: &edit.after,
                    compiled: &compiled,
                    range: Shift::range(&edit.before, edit.at),
                    claim: &|| true,
                }),
            );
        }
        self.answer_edit(record, Candidate::Replay)
    }
}
impl exact_session_host::InPlaceStyle for Web {
    fn send_style(
        &mut self,
        record: Record,
        source: exact_session_host::CheckedStyle<'_>,
    ) -> Answer {
        if let Err(error) = self.design.check_imports() {
            return self.refused_for(exact_diag::ids::SESSION_REFUSED, error, "set-style");
        }
        if Some(source.before) != self.design.source_at(&source.compiled.path) {
            return self.refused_for(
                exact_diag::ids::SESSION_REFUSED,
                "The app source changed since the page was published; reopen it before editing"
                    .into(),
                "set-style",
            );
        }
        self.answer_edit(record, Candidate::Source(source))
    }

    fn send_token(
        &mut self,
        record: Record,
        checked: exact_session_host::CheckedToken<'_>,
    ) -> Answer {
        if let Err(error) = self.design.check_imports() {
            return self.refused_for(exact_diag::ids::SESSION_REFUSED, error, "set-token");
        }
        self.answer_edit(record, Candidate::Design(checked))
    }
}
impl Web {
    fn answer_edit(&mut self, record: Record, candidate: Candidate<'_>) -> Answer {
        match self.exchange(&record, candidate) {
            Ok(answer) => {
                if matches!(answer.result, Ok(Answered::TokenSet(_))) {
                    if let Some((path, _)) = self.design.selected_design() {
                        let file = path.strip_prefix(self.design.app()).unwrap_or(path);
                        for input in &mut self.build.steps[0].inputs {
                            input.file = file.to_string_lossy().into_owned();
                        }
                    }
                }
                self.at = answer.at;
                if matches!(answer.result, Ok(Answered::Closed)) {
                    self.closed = true;
                    if let Err(e) = self.child.wait() {
                        return self.refused(
                            exact_diag::ids::CLI_INTERNAL,
                            format!("Reap web helper: {e}"),
                        );
                    }
                    if let Err(e) = std::fs::remove_dir_all(&self.dir) {
                        return self.refused(
                            exact_diag::ids::CLI_INTERNAL,
                            format!("Release session lease: {e}"),
                        );
                    }
                    self._leases.clear();
                }
                answer
            }
            Err(error) if matches!(record, Record::PublishedSite(_) | Record::Selected { .. }) => {
                self.refused_for(
                    exact_diag::ids::SESSION_REFUSED,
                    error,
                    record.verb().expect("selected reader verb"),
                )
            }
            Err(error) => self.refused(
                if matches!(
                    record,
                    Record::SetToken { .. } | Record::SetStyle { .. } | Record::Scroll { .. }
                ) {
                    exact_diag::ids::SESSION_REFUSED
                } else {
                    exact_diag::ids::CLI_INTERNAL
                },
                error,
            ),
        }
    }
}
impl Drop for Web {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.exchange(&Record::Close, Candidate::Replay);
            let _ = self.child.wait();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

#[cfg(test)]
#[path = "../tests/support/carrier.rs"]
mod tests;

fn helper_at(executable: &Path, checkout: &Path) -> Result<PathBuf, String> {
    let root = executable
        .parent()
        .and_then(Path::parent)
        .ok_or("the executable needs a toolchain directory")?;
    let manifest = root.join("manifest.json");
    let helper = match std::fs::read(&manifest) {
        Ok(bytes) => {
            let core: serde_json::Value = serde_json::from_slice(&bytes)
                .map_err(|e| format!("Read toolchain manifest: {e}; refetch the pin"))?;
            let hash = core["parts"]["browser"]["sha256"]
                .as_str()
                .filter(|s| {
                    s.len() == 64
                        && s.bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                })
                .ok_or("the core manifest has no browser part pin; refetch the toolchain")?;
            root.parent()
                .ok_or("the toolchain needs a cache directory")?
                .join(hash)
                .join("session/web/helper.mjs")
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => checkout.join("helper.mjs"),
        Err(e) => {
            return Err(format!(
                "Read toolchain manifest: {e}; repair the installation"
            ));
        }
    };
    if !helper.is_file() {
        return Err("the browser helper is missing; run the pinned bootstrap with open web to fetch its browser part".into());
    }
    Ok(helper)
}
#[cfg(test)]
mod lookup_tests;
