//! The session's own engine as a host (LLP 1172.025 A2a), over the session's client: each
//! record is one or a few requests to a session that holds the engine. It has no platform,
//! so every input goes straight to the engine and says so. It applies and presents each
//! revision the engine publishes as each record ends, keeping the scene they build, and a
//! relaunch reopens the session at the checkpoint it launched at, which is a fresh engine
//! with nothing replayed. It runs a copy of the app taken at launch, so its token edits
//! change its own running app and design, never the session's file. A typed edit is a
//! relaunch on its edited copy and a replay of the records it took since launch.
#![forbid(unsafe_code)]
use exact_diag::{ids, Applicability, Fix, Id};
use exact_engine_api::{Acknowledgement, Answered as Asked, Event, Question};
use exact_scene::Snapshot;
use exact_session::api::{Answer as Said, Code, Op};
use exact_session::client::Client;
use exact_session_host::{
    About, Answer, Answered, CapabilityInfo, Diagnostic, Host, JournalDisposition, JournalReceipt,
    Record, Revisions, Verdict, Work,
};
use exact_session_host::{Applied, Through, ENGINE};
use std::path::{Path, PathBuf};

/// The one answer of `$kind` that `$op` should give, or a refusal.
macro_rules! said {
    ($self:ident, $op:expr, $kind:path) => {
        match $self.call($op)? {
            $kind(v) => v,
            _ => return Err(other()),
        }
    };
}

pub struct Interim {
    about: About,
    client: Client,
    launched: String,
    at: Revisions,
    scene: Snapshot,
    /// The copy of the app it runs, and that copy's source as launched.
    copy: std::path::PathBuf,
    source: Vec<u8>,
    original_design: Option<(PathBuf, Vec<u8>)>,
    declared_manifest: bool,
    /// Each record with an effect it took since launch, which a typed edit replays.
    journal: Vec<(Record, Option<exact_session_host::Verdict>)>,
    first_secure_type: Option<usize>,
}

type Done<T> = Result<T, Box<Diagnostic>>;

impl Interim {
    /// Launch a copy of the app at `app`, taken into `dir`, in a new session kept there.
    pub fn launch(app: &Path, dir: &Path) -> Result<Interim, String> {
        let copy = dir.join("app");
        exact_session::copy_app(app, &copy)
            .map_err(|e| format!("copy {} to {}: {e}", app.display(), dir.display()))?;
        Self::start(copy)
    }

    fn start(copy: PathBuf) -> Result<Self, String> {
        let source = std::fs::read(copy.join("app.contract")).map_err(|e| e.to_string())?;
        let declared_manifest = copy.join("app.json").is_file();
        let session = &exact_session::default_dir(&copy).map_err(|e| e.to_string())?;
        let build = exact_session::interim_for_capture(&copy, session, ENGINE);
        let started = exact_session::embed(session, build)?;
        if !matches!(started, exact_session::Started::New(_)) {
            return Err(format!("a session already runs at {}", session.display()));
        }
        let client = Client::connect(session).map_err(|e| e.to_string())?;
        client.call(Op::Url).map_err(|r| r.message)?;
        let (host, platform, refuses) = (ENGINE.into(), None, vec![]);
        let (launched, at) = (client.checkpoint(), Revisions::default());
        let about = About {
            design: exact_session_host::revision(&copy)?,
            host,
            platform,
            refuses,
        };
        let (scene, journal) = (Snapshot::default(), vec![]);
        Ok(Interim {
            about,
            client,
            launched,
            at,
            scene,
            copy,
            source,
            declared_manifest,
            original_design: None,
            journal,
            first_secure_type: None,
        })
    }

    /// Carry the session's checked-edit refusals across the host boundary.
    fn call(&self, op: Op) -> Done<Said> {
        self.client.call(op).map_err(|refused| {
            let id = match refused.code {
                Code::Closed => ids::SESSION_NOT_RUNNING,
                Code::EditRefused => ids::SESSION_REFUSED,
                _ => ids::CLI_INTERNAL,
            };
            explained(id, refused.message)
        })
    }

