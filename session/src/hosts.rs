//! The hosts a session holds by name (LLP 1172.025 A2a). Each is launched by the launcher
//! registered under its name, at the first record aimed at it, and keeps its own journal:
//! the opens, inputs and completions the session sent it since launch, each with the URL
//! and requests it reached. A completion names its request by its order of release since
//! launch, as the session first saw it among the host's requests, since a relaunched app
//! mints its own tickets. A checkpoint is a prefix of the journal, digested from the host's
//! name; a reopen relaunches the host and replays the prefix through the same records.
//!
//! A token edit aimed at a host is checked against the app's design file, sent to the host,
//! and written to the file once the host has taken it: the file is the session's, so it
//! changes once per accepted edit, and a replay sends the edit to the host alone. A typed
//! edit is the same against the app's source.
//!
//! A close ends a host and the session forgets it, so the next record aimed at it launches
//! it fresh. The host's directory, which the session keyed, goes once the host has closed.
use crate::api::{self, Answer as Said, Code, Refused, Until};
use exact_diag::{ids, Applicability, Diagnostic, Fix};
use exact_session_host::{
    Answer, Answered, CapabilityInfo, Completion, Host, Launched, Record, Revisions, StyleAccepted,
    Work,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub use exact_session_host::Hosts;

/// An external event, as a host's journal keeps it.
#[derive(Clone, Debug)]
enum Sent {
    Record(Record),
    /// A completion to the request released `n`th since launch.
    Reply(usize, Completion),
}

/// A host's URL, and its outstanding requests in release order, without tickets.
type Reached = (String, Vec<(String, String, String, bool)>);

pub(crate) struct Held {
    host: Launched,
    at: Revisions,
    /// Each event sent since launch.
    journal: Vec<Sent>,
    /// `points[n]`: the digest of the journal's first `n` events, and what they reached.
    points: Vec<(u64, Reached)>,
    /// Every request released since launch, in order of release.
    released: Vec<CapabilityInfo>,
    /// The texts read under a test id after the journal's first `n` events.
    reads: Vec<(usize, String, Vec<String>)>,
}

impl Held {
    /// The verb of `record`, if the host stated it refuses it.
    fn refuses(&self, record: &Record) -> Option<&'static str> {
        let refuses = &self.host.about().refuses;
        record.verb().filter(|v| refuses.iter().any(|r| r == v))
    }

    /// One record; a verb the host stated it refuses is refused by name, unsent.
    fn send(&mut self, record: Record) -> Answer {
        if let Some(verb) = self.refuses(&record) {
            let (at, result) = (self.at, Err(Box::new(self.host.about().refusal(verb))));
            return Answer { at, result };
        }
        let answer = self.host.send(record);
        self.at = answer.at;
        if let Ok(Answered::Requests(work)) = &answer.result {
            self.remember(work);
        }
        answer
    }

    fn remember(&mut self, work: &[Work<CapabilityInfo>]) {
        let fresh: Vec<_> = work
            .iter()
            .map(|w| &w.capability)
            .filter(|c| !self.released.contains(c))
            .cloned()
            .collect();
        self.released.extend(fresh);
    }

    fn reached(&mut self) -> Result<Reached, String> {
        let (url, requests) = (self.send(Record::Url), self.send(Record::Requests));
        let (Ok(Answered::Url(url)), Ok(Answered::Requests(work))) = (url.result, requests.result)
        else {
            return Err("the host did not answer its URL and requests".into());
        };
        Ok(Self::reached_by(url, &work))
    }

    fn reached_by(url: String, work: &[Work<CapabilityInfo>]) -> Reached {
        let request = |w: &Work<CapabilityInfo>| {
            (
                w.method.clone(),
                w.url.clone(),
                String::from_utf8_lossy(&w.body).into_owned(),
                w.forced,
            )
        };
        (url, work.iter().map(request).collect())
    }

    fn publish(&mut self, sent: Sent, reached: Reached) {
        let at = self.points[self.journal.len()].0;
        self.points
            .push((crate::digest(at, format!("{sent:?}").as_bytes()), reached));
        self.journal.push(sent);
    }

    /// Send an event and, unless it was refused, journal it with what it reached.
    fn event(&mut self, sent: Sent) -> Result<Answer, String> {
        let record = match &sent {
            Sent::Record(record) => record.clone(),
            Sent::Reply(n, reply) => {
                let unknown = format!("the host released no request {n}");
                let (capability, reply) = (self.released.get(*n).ok_or(unknown)?, reply.clone());
                let capability = capability.clone();
                Record::Reply { capability, reply }
            }
        };
        let answer = self.send(record);
        if answer.result.as_ref().is_ok_and(Answered::admits_event) {
            let reached = self.reached()?;
            self.publish(sent, reached);
        }
        Ok(answer)
    }

    fn checkpoint(&self, n: usize) -> String {
        api::checkpoint(n as u64, self.points[n].0)
    }

    /// A token edit: checked against the design file, then sent; the file is written once
    /// the host takes it, and as it was when either refuses. A host that states it refuses
    /// the verb is not asked, and the file is not read.
    fn edit(&mut self, app: Option<PathBuf>, record: Record) -> Result<Said, Refused> {
        let json =
            |v| serde_json::to_value(v).map_err(|e| Refused::new(Code::Malformed, e.to_string()));
        let (Record::SetToken { name, value }, None) = (&record, self.refuses(&record)) else {
            return json(self.send(record)).map(Said::Host);
        };
        let no_app = "the session acts for no app directory, so it holds no design to edit";
        let (app, mut answer) = (app.ok_or(Refused::new(Code::Malformed, no_app))?, None);
        if !app.with_extension("forma").exists() {
            let fix = format!("set-token {name}: add app.forma beside app.contract; it has none");
            let d = Diagnostic::new(ids::SESSION_REFUSED, fix).lost("Nothing ran.");
            let (at, result) = (self.at, Err(Box::new(d)));
            return json(Answer { at, result }).map(Said::Host);
        }
        let edit = exact_session_host::edit_token(
            app.parent().expect("app directory"),
            name,
            value,
            || {
                let taken = self.event(Sent::Record(record.clone()))?;
                let refused = taken.result.as_ref().err().map(|d| d.message.clone());
                answer = Some(taken);
                refused.map_or(Ok(()), Err)
            },
        );
        let refused = |e| {
            let message = format!("the design refused the edit: {e}");
            let d = Diagnostic::new(ids::SESSION_REFUSED, message).lost("Nothing ran.");
            Answer {
                at: self.at,
                result: Err(Box::new(d)),
            }
        };
        match (edit, answer) {
            (Ok((diff, design)), Some(taken)) => Ok(Said::Edited {
                diff,
                design,
                host: json(taken)?,
            }),
            (Err(e), answer) => json(answer.unwrap_or_else(|| refused(e))).map(Said::Host),
            (Ok(_), None) => unreachable!("the file is written only once the host took the edit"),
        }
    }
}

