//! The check every host passes (LLP 1172.025 A2a). It drives the notes slice on a host
//! through its records and, as the reference, on the session's own engine through the
//! session's API, and compares URL, texts, requests, cancellations, verdicts and revisions
//! after every step. Then it relaunches the host, which must come back as launched, replays
//! the journal through the same records, which must reach the same state, and closes it.
//!
//! The steps are `apps/notes/slice.toml`'s, each taken whose every input is a host record
//! (an open, a press, a typing, a Back, a reply, an inspection); a step with any other input
//! (presentation, platform observations, token edits) is the engine's and is skipped. The
//! check reads a host only through [`Host`], so every carrier runs it as it is.
#![forbid(unsafe_code)]
use exact_engine_api::{Acknowledgement, Answered as Asked, Event, FailureKind, Question};
use exact_session::api::{Answer as Said, Op, Unrouted};
use exact_session::client::Client;
use exact_session_host::{Answer, Answered, Completion, Host, Record, Revisions, Through};
use exact_session_host::{CapabilityInfo as Cap, Diagnostic, Ticket, Verdict, Work};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::path::Path;

/// One observation the host answered otherwise than the reference.
#[derive(Debug, PartialEq)]
pub struct Failure {
    pub step: String,
    pub what: &'static str,
    pub host: String,
    pub reference: String,
}