    fn ask(&self, question: Question) -> Done<Asked> {
        Ok(said!(self, Op::Sync(question), Said::Answered))
    }

    fn node(&self, test_id: &str) -> Done<Option<u32>> {
        let test_id = test_id.into();
        match self.ask(Question::Find { test_id })? {
            Asked::Node(node) => Ok(node),
            _ => Err(other()),
        }
    }

    fn target(&self, test_id: &str) -> Done<u32> {
        let missing = format!("no node has test id `{test_id}`");
        (self.node(test_id)?).ok_or_else(|| explained(ids::SESSION_NO_TARGET, missing))
    }

    /// A press, a typing or a Back, run as one turn.
    fn input(&self, event: Event) -> Done<Answered> {
        let verdict = said!(self, Op::Input(event), Said::Verdict);
        Ok(engine_input(verdict))
    }

    fn act(&mut self, record: Record, disposition: &mut JournalDisposition) -> Done<Answered> {
        let published = matches!(&record, Record::PublishedSite(_));
        Ok(match record {
            Record::Build => {
                return Err(explained(
                    ids::SESSION_WHY_UNANSWERED,
                    "the engine host has no publication build record; ask the web carrier",
                ))
            }
            Record::Press(id) => self.input(Event::Press {
                node: self.target(&id)?,
            })?,
            Record::Type { test_id, text } => {
                match self.call(Op::Type {
                    test_id: test_id.clone(),
                    text,
                })? {
                    Said::Typed(Some(secure)) => {
                        if secure {
                            *disposition = JournalDisposition::SecureType;
                        }
                        engine_input(Verdict::Accepted)
                    }
                    Said::Typed(None) => {
                        return Err(explained(
                            ids::SESSION_NO_TARGET,
                            format!("no eligible field has test id `{test_id}`"),
                        ))
                    }
                    Said::Verdict(verdict) => {
                        *disposition = JournalDisposition::Omit;
                        engine_input(verdict)
                    }
                    _ => return Err(other()),
                }
            }
            Record::Back => self.input(Event::Back)?,
            Record::Scroll { test_id, motion } => {
                let node = self.target(&test_id)?;
                let answered = self.input(Event::Scroll {
                    node,
                    motion,
                    position: None,
                })?;
                let Answered::Input { verdict, through } = answered else {
                    return Err(other());
                };
                if verdict != exact_engine_api::Verdict::Accepted {
                    return Err(explained(
                        ids::SESSION_REFUSED,
                        format!("`{test_id}` must be a scroll container: {verdict:?}"),
                    ));
                }
                let turns = said!(self, Op::Turns(0), Said::Turns);
                let Some(exact_engine_api::Turn {
                    cause:
                        exact_engine_api::Cause::Event(Event::Scroll {
                            position: Some(position),
                            ..
                        }),
                    ..
                }) = turns.last()
                else {
                    return Err(other());
                };
                Answered::Scrolled {
                    position: *position,
                    through,
                }
            }
            Record::Clock { by_ms } => {
                let answered = self.input(Event::Clock { by_ms })?;
                if !matches!(
                    answered,
                    Answered::Input {
                        verdict: exact_engine_api::Verdict::Accepted,
                        ..
                    }
                ) {
                    return Err(explained(ids::SESSION_REFUSED, "clock advance refused"));
                }
                let turns = said!(self, Op::Turns(0), Said::Turns);
                Answered::Clocked {
                    now_ms: exact_session::cli::clock_time(&turns),
                }
            }
            Record::Open(url) => Answered::Opened(said!(self, Op::Open(url), Said::Opened)),
            Record::State(read) => Answered::State(said!(self, Op::State(read), Said::State)),
            Record::Texts(id) if id.is_empty() => Answered::Texts(
                said!(self, Op::Screen, Said::Screen)
                    .map_err(|e| explained(ids::SESSION_REFUSED, e))?,
            ),
            Record::Texts(id) => Answered::Texts(match self.node(&id)? {
                None => vec![],
                Some(node) => match self.ask(Question::Text { node })? {
                    Asked::Texts(texts) => texts,
                    _ => return Err(other()),
                },
            }),
            Record::Url => Answered::Url(said!(self, Op::Url, Said::Url)),
            Record::Requests => Answered::Requests(self.outstanding()?),
            Record::Cancelled => Answered::Cancelled(said!(self, Op::TakeCancelled, Said::Tickets)),
            Record::Reply { capability, reply } => {
                let report = said!(
                    self,
                    Op::AnswerReport { capability, reply },
                    Said::DeliveryReport
                );
                match report.refusal {
                    Some(cause) => Answered::ReplyCommitRefused { cause },
                    None => Answered::Replied(report.verdict),
                }
            }
            Record::SelectNode(_) | Record::Selected { .. } => {
                return Err(Box::new(
                    self.about.refusal(record.verb().expect("selection verb")),
                ));
            }
            Record::Inspect(id) | Record::PublishedSite(id) => {
                let node = self.target(&id)?;
                let asked = (
                    self.ask(Question::Site { node })?,
                    self.ask(Question::Sources)?,
                );
                let (Asked::Site(site), Asked::Texts(files)) = asked else {
                    return Err(other());
                };
                let file = files.get(site.source.file as usize).cloned();
                let file = file.ok_or_else(other)?;
                if published {
                    let sources = exact_session::authored::Sources::read(&self.copy)
                        .map_err(|error| explained(ids::SESSION_REFUSED, error))?;
                    Answered::PublishedSite {
                        file,
                        site,
                        source_revision: sources.revision().into(),
                    }
                } else {
                    Answered::Inspected { file, site }
                }
            }
            Record::Mounted(sites) => {
                Answered::Mounted(said!(self, Op::Mounted(sites), Said::Mounted))
            }
            Record::SetToken { name, value, range } => {
                if range.is_some() {
                    return Err(explained(
                        ids::SESSION_REFUSED,
                        format!("`{name}`: use set-token web to supply a dial range"),
                    ));
                }
                let initial = if self.original_design.is_none() {
                    let sources = exact_session::authored::Sources::read(&self.copy)
                        .map_err(|e| explained(ids::SESSION_REFUSED, e))?;
                    sources
                        .app_design()
                        .map_err(|e| explained(ids::SESSION_REFUSED, e))?
                        .map(|(path, text)| {
                            (
                                path.strip_prefix(sources.root()).unwrap_or(path).to_owned(),
                                text.as_bytes().to_vec(),
                            )
                        })
                } else {
                    None
                };
                match self.call(Op::Sync(Question::SetToken { name, value }))? {
                    Said::Answered(_) => {
                        self.original_design = self.original_design.take().or(initial);
                        self.about.design = exact_session_host::revision(&self.copy)
                            .map_err(|e| explained(ids::CLI_INTERNAL, e))?;
                        Answered::TokenSet(Applied::Kept)
                    }
                    Said::Verdict(v) => {
                        let message = format!("the token edit: the engine answered {v:?}");
                        return Err(explained(ids::SESSION_REFUSED, message));
                    }
                    _ => return Err(other()),
                }
            }
            Record::StyleTrace { test_id, property } => Answered::StyleTrace(
                said!(
                    self,
                    Op::StyleTrace {
                        target: test_id,
                        property
                    },
                    Said::StyleTrace
                )
                .map_err(|e| explained(ids::SESSION_NO_TARGET, e))?,
            ),
            Record::Style { test_id, property } => {
                let node = self.node(&test_id)?;
                let read = |n| exact_session::resolved(&self.scene.tables(), n, &property);
                let shown = node.map(read).transpose();
                Answered::Style(
                    shown
                        .map_err(|e| explained(ids::SESSION_NO_TARGET, e))?
                        .flatten(),
                )
            }
            Record::SetStyle {
                test_id,
                property,
                value,
            } => self.styled(&test_id, &property, &value)?,
            Record::Revisions => Answered::Revisions,
            Record::ReplayDrafts => {
                return Err(explained(
                    ids::SESSION_REFUSED,
                    "replay drafts need an iOS development host",
                ))
            }
            Record::Relaunch => {
                if self.declared_manifest && !self.copy.join("app.json").is_file() {
                    return Err(explained(ids::SESSION_REFUSED,
                        "captured app.json is missing; restore it or close and reopen the engine host"));
                }
                self.write(&self.source.clone())?;
                self.relaunch()?;
                self.journal.clear();
                self.first_secure_type = None;
                self.original_design = None;
                Answered::Relaunched
            }
            Record::Close => {
                self.call(Op::Close)?;
                Answered::Closed
            }
        })
    }

