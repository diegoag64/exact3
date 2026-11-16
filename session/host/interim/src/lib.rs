//! The session's own engine as a host (LLP 1172.025 A2a), over the session's client: each
//! record is one or a few requests to a session that holds the engine. It has no platform,
//! so every input goes straight to the engine and says so. It applies and presents each
//! revision the engine publishes as each record ends, keeping the scene they build, and a
//! relaunch reopens the session at the checkpoint it launched at, which is a fresh engine
//! with nothing replayed. It runs a copy of the app taken at launch, so its token edits
//! change its own running app and design, never the session's file.
#![forbid(unsafe_code)]
use exact_diag::{ids, Applicability, Fix, Id};
use exact_engine_api::{Acknowledgement, Answered as Asked, Event, Question};
use exact_scene::{Snapshot, TextColour};
use exact_session::api::{Answer as Said, Code, Op, Refused};
use exact_session::client::Client;
use exact_session_host::{About, Answer, Answered, Diagnostic, Host, Record, Revisions};
use exact_session_host::{Applied, Through, ENGINE};
use std::path::Path;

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
}

type Done<T> = Result<T, Box<Diagnostic>>;

impl Interim {
    /// Launch a copy of the app at `app`, taken into `dir`, in a new session kept there.
    pub fn launch(app: &Path, dir: &Path) -> Result<Interim, String> {
        let copy = dir.join("app");
        exact_session::copy_app(app, &copy)
            .map_err(|e| format!("copy {} to {}: {e}", app.display(), dir.display()))?;
        let dir = &exact_session::default_dir(&copy).map_err(|e| e.to_string())?;
        let started = exact_session::start(dir, exact_session::interim_for(&copy, dir))?;
        if !matches!(started, exact_session::Started::New(_)) {
            return Err(format!("a session already runs at {}", dir.display()));
        }
        let client = Client::connect(dir).map_err(|e| e.to_string())?;
        client.call(Op::Url).map_err(|r| r.message)?;
        let (host, platform, refuses) = (ENGINE.into(), None, vec![]);
        let (launched, at) = (client.checkpoint(), Revisions::default());
        let about = About {
            host,
            platform,
            refuses,
        };
        let scene = Snapshot::default();
        Ok(Interim {
            about,
            client,
            launched,
            at,
            scene,
        })
    }

    /// One request; a refusal is the session closed, or else the interim's own defect.
    fn call(&self, op: Op) -> Done<Said> {
        let closed = |r: &Refused| (r.code == Code::Closed) as usize;
        let id = |r: &Refused| [ids::CLI_INTERNAL, ids::SESSION_NOT_RUNNING][closed(r)];
        let refused = |r: Refused| explained(id(&r), r.message);
        self.client.call(op).map_err(refused)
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
        let through = Through::Engine("the session's own engine has no platform".into());
        Ok(Answered::Input { verdict, through })
    }

    fn act(&mut self, record: Record) -> Done<Answered> {
        Ok(match record {
            Record::Press(id) => self.input(Event::Press {
                node: self.target(&id)?,
            })?,
            Record::Type { test_id, text } => {
                let node = self.target(&test_id)?;
                self.input(Event::Text { node, text })?
            }
            Record::Back => self.input(Event::Back)?,
            Record::Open(url) => Answered::Opened(said!(self, Op::Open(url), Said::Opened)),
            Record::Texts(id) => Answered::Texts(match self.node(&id)? {
                None => vec![],
                Some(node) => match self.ask(Question::Text { node })? {
                    Asked::Texts(texts) => texts,
                    _ => return Err(other()),
                },
            }),
            Record::Url => Answered::Url(said!(self, Op::Url, Said::Url)),
            Record::Requests => Answered::Requests(said!(self, Op::Outstanding, Said::Work)),
            Record::Cancelled => Answered::Cancelled(said!(self, Op::TakeCancelled, Said::Tickets)),
            Record::Reply { capability, reply } => {
                Answered::Replied(said!(self, Op::Answer { capability, reply }, Said::Verdict))
            }
            Record::Inspect(id) => {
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
                Answered::Inspected { file, site }
            }
            Record::SetToken { name, value } => {
                match self.call(Op::Sync(Question::SetToken { name, value }))? {
                    Said::Answered(_) => Answered::TokenSet(Applied::Kept),
                    Said::Verdict(v) => {
                        let message = format!("the token edit: the engine answered {v:?}");
                        return Err(explained(ids::SESSION_REFUSED, message));
                    }
                    _ => return Err(other()),
                }
            }
            Record::Style { test_id, property } if property == "text_color" => {
                let shown = self
                    .node(&test_id)?
                    .and_then(|n| self.scene.row::<TextColour>(n));
                Answered::Style(shown.map(|(c, _)| format!("#{:08x}", c.light)))
            }
            Record::Style { property, .. } => {
                let message = format!("no property `{property}` is read here; read `text_color`");
                return Err(explained(ids::SESSION_NO_TARGET, message));
            }
            Record::Revisions => Answered::Revisions,
            Record::Relaunch => {
                self.call(Op::Reopen(self.launched.clone()))?;
                (self.at, self.scene) = (Revisions::default(), Snapshot::default());
                Answered::Relaunched
            }
            Record::Close => {
                self.call(Op::Close)?;
                Answered::Closed
            }
        })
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
        let closing = record == Record::Close;
        let result = self.act(record);
        let result = match result.is_ok() && !closing {
            true => self.present().and(result),
            false => result,
        };
        let at = self.at;
        Answer { at, result }
    }
}

fn explained(id: Id, message: impl Into<String>) -> Box<Diagnostic> {
    let title = format!("Read the rule for {}", id.name);
    let fix = Fix::command(title, Applicability::None, ["exact", "explain", id.name]);
    Box::new(Diagnostic::new(id, message).lost("Nothing ran.").fix(fix))
}

fn other() -> Box<Diagnostic> {
    explained(ids::CLI_INTERNAL, "the session answered another kind")
}