#[derive(Deserialize)]
struct Slice {
    step: Vec<Step>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Step {
    name: String,
    construction: Option<String>,
    open: Option<String>,
    events: Vec<Input>,
    reply: Option<ReplyTo>,
    inspect: Option<String>,
    work: Vec<Label>,
    shows: BTreeMap<String, Vec<String>>,
    set_token: Option<toml::Value>,
    resize: Option<toml::Value>,
    acknowledge: bool,
    refuse: bool,
    shown: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Input {
    Press(String),
    Text(String, String),
    Back(bool),
    /// A platform observation: the engine's, not a record.
    Observed(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
struct ReplyTo {
    to: String,
    status: Option<u16>,
    body: Option<String>,
    failed: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Label {
    label: String,
}

/// An external event, as the journal keeps it: a reply names the reference's ticket.
#[derive(Clone)]
enum Act {
    Send(Record),
    Reply(Ticket, Completion),
}

/// A step's acts, each reply with the slice's label for its request.
type Acts = Vec<(Act, Option<String>)>;

/// What is read after a step, on either side; requests by order, without tickets.
#[derive(Debug, PartialEq)]
struct Seen {
    url: String,
    texts: Vec<Vec<String>>,
    requests: Vec<(String, String, String, bool)>,
}

/// The step's acts, or `None` when it has an input no host record carries.
fn acts(step: &Step, app: &Path) -> Result<Option<Acts>, String> {
    let engine_only = step.set_token.is_some() || step.resize.is_some() || step.shown.is_some();
    if engine_only
        || step.acknowledge
        || step.refuse
        || step.construction.as_deref() == Some("delivered")
    {
        return Ok(None);
    }
    let mut acts: Acts = step
        .open
        .iter()
        .map(|u| (Act::Send(Record::Open(u.clone())), None))
        .collect();
    for input in &step.events {
        acts.push((
            Act::Send(match input {
                Input::Press(id) => Record::Press(id.clone()),
                Input::Text(id, text) => Record::Type {
                    test_id: id.clone(),
                    text: text.clone(),
                },
                Input::Back(true) => Record::Back,
                Input::Back(false) => return Err("slice.toml: write back = true".into()),
                Input::Observed(_) => return Ok(None),
            }),
            None,
        ));
    }
    if let Some(r) = &step.reply {
        let completion = match (&r.failed, &r.body) {
            (Some(message), _) => Completion::Failed {
                kind: FailureKind::Network,
                message: message.clone(),
            },
            (None, body) => {
                let body = body.as_ref().map_or(Ok(vec![]), |b| {
                    std::fs::read(app.join(b)).map_err(|e| format!("{b}: {e}"))
                })?;
                Completion::Response {
                    status: r.status.unwrap_or(200),
                    headers: vec![],
                    body,
                }
            }
        };
        acts.push((Act::Reply(0, completion), Some(r.to.clone())));
    }
    acts.extend(
        step.inspect
            .iter()
            .map(|id| (Act::Send(Record::Inspect(id.clone())), None)),
    );
    Ok((!acts.is_empty()).then_some(acts))
}

struct Run<'h, H: Host> {
    host: &'h mut H,
    reference: Client,
    failures: Vec<Failure>,
    step: String,
    ids: Vec<String>,
    /// The host's last answer's revisions, and its applied revision at the last step.
    at: Revisions,
    stepped: u64,
    /// The slice's labels, each the reference's ticket.
    labels: BTreeMap<String, Ticket>,
    /// Released requests in their order of release: the reference's, and the host's.
    order: Vec<Cap>,
    hosted: Vec<Cap>,
    journal: Vec<Act>,
}

impl<H: Host> Run<'_, H> {
    fn fail(&mut self, what: &'static str, host: impl Debug, reference: impl Debug) {
        let (host, reference) = (format!("{host:?}"), format!("{reference:?}"));
        let step = self.step.clone();
        self.failures.push(Failure {
            step,
            what,
            host,
            reference,
        });
    }

    fn said(&self, op: Op) -> Said {
        self.reference
            .call(op)
            .unwrap_or_else(|r| panic!("the reference session refused: {r:?}"))
    }

    /// One record to the host. A verb the host refuses must be refused by name and nothing
    /// else; every answer's revisions only advance, presented never ahead of applied.
    fn send(&mut self, record: Record) -> Result<Answered, Box<Diagnostic>> {
        let about = self.host.about().clone();
        let refused = record
            .verb()
            .filter(|v| about.refuses.iter().any(|r| r == v));
        let relaunch = record == Record::Relaunch;
        let Answer { at, result } = self.host.send(record);
        if at.presented > at.applied || (at.applied < self.at.applied && !relaunch) {
            self.fail("revisions", at, self.at);
        }
        self.at = at;
        let by_name = |d: &Diagnostic, v: &str| {
            let host = d.host_fact.as_ref().map(|f| f.host.as_str());
            d.id == "cli.host-unsupported"
                && host == Some(about.host.as_str())
                && d.message.contains(&format!("`{v}`"))
        };
        match (result, refused) {
            (Err(d), Some(v)) if by_name(&d, v) => Err(d),
            (result, Some(v)) => {
                self.fail(
                    "refuses",
                    result.as_ref().map(|_| "an answer"),
                    format!("`{v}` refused by name"),
                );
                Err(Box::new(about.refusal(v)))
            }
            (Err(d), None) if d.id == "cli.host-unsupported" => {
                self.fail(
                    "refuses",
                    &d.message,
                    "an answer: the host does not state it refuses this",
                );
                Err(d)
            }
            (result, None) => result,
        }
    }

    /// Whether the host states it refuses this record's verb.
    fn refuses(&self, record: &Record) -> bool {
        let refuses = &self.host.about().refuses;
        record
            .verb()
            .is_some_and(|v| refuses.iter().any(|r| r == v))
    }

    fn texts(&mut self, id: &str) -> Vec<String> {
        match self.send(Record::Texts(id.into())) {
            Ok(Answered::Texts(texts)) => texts,
            other => vec![format!("{other:?}")],
        }
    }

    fn requests(&mut self) -> Vec<Work<Cap>> {
        match self.send(Record::Requests) {
            Ok(Answered::Requests(work)) => {
                let fresh: Vec<Cap> = work
                    .iter()
                    .map(|w| w.capability.clone())
                    .filter(|c| !self.hosted.contains(c))
                    .collect();
                self.hosted.extend(fresh);
                work
            }
            other => {
                self.fail("requests", other, "requests");
                vec![]
            }
        }
    }

    /// The host's state, read through its records.
    fn seen(&mut self) -> Seen {
        let url = match self.send(Record::Url) {
            Ok(Answered::Url(url)) => url,
            other => format!("{other:?}"),
        };
        let ids = self.ids.clone();
        let texts = ids.iter().map(|id| self.texts(id)).collect();
        let requests = self.requests().iter().map(described).collect();
        Seen {
            url,
            texts,
            requests,
        }
    }

    fn node(&self, test_id: &str) -> Option<u32> {
        match self.said(Op::Sync(Question::Find {
            test_id: test_id.into(),
        })) {
            Said::Answered(Asked::Node(node)) => node,
            _ => None,
        }
    }

    /// The reference's state, read through the session's API.
    fn reference_seen(&mut self) -> Seen {
        let Said::Url(url) = self.said(Op::Url) else {
            unreachable!()
        };
        let texts = (self.ids.clone().iter())
            .map(|id| {
                match self
                    .node(id)
                    .map(|node| self.said(Op::Sync(Question::Text { node })))
                {
                    Some(Said::Answered(Asked::Texts(t))) => t,
                    Some(other) => vec![format!("{other:?}")],
                    None => vec![],
                }
            })
            .collect();
        let Said::Work(work) = self.said(Op::Outstanding) else {
            unreachable!()
        };
        for w in &work {
            if !self.order.contains(&w.capability) {
                self.order.push(w.capability.clone());
            }
        }
        Seen {
            url,
            texts,
            requests: work.iter().map(described).collect(),
        }
    }

    /// Whether the reference published a revision since the last asking; each is presented.
    fn reference_published(&self) -> bool {
        let mut published = false;
        while let Said::Revision(Ok(Some(r))) = self.said(Op::TakeRevision) {
            let h = r.header;
            self.said(Op::Acknowledge(Acknowledgement::new(
                h.session,
                h.revision,
                h.generation,
            )));
            published = true;
        }
        published
    }

    fn act(&mut self, act: Act, label: Option<String>) {
        match act.clone() {
            Act::Send(Record::Open(url)) => {
                let host = match self.send(Record::Open(url.clone())) {
                    Ok(Answered::Opened(o)) => format!("{:?}", o.map_err(|u| u.reason)),
                    other => format!("{other:?}"),
                };
                let Said::Opened(o) = self.said(Op::Open(url)) else {
                    unreachable!()
                };
                let reference = format!("{:?}", o.map_err(|u: Unrouted| u.reason));
                if host != reference {
                    self.fail("opened", host, reference);
                }
            }
            Act::Send(Record::Inspect(id)) => {
                let host = match self.send(Record::Inspect(id.clone())) {
                    Ok(Answered::Inspected { file, site }) => {
                        Some((file, site.source.start, site.source.end, site.tokens))
                    }
                    _ => None,
                };
                let reference = self.node(&id).and_then(|node| {
                    let Said::Answered(Asked::Site(site)) =
                        self.said(Op::Sync(Question::Site { node }))
                    else {
                        return None;
                    };
                    let Said::Answered(Asked::Texts(files)) =
                        self.said(Op::Sync(Question::Sources))
                    else {
                        return None;
                    };
                    Some((
                        files.get(site.source.file as usize)?.clone(),
                        site.source.start,
                        site.source.end,
                        site.tokens,
                    ))
                });
                if host != reference && !self.refuses(&Record::Inspect(id)) {
                    self.fail("inspected", host, reference);
                }
            }
            Act::Send(record) => {
                let event = match &record {
                    Record::Press(id) => self.node(id).map(|node| Event::Press { node }),
                    Record::Type { test_id, text } => self.node(test_id).map(|node| Event::Text {
                        node,
                        text: text.clone(),
                    }),
                    _ => Some(Event::Back),
                };
                let platform = self.host.about().platform.is_some();
                let host = match self.send(record) {
                    Ok(Answered::Input { verdict, through }) => {
                        let wrong = match &through {
                            Through::Platform if !platform => {
                                Some("the engine: this host has no platform")
                            }
                            Through::Engine(why) if why.trim().is_empty() => {
                                Some("the engine, and why")
                            }
                            _ => None,
                        };
                        if let Some(want) = wrong {
                            self.fail("through", &through, want);
                        }
                        Some(verdict)
                    }
                    _ => None,
                };
                let reference = event.map(|e| match self.said(Op::Input(e)) {
                    Said::Verdict(v) => v,
                    _ => Verdict::Ended,
                });
                if host != reference {
                    self.fail("verdict", host, reference);
                }
            }
            Act::Reply(_, completion) => {
                let ticket = label.as_ref().and_then(|l| self.labels.get(l)).copied();
                let at = self.order.iter().position(|c| Some(c.ticket) == ticket);
                let (Some(reference), Some(capability)) = (
                    at.map(|i| self.order[i].clone()),
                    at.and_then(|i| self.hosted.get(i)).cloned(),
                ) else {
                    return self.fail("reply", label, "a request the host released");
                };
                let reference_ticket = reference.ticket;
                let host = match self.send(Record::Reply {
                    capability,
                    reply: completion.clone(),
                }) {
                    Ok(Answered::Replied(v)) => Some(v),
                    _ => None,
                };
                let Said::Verdict(v) = self.said(Op::Answer {
                    capability: reference,
                    reply: completion.clone(),
                }) else {
                    unreachable!()
                };
                if host != Some(v) {
                    self.fail("verdict", host, v);
                }
                return self.journal.push(Act::Reply(reference_ticket, completion));
            }
        }
        if !matches!(act, Act::Send(Record::Inspect(_))) {
            self.journal.push(act);
        }
    }

    /// Compare what both sides show after a step; label the reference's new requests.
    fn observe(&mut self, labels: &[Label]) {
        let published = self.reference_published();
        let Ok(Answered::Revisions) = self.send(Record::Revisions) else {
            return self.fail("revisions", "no answer", "revisions");
        };
        let applied = self.at.applied;
        if (applied > self.stepped) != published {
            self.fail(
                "revisions",
                (self.stepped, applied),
                format!("published: {published}"),
            );
        }
        self.stepped = applied;
        let Said::Work(released) = self.said(Op::TakeWork) else {
            unreachable!()
        };
        for (w, l) in released.iter().zip(labels) {
            self.labels.insert(l.label.clone(), w.capability.ticket);
        }
        let (seen, reference) = (self.seen(), self.reference_seen());
        if self.at.applied != applied {
            self.fail("texts", "read at another revision", applied);
        }
        if seen.url != reference.url {
            self.fail("url", &seen.url, &reference.url);
        }
        for ((id, host), want) in self
            .ids
            .clone()
            .iter()
            .zip(&seen.texts)
            .zip(&reference.texts)
        {
            if host != want {
                self.fail("texts", (id, host), want);
            }
        }
        if seen.requests != reference.requests {
            self.fail("requests", &seen.requests, &reference.requests);
        }
        let cancelled = match self.send(Record::Cancelled) {
            Ok(Answered::Cancelled(tickets)) => tickets,
            other => return self.fail("cancelled", other, "cancellations"),
        };
        // Each host ticket as the reference's ticket released in the same place.
        let paired = |t: &Ticket| {
            let at = self.hosted.iter().position(|c| c.ticket == *t);
            at.and_then(|i| self.order.get(i)).map(|c| c.ticket)
        };
        let host: Vec<Option<Ticket>> = cancelled.iter().map(paired).collect();
        let Said::Tickets(reference) = self.said(Op::TakeCancelled) else {
            unreachable!()
        };
        if host != reference.iter().copied().map(Some).collect::<Vec<_>>() {
            self.fail("cancelled", cancelled, reference);
        }
    }
}

fn described(w: &Work<Cap>) -> (String, String, String, bool) {
    let body = String::from_utf8_lossy(&w.body).into_owned();
    (w.method.clone(), w.url.clone(), body, w.forced)
}

/// Run the check on `host`, launched on the app at `app` and not yet sent a record. The
/// reference session keeps its state under `scratch`, which must be short enough for a
/// socket's path. Every failure is listed; none means the host conforms.
pub fn conform<H: Host>(host: &mut H, app: &Path, scratch: &Path) -> Result<Vec<Failure>, String> {
    let text =
        std::fs::read_to_string(app.join("slice.toml")).map_err(|e| format!("slice.toml: {e}"))?;
    let slice: Slice = toml::from_str(&text).map_err(|e| format!("slice.toml: {e}"))?;
    let ids: BTreeSet<String> = slice
        .step
        .iter()
        .flat_map(|s| s.shows.keys().cloned())
        .collect();
    let served = app.to_path_buf();
    let dir = scratch.join("reference");
    match exact_session::start(&dir, move || exact_session::interim(&served))? {
        exact_session::Started::New(_) => {}
        exact_session::Started::Attached => {
            return Err(format!("a session already answers at {}", dir.display()))
        }
    }
    let reference = Client::connect(&dir).map_err(|e| e.to_string())?;
    let (step, at, journal) = ("launch".to_string(), Revisions::default(), vec![]);
    let mut run = Run {
        host,
        reference,
        failures: vec![],
        step,
        ids: ids.into_iter().collect(),
        at,
        stepped: 0,
        labels: BTreeMap::new(),
        order: vec![],
        hosted: vec![],
        journal,
    };
    let launched = (run.seen(), run.at);
    for step in &slice.step {
        let Some(acts) = acts(step, app)? else {
            continue;
        };
        run.step = step.name.clone();
        for (act, label) in acts {
            run.act(act, label);
        }
        run.observe(&step.work);
    }
    let last = run.reference_seen();
    run.step = "relaunch".into();
    if !matches!(run.send(Record::Relaunch), Ok(Answered::Relaunched)) {
        run.fail("relaunch", "no relaunch", "relaunched");
    }
    run.hosted.clear();
    let fresh = (run.seen(), run.at);
    if fresh != launched {
        run.fail("relaunch", &fresh, &launched);
    }
    run.step = "replay".into();
    for act in run.journal.clone() {
        let record = match act {
            Act::Send(record) => record,
            Act::Reply(ticket, reply) => {
                let at = run.order.iter().position(|c| c.ticket == ticket);
                match at.and_then(|i| run.hosted.get(i)).cloned() {
                    Some(capability) => Record::Reply { capability, reply },
                    None => {
                        run.fail("replay", "no such request", ticket);
                        continue;
                    }
                }
            }
        };
        let _ = run.send(record);
        run.requests();
    }
    let replayed = run.seen();
    if replayed != last {
        run.fail("replay", &replayed, &last);
    }
    run.step = "close".into();
    let closed = matches!(run.send(Record::Close), Ok(Answered::Closed));
    let after = run.host.send(Record::Url).result;
    if !closed || after.is_ok() {
        run.fail("close", (closed, after.is_ok()), "closed, then refused");
    }
    let _ = run.reference.call(Op::Close);
    Ok(run.failures)
}