impl Held {
    /// A typed edit: checked against the app's source before the host is asked, then sent;
    /// the source is written once the host has taken it, and not at all when either
    /// refuses. A host that states it refuses the verb is not asked.
    fn styled(&mut self, app: Option<&Path>, record: Record) -> Result<Said, Refused> {
        let json =
            |v| serde_json::to_value(v).map_err(|e| Refused::new(Code::Malformed, e.to_string()));
        let (
            Record::SetStyle {
                test_id,
                property,
                value,
            },
            None,
        ) = (&record, self.refuses(&record))
        else {
            return json(self.send(record)).map(Said::Host);
        };
        let no_app = "the session acts for no app directory, so it holds no source to edit";
        let dir = app
            .and_then(Path::parent)
            .ok_or(Refused::new(Code::Malformed, no_app))?;
        let edit = match crate::edit::check(dir, test_id, property, value) {
            Ok(edit) => edit,
            Err(r) => {
                let target = matches!(r, crate::edit::Refusal::Target(_));
                let id = [ids::SESSION_REFUSED, ids::SESSION_NO_TARGET][target as usize];
                let title = format!("Read the rule for {}", id.name);
                let fix = Fix::command(title, Applicability::None, ["exact", "explain", id.name]);
                let d = Diagnostic::new(id, r.message())
                    .lost("Nothing ran.")
                    .fix(fix);
                let at = self.at;
                return json(Answer {
                    at,
                    result: Err(Box::new(d)),
                })
                .map(Said::Host);
            }
        };
        let malformed = |e: String| Refused::new(Code::Malformed, e);
        let taken = if let Launched::Staged(carrier) = &mut self.host {
            let digest = exact_session_host::revision_of(&[], edit.before.as_bytes());
            let commit = Box::new(|| crate::edit::commit(&edit));
            match carrier.staged_style(record.clone(), &digest, commit) {
                Ok(StyleAccepted {
                    at,
                    applied,
                    url,
                    work,
                }) => {
                    self.at = at;
                    self.remember(&work);
                    self.publish(Sent::Record(record), Self::reached_by(url, &work));
                    Answer {
                        at,
                        result: Ok(Answered::StyleSet(applied)),
                    }
                }
                Err((at, diagnostic)) => {
                    self.at = at;
                    Answer {
                        at,
                        result: Err(diagnostic),
                    }
                }
            }
        } else {
            let taken = self.event(Sent::Record(record)).map_err(malformed)?;
            if taken.result.is_ok() {
                let written = std::fs::write(&edit.path, &edit.after);
                written.map_err(|e| malformed(format!("{}: {e}", edit.path.display())))?;
            }
            taken
        };
        if taken.result.is_err() {
            return json(taken).map(Said::Host);
        }
        let (diff, host) = (edit.diff, json(taken)?);
        Ok(Said::Edited {
            diff,
            host,
            design: self.host.about().design.clone(),
        })
    }
}