    fn outstanding(&self) -> Done<Vec<Work<CapabilityInfo>>> {
        Ok(said!(self, Op::Outstanding, Said::Work))
    }

    /// The app it launched with, started again on its copy's files as they stand.
    fn relaunch(&mut self) -> Done<()> {
        self.call(Op::Reopen(self.launched.clone()))?;
        (self.at, self.scene) = (Revisions::default(), Snapshot::default());
        self.about.design = exact_session_host::revision(&self.copy)
            .map_err(|e| explained(ids::CLI_INTERNAL, e))?;
        Ok(())
    }

    fn write(&self, source: &[u8]) -> Done<()> {
        let path = self.copy.join("app.contract");
        let failed =
            |e: std::io::Error| explained(ids::CLI_INTERNAL, format!("{}: {e}", path.display()));
        std::fs::write(&path, source).map_err(failed)
    }

    /// A typed edit, checked against its copy: a relaunch on the edited copy, then its
    /// journal replayed through the same records, each presented as it ends. The copy's
    /// source holds every typed edit, so the replay sends none again.
    fn styled(
        &mut self,
        test_id: &str,
        property: &str,
        value: &exact_session_host::StyleChange,
    ) -> Done<Answered> {
        if let Some(index) = self.first_secure_type {
            return Err(explained(
                ids::SESSION_REFUSED,
                format!(
                    "event {index} is secure field input; reopen a checkpoint before it to edit"
                ),
            ));
        }
        let edit =
            exact_session::edit::check_in_capture(&self.copy, ENGINE, test_id, property, value);
        let edit = edit.map_err(|r| {
            let target = matches!(r, exact_session::edit::Refusal::Target(_));
            explained(
                [ids::SESSION_REFUSED, ids::SESSION_NO_TARGET][target as usize],
                r.message(),
            )
        })?;
        self.write(edit.after.as_bytes())?;
        if let Err(error) = self.relaunch() {
            self.write(edit.before.as_bytes())?;
            return Err(explained(ids::SESSION_REFUSED, error.message));
        }
        for (mut record, expected) in self.journal.clone() {
            match &mut record {
                Record::SetStyle { .. } => continue,
                Record::Reply { capability, .. } => {
                    // Only replies already recorded as applied are mapped during replay.
                    let work = self.outstanding()?;
                    let live = work.into_iter().map(|w| w.capability).find(|live| {
                        live.ticket == capability.ticket
                            && live.session == capability.session
                            && live.owner == capability.owner
                            && live.kind == capability.kind
                    });
                    *capability = live.ok_or_else(|| {
                        explained(
                            ids::SESSION_REFUSED,
                            format!("the replay did not release request {}", capability.ticket),
                        )
                    })?;
                }
                _ => {}
            }
            let answered = self.act(record, &mut JournalDisposition::Keep)?;
            if let Some(expected) = expected {
                if answered.reply_verdict() != Some(expected) {
                    return Err(explained(
                        ids::SESSION_REFUSED,
                        format!("the replayed reply answered {answered:?}, expected {expected:?}"),
                    ));
                }
            }
            self.present()?;
        }
        // The replay's cancellations were answered before the edit; the edit cancels none.
        self.call(Op::TakeCancelled)?;
        self.about.design = exact_session_host::revision(&self.copy)
            .map_err(|e| explained(ids::CLI_INTERNAL, e))?;
        Ok(Answered::StyleSet(Applied::Replayed))
    }