/// The hosts a session holds, under its directory.
pub(crate) struct Running {
    hosts: Hosts,
    dir: PathBuf,
    /// The app's Contract, beside the design file token edits write; `None` for a session
    /// outside an app's `.exact` directory.
    app: Option<PathBuf>,
    held: BTreeMap<String, Held>,
    /// Records sent to any host, so that a wait on one is checked after each.
    pub sent: u64,
}

impl Running {
    /// A target names an existing host's publication; a read never launches a host.
    pub fn why_build(&mut self, subject: &str) -> Result<api::Why, String> {
        let name = subject
            .strip_suffix("/publication")
            .ok_or("name a target as <host>/publication")?;
        let held = self.held.get_mut(name).ok_or_else(|| {
            format!("no recorded target `{subject}`; open `{name}` before asking why")
        })?;
        match held.send(Record::Build).result {
            Ok(Answered::Build(record)) if record.target == subject => Ok(api::Why::Build(record)),
            Ok(Answered::Build(_)) => {
                Err("the host answered for another target; reopen this host".into())
            }
            Ok(_) => Err("the host did not return its build record; reopen this host".into()),
            Err(d) => Err(d.message),
        }
    }
    pub fn new(hosts: Hosts, dir: &Path, app: Option<&Path>) -> Running {
        let (dir, held, sent) = (dir.to_path_buf(), BTreeMap::new(), 0);
        let app = app.map(|app| app.join("app.contract"));
        Running {
            hosts,
            dir,
            app,
            held,
            sent,
        }
    }

    /// The host held by `name`, launched now if it is not yet running.
    pub fn get(&mut self, name: &str) -> Result<&mut Held, Refused> {
        let mut parts = Path::new(name).components();
        if !matches!(
            (parts.next(), parts.next()),
            (Some(std::path::Component::Normal(_)), None)
        ) {
            return Err(Refused::new(
                Code::NoHost,
                "a host name must be one directory component; use a name such as web#detail",
            ));
        }
        if !self.held.contains_key(name) {
            let failed = |e| Refused::new(Code::NoHost, format!("`{name}` did not launch: {e}"));
            let carrier = name.split('#').next().unwrap_or(name);
            if !self.hosts.carries(carrier) {
                return Err(failed(format!(
                    "the session holds no `{name}`; register its carrier"
                )));
            }
            let app = self
                .app
                .as_deref()
                .and_then(Path::parent)
                .unwrap_or(Path::new("."));
            let host = self
                .hosts
                .launch_resident(carrier, app, &self.dir.join(name))
                .map_err(failed)?;
            let (at, journal, released, reads) = (Revisions::default(), vec![], vec![], vec![]);
            let points = vec![(crate::digest(0, name.as_bytes()), Default::default())];
            let mut held = Held {
                host,
                at,
                journal,
                points,
                released,
                reads,
            };
            held.points[0].1 = held.reached().map_err(failed)?;
            self.held.insert(name.into(), held);
        }
        Ok(self.held.get_mut(name).expect("launched"))
    }

    /// The named host's checkpoint; empty when it is not running.
    pub fn checkpoint(&self, name: &str) -> String {
        (self.held.get(name)).map_or(String::new(), |h| h.checkpoint(h.journal.len()))
    }

    /// One record for the named host, as a client wrote it.
    pub fn record(&mut self, name: &str, record: serde_json::Value) -> Result<Said, Refused> {
        let malformed = |e: String| Refused::new(Code::Malformed, e);
        let record = serde_json::from_value(record).map_err(|e| malformed(e.to_string()))?;
        if record == Record::Close {
            let unheld = Refused::new(Code::NoHost, format!("the session holds no `{name}`"));
            if !self.hosts.carries(name.split('#').next().unwrap_or(name)) {
                return Err(unheld);
            }
            self.sent += 1;
            return Ok(Said::Closed(self.end(name).into_iter().collect()));
        }
        let app = self.app.clone();
        let held = self.get(name)?;
        if let Record::SetToken { .. } = record {
            self.sent += 1;
            return self.get(name)?.edit(app, record);
        }
        if let Record::SetStyle { .. } = record {
            self.sent += 1;
            return self.get(name)?.styled(app.as_deref(), record);
        }
        let answer = match record {
            Record::Relaunch | Record::Close => Err("the session relaunches hosts".into()),
            Record::Open(_)
            | Record::Press(_)
            | Record::Type { .. }
            | Record::Back
            | Record::Scroll { .. }
            | Record::Clock { .. } => held.event(Sent::Record(record)),
            Record::Reply { capability, reply } => {
                match held.released.iter().position(|c| *c == capability) {
                    Some(n) => held.event(Sent::Reply(n, reply)),
                    None => Ok(held.send(Record::Reply { capability, reply })),
                }
            }
            Record::Texts(id) => {
                let answer = held.send(Record::Texts(id.clone()));
                if let Ok(Answered::Texts(texts)) = &answer.result {
                    held.reads.push((held.journal.len(), id, texts.clone()));
                }
                Ok(answer)
            }
            record => Ok(held.send(record)),
        };
        self.sent += 1;
        let answer = serde_json::to_value(answer.map_err(malformed)?);
        answer.map(Said::Host).map_err(|e| malformed(e.to_string()))
    }

    /// Relaunch the named host and replay its journal to checkpoint `id`; refused when the
    /// replay does not reach the URL, requests and texts read there.
    pub fn reopen(&mut self, name: &str, id: &str) -> Result<Said, Refused> {
        self.sent += 1;
        let held = self.get(name)?;
        let message = format!("no checkpoint {id} on `{name}`'s journal");
        let n = (api::parse_checkpoint(id).map(|c| c.0 as usize))
            .filter(|&n| n <= held.journal.len() && held.checkpoint(n) == id)
            .ok_or(Refused::new(Code::UnknownCheckpoint, message))?;
        let not = |message: String| Refused::new(Code::NotReproduced, message);
        let relaunched = held.send(Record::Relaunch).result;
        if !matches!(relaunched, Ok(Answered::Relaunched)) {
            return Err(not(format!("`{name}` did not relaunch: {relaunched:?}")));
        }
        let (events, wanted) = (held.journal.split_off(0), held.points[n].1.clone());
        held.points.truncate(1);
        held.released.clear();
        held.reads.retain(|r| r.0 <= n);
        for (i, sent) in events.into_iter().take(n).enumerate() {
            match held.event(sent).map_err(not)?.result {
                Ok(answer) if answer.admits_event() => {}
                Ok(answer) => return Err(not(format!("event {i} replays refused: {answer:?}"))),
                Err(d) => return Err(not(format!("event {i} replays refused: {}", d.message))),
            }
        }
        let (_, reached) = (held.send(Record::Cancelled), held.reached().map_err(not)?);
        let mut differs = (reached != wanted).then(|| format!("{reached:?}, not {wanted:?}"));
        for (_, test_id, texts) in held.reads.clone().iter().filter(|r| r.0 == n) {
            match held.send(Record::Texts(test_id.clone())).result {
                Ok(Answered::Texts(t)) if t == *texts => {}
                now => differs = differs.or(Some(format!("`{test_id}`: {now:?}, not {texts:?}"))),
            }
        }
        let changed = "; the app or the host changed since";
        let differs = differs.map(|d| not(format!("the replay reaches {d}{changed}")));
        differs.map_or(Ok(Said::Url(reached.0)), Err)
    }