    /// Apply and present every revision the engine has published.
    fn present(&mut self) -> Done<()> {
        while let Some(r) = said!(self, Op::TakeRevision, Said::Revision)
            .map_err(|e| explained(ids::CLI_INTERNAL, e))?
        {
            let h = r.header;
            self.scene
                .apply(&r)
                .map_err(|e| explained(ids::CLI_INTERNAL, e))?;
            self.at.applied = h.revision;
            let shown = Acknowledgement::new(h.session, h.revision, h.generation);
            self.call(Op::Acknowledge(shown))?;
            self.at.presented = h.revision;
        }
        Ok(())
    }
}

impl Host for Interim {
    fn about(&self) -> &About {
        &self.about
    }

    fn send(&mut self, record: Record) -> Answer {
        self.send_journaled(record).answer
    }

    fn replay_copy(&self, dir: &Path) -> Result<Option<Box<dyn Host>>, String> {
        if self.declared_manifest && !self.copy.join("app.json").is_file() {
            return Err(
                "captured app.json is missing; restore it or close and reopen the engine host"
                    .into(),
            );
        }
        if self.original_design.is_some()
            && exact_session_host::revision(&self.copy)? != self.about.design
        {
            return Err(
                "the captured app changed since its last edit; restore it before reopening".into(),
            );
        }
        let copy = dir.join("app");
        exact_session::copy_app(&self.copy, &copy).map_err(|e| e.to_string())?;
        std::fs::write(copy.join("app.contract"), &self.source).map_err(|e| e.to_string())?;
        if let Some((path, bytes)) = &self.original_design {
            if path.is_absolute() {
                return Err(
                    "the engine's design is outside the captured app; choose a design inside it"
                        .into(),
                );
            }
            std::fs::write(copy.join(path), bytes).map_err(|e| e.to_string())?;
        }
        Self::start(copy).map(|host| Some(Box::new(host) as Box<dyn Host>))
    }