    /// Refuse unsupported observations before starting a wait; freeze its default revision.
    pub fn admit_wait(&mut self, name: &str, until: &mut Until) -> Result<(), Refused> {
        let held = self.get(name)?;
        match until {
            Until::Presented(wanted) if wanted.is_none() => {
                let answer = held.send(Record::Revisions);
                match answer.result {
                    Ok(Answered::Revisions) => *wanted = Some(answer.at.applied),
                    other => {
                        return Err(Refused::new(
                            Code::Busy,
                            format!("presented wait on `{name}`: {other:?}"),
                        ))
                    }
                }
            }
            Until::State { read, .. } => {
                let answer = match held.send(Record::State(read.clone())).result {
                    Ok(Answered::State(values)) => values,
                    other => Err(format!(
                        "{other:?}; install a host that answers state reads"
                    )),
                };
                if let Err(e) = crate::condition::values(until, answer) {
                    return Err(Refused::new(
                        Code::Busy,
                        format!("state wait on `{name}`: {e}"),
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether a wait's condition holds on the named host: what satisfied it, or the last
    /// value seen.
    pub fn holds(&mut self, name: &str, until: &Until) -> Result<String, String> {
        let held = self.get(name).map_err(|r| r.message)?;
        let (record, wanted) = match until {
            Until::State { read, .. } => {
                let answer = match held.send(Record::State(read.clone())).result {
                    Ok(Answered::State(values)) => values,
                    other => Err(format!("{other:?}")),
                };
                return crate::condition::evaluate(until, answer);
            }
            Until::Presented(wanted) => {
                let at = held.send(Record::Revisions).at;
                return crate::condition::presented(
                    at.applied,
                    at.applied,
                    at.presented,
                    wanted.unwrap_or(at.applied),
                    false,
                );
            }
            Until::Settled(ticket) => (Record::Requests, *ticket),
            Until::Shows { test_id, .. } => (Record::Texts(test_id.clone()), 0),
        };
        match (held.send(record).result, until) {
            (Ok(Answered::Requests(work)), _) => {
                let released = held.released.iter().any(|c| c.ticket == wanted);
                match (work.iter().any(|w| w.capability.ticket == wanted), released) {
                    (false, true) => Ok(format!("request {wanted} settled")),
                    (true, _) => Err(format!("request {wanted} outstanding")),
                    (false, false) => Err(format!("no request {wanted} was released")),
                }
            }
            (Ok(Answered::Texts(texts)), Until::Shows { test_id, text }) => match texts {
                texts if texts.contains(text) => Ok(format!("{texts:?}")),
                texts if texts.is_empty() => Err(format!("no node has test id {test_id}")),
                texts => Err(format!("{texts:?}")),
            },
            (other, _) => Err(format!("{other:?}")),
        }
    }

    /// Close the named host, if it runs, and forget it: its name and its answer, as JSON.
    fn end(&mut self, name: &str) -> Option<(String, serde_json::Value)> {
        let mut answer = self.held.remove(name)?.host.send(Record::Close);
        let dir = self.dir.join(name);
        let closed = matches!(answer.result, Ok(Answered::Closed));
        if let (true, Err(e)) = (closed && dir.exists(), std::fs::remove_dir_all(&dir)) {
            let (shown, path) = (dir.display(), dir.to_string_lossy().into_owned());
            let message = format!("`{name}` closed, and its directory {shown} stays: {e}");
            let rm = ["rm", "-r", &path];
            let fix = Fix::command("Remove it", Applicability::PossiblyWrong, rm);
            let d = Diagnostic::new(ids::CLI_INTERNAL, message).fix(fix);
            answer.result = Err(Box::new(d.host_fact(name, "its close left its directory")));
        }
        let answer = serde_json::to_value(answer).unwrap_or_else(|e| e.to_string().into());
        Some((name.into(), answer))
    }

    /// Close every host the session holds, in name order: each one's answer.
    pub fn close(&mut self) -> Vec<(String, serde_json::Value)> {
        let names: Vec<String> = self.held.keys().cloned().collect();
        names.iter().filter_map(|name| self.end(name)).collect()
    }
}

impl Running {
    /// Move one host to its open worker; the session retains every other host.
    pub(crate) fn detach(&mut self, name: &str) -> (Self, PathBuf) {
        let mut task = Self::new(
            self.hosts.clone(),
            &self.dir,
            self.app.as_deref().and_then(Path::parent),
        );
        if let Some(held) = self.held.remove(name) {
            task.held.insert(name.into(), held);
        }
        (task, self.dir.join(name))
    }
    /// The session's directory, which each host's and each verify's own is under.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }
    pub(crate) fn adopt(&mut self, mut task: Self) {
        self.held.append(&mut task.held);
        self.sent += task.sent;
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        self.close();
    }
}