    fn send_journaled(&mut self, record: Record) -> JournalReceipt {
        let closing = record == Record::Close;
        let typing = matches!(record, Record::Type { .. });
        let effect = matches!(
            record,
            Record::Open(_)
                | Record::Press(_)
                | Record::Type { .. }
                | Record::Back
                | Record::Scroll { .. }
                | Record::Clock { .. }
                | Record::Reply { .. }
                | Record::SetToken { .. }
                | Record::SetStyle { .. }
        );
        let kept = effect.then(|| record.clone());
        let before = matches!(record, Record::Reply { .. }).then(|| self.client.checkpoint());
        let mut disposition = JournalDisposition::Keep;
        let result = self.act(record, &mut disposition);
        let applied = result.as_ref().is_ok_and(Answered::admits_event)
            && disposition == JournalDisposition::Keep
            && before.is_none_or(|at| self.client.checkpoint() != at);
        if disposition == JournalDisposition::SecureType {
            self.first_secure_type.get_or_insert(self.journal.len());
        } else if let (Some(record), true) = (kept, applied) {
            let verdict = result.as_ref().ok().and_then(Answered::reply_verdict);
            self.journal.push((record, verdict));
        }
        let result = match result.is_ok() && !closing {
            true => self.present().and(result),
            false => result,
        };
        if typing && result.is_err() && disposition != JournalDisposition::SecureType {
            disposition = JournalDisposition::Omit;
        }
        let at = self.at;
        JournalReceipt {
            answer: Answer { at, result },
            disposition,
        }
    }
}

fn engine_input(verdict: Verdict) -> Answered {
    let through = Through::Engine("the session's own engine has no platform".into());
    Answered::Input { verdict, through }
}

fn explained(id: Id, message: impl Into<String>) -> Box<Diagnostic> {
    let title = format!("Read the rule for {}", id.name);
    let fix = Fix::command(title, Applicability::None, ["exact", "explain", id.name]);
    Box::new(Diagnostic::new(id, message).lost("Nothing ran.").fix(fix))
}

fn other() -> Box<Diagnostic> {
    explained(ids::CLI_INTERNAL, "the session answered another kind")
}

#[cfg(test)]
mod reply_tests;

#[cfg(test)]
mod reader_sequences_tests;
