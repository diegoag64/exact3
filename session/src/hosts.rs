//! The hosts a session holds by name (LLP 1172.025 A2a). Each is launched by the launcher
//! registered under its name, at the first record aimed at it, and keeps its own journal:
//! the opens, inputs and completions the session sent it since launch, each with the URL
//! and requests it reached. A completion names its request by its order of release since
//! launch, as the session first saw it among the host's requests, since a relaunched app
//! mints its own tickets. A checkpoint is a prefix of the journal. Scoped checkpoints
//! are specific to the launch that recorded them.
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
use exact_session_host::selection::{Identity, Query, Selection};
use exact_session_host::{
    same_request, Answer, Answered, CapabilityInfo, CheckedStyle, CheckedToken, Completion, Host,
    Launched, Record, Reopened, ReplayCheck, ReplayPoint, Revisions, StyleAccepted, Ticket, Work,
};
use std::collections::BTreeMap;
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};

pub use exact_session_host::Hosts;

/// An external event, as a host's journal keeps it.
#[derive(Clone, Debug)]
enum Sent {
    Record(Record),
    Styled(Record, String),
    ReopenedToken(Record, usize),
    /// A completion to the request released `n`th since launch.
    Reply(usize, Completion),
    Carrier,
    Selection(Option<Identity>),
}

/// A host's URL and outstanding requests in release order. Equality ignores capabilities.
#[derive(Clone, Debug, Default)]
struct Reached(String, Vec<Work<CapabilityInfo>>);

impl PartialEq for Reached {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
            && self.1.len() == other.1.len()
            && self.1.iter().zip(&other.1).all(|(a, b)| same_request(a, b))
    }
}

enum PointReached {
    Observed(Reached),
    Prior(usize),
}

impl From<Reached> for PointReached {
    fn from(reached: Reached) -> Self {
        Self::Observed(reached)
    }
}

type ReleaseKey = (u64, u64, u64, Ticket);

fn release_key(capability: &CapabilityInfo) -> ReleaseKey {
    (
        capability.session,
        capability.generation,
        capability.owner,
        capability.ticket,
    )
}

fn remember_releases(released: &mut Vec<CapabilityInfo>, work: &[Work<CapabilityInfo>]) {
    for item in work {
        if !released.contains(&item.capability) {
            released.push(item.capability.clone());
        }
    }
}

/// Wire aliases for work verified by a carrier's replay.
#[derive(Default)]
struct RestoredReleases {
    by_ticket: BTreeMap<Ticket, (CapabilityInfo, CapabilityInfo)>,
}
impl RestoredReleases {
    fn verified(before: &[Work<CapabilityInfo>], after: &[Work<CapabilityInfo>]) -> Self {
        let by_ticket = before
            .iter()
            .zip(after)
            .filter(|(old, new)| {
                old.capability.ticket == new.capability.ticket
                    && old.capability != new.capability
                    && same_request(old, new)
            })
            .map(|(old, new)| {
                (
                    new.capability.ticket,
                    (old.capability.clone(), new.capability.clone()),
                )
            })
            .collect();
        Self { by_ticket }
    }

    fn issued<'a>(&'a self, claimed: &'a CapabilityInfo) -> &'a CapabilityInfo {
        match self.by_ticket.get(&claimed.ticket) {
            Some((old, live)) if claimed == old => live,
            _ => claimed,
        }
    }

    fn publish(&self, work: &mut [Work<CapabilityInfo>]) {
        if self.by_ticket.is_empty() {
            return;
        }
        for work in work {
            if let Some((old, live)) = self.by_ticket.get(&work.capability.ticket) {
                if work.capability == *live {
                    work.capability.clone_from(old);
                }
            }
        }
    }
}

#[cfg(test)]
#[derive(Default)]
struct ReleaseProbe {
    lookups: usize,
    visits: usize,
    scan: bool,
}

struct ReplayScope {
    /// The replay cursor and the length of the request log at each checkpoint.
    points: Vec<(ReplayPoint, usize)>,
    wake: Option<Arc<()>>,
    releases: BTreeMap<ReleaseKey, usize>,
    #[cfg(test)]
    release_probe: ReleaseProbe,
}

pub(crate) struct Held {
    host: Launched,
    at: Revisions,
    /// Each event sent since launch.
    journal: Vec<Sent>,
    /// `points[n]`: the digest of the journal's first `n` events, and what they reached.
    points: Vec<(u64, PointReached)>,
    replay: Option<Box<ReplayScope>>,
    /// Every request released since launch, in order of release.
    released: Vec<CapabilityInfo>,
    aliases: RestoredReleases,
    /// The texts read under a test id after the journal's first `n` events.
    reads: Vec<(usize, String, Vec<String>)>,
    selection: Vec<(usize, Option<Identity>)>,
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
        let mut answer = self.host.send(record);
        self.at = answer.at;
        if let Ok(Answered::Requests(work)) = &mut answer.result {
            self.remember(work);
            self.aliases.publish(work);
        }
        answer
    }

    fn remember(&mut self, work: &[Work<CapabilityInfo>]) {
        if let Some(scope) = &mut self.replay {
            for work in work {
                #[cfg(test)]
                {
                    scope.release_probe.lookups += 1;
                    if scope.release_probe.scan {
                        for capability in &self.released {
                            std::hint::black_box(capability);
                            scope.release_probe.visits += 1;
                        }
                    }
                }
                let capability = &work.capability;
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    scope.releases.entry(release_key(capability))
                {
                    entry.insert(self.released.len());
                    self.released.push(capability.clone());
                }
            }
            return;
        }
        remember_releases(&mut self.released, work);
    }

    fn release_position(&self, capability: &CapabilityInfo) -> Option<usize> {
        let capability = self.aliases.issued(capability);
        if let Some(scope) = &self.replay {
            let &position = scope.releases.get(&release_key(capability))?;
            return (self.released[position] == *capability).then_some(position);
        }
        self.released.iter().position(|c| c == capability)
    }

    fn reached(&mut self) -> Result<Reached, String> {
        if self.replay.is_some() {
            let replay = self.host.calls().expect("scoped replay host");
            let Reopened { at, url, work } = replay.observe()?;
            self.at = at;
            self.remember(&work);
            return Ok(Self::reached_by(url, &work));
        }
        let (url, requests) = (self.send(Record::Url), self.send(Record::Requests));
        let (Ok(Answered::Url(url)), Ok(Answered::Requests(work))) = (url.result, requests.result)
        else {
            return Err("the host did not answer its URL and requests".into());
        };
        Ok(Self::reached_by(url, &work))
    }

    fn reached_by(url: String, work: &[Work<CapabilityInfo>]) -> Reached {
        Reached(url, work.to_vec())
    }

    fn reached_at(&self, point: usize) -> usize {
        match self.points[point].1 {
            PointReached::Observed(_) => point,
            PointReached::Prior(prior) => prior,
        }
    }

    fn observation(&self, point: usize) -> &Reached {
        let PointReached::Observed(reached) = &self.points[self.reached_at(point)].1 else {
            unreachable!("a checkpoint refers directly to the last observation");
        };
        reached
    }

    fn publish(&mut self, sent: Sent, reached: impl Into<PointReached>) {
        let mut at = self.points[self.journal.len()].0;
        if let Some(scope) = &mut self.replay {
            let replay = self.host.calls().expect("scoped replay host");
            let points = &mut scope.points;
            let point = replay.replay_point();
            if points
                .last()
                .is_some_and(|(prior, _)| prior.answer != point.answer)
            {
                at = crate::digest(at, &point.answer.to_le_bytes());
            }
            points.push((point, self.released.len()));
        }
        let input = match &sent {
            Sent::Selection(change) => format!("selection {change:?}"),
            Sent::ReopenedToken(record, _) => format!("reopen {record:?}"),
            other => format!("{other:?}"),
        };
        self.points
            .push((crate::digest(at, input.as_bytes()), reached.into()));
        self.journal.push(sent);
    }

    fn note_answers(&mut self) -> Result<bool, String> {
        if let Some(scope) = &self.replay {
            let replay = self.host.calls().expect("scoped replay host");
            if scope
                .points
                .last()
                .is_some_and(|(prior, _)| prior.answer != replay.replay_point().answer)
            {
                let Reopened { at, url, work } = replay.observe()?;
                self.at = at;
                self.remember(&work);
                let reached = Self::reached_by(url, &work);
                self.publish(Sent::Carrier, reached);
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn attach_wake(&mut self, name: &str, owner: Option<&mpsc::Sender<crate::Msg>>) {
        if let Some(scope) = &mut self.replay {
            let host = self.host.calls().expect("scoped replay host");
            let Some(owner) = owner else {
                host.set_wake(None);
                return;
            };
            let tag = Arc::new(());
            let key = tag.clone();
            let name: Arc<str> = name.into();
            let tell = owner.clone();
            host.set_wake(Some(Arc::new(move || {
                let _ = tell.send(crate::Msg::Hosted(name.clone(), key.clone()));
            })));
            scope.wake = Some(tag);
        }
    }

    fn detach_wake(&mut self) {
        if self
            .replay
            .as_mut()
            .and_then(|scope| scope.wake.take())
            .is_some()
        {
            self.host
                .calls()
                .expect("scoped replay host")
                .set_wake(None);
        }
    }

    fn replay_record(sent: &Sent, released: &[CapabilityInfo]) -> Result<Record, String> {
        match sent {
            Sent::Record(record) | Sent::Styled(record, _) => Ok(record.clone()),
            Sent::Reply(n, reply) => {
                let unknown = format!("the host released no request {n}");
                let capability = released.get(*n).ok_or(unknown)?.clone();
                Ok(Record::Reply {
                    capability,
                    reply: reply.clone(),
                })
            }
            Sent::Selection(_) | Sent::ReopenedToken(..) => {
                unreachable!("this event has no carrier replay record")
            }
            Sent::Carrier => Err("recorded carrier answers need scoped replay".into()),
        }
    }

    /// Send an event and, unless it was refused, journal it with what it reached.
    fn event(&mut self, sent: Sent) -> Result<Answer, String> {
        let record = Self::replay_record(&sent, &self.released)?;
        let answer = self.send(record);
        if answer.result.as_ref().is_ok_and(Answered::admits_event) {
            let reached = self.reached()?;
            self.publish(sent, reached);
        }
        Ok(answer)
    }

    fn reopen_in_place(&mut self, n: usize, app: Option<&Path>) -> Result<String, String> {
        for event in &self.journal[n..] {
            let path = match event {
                Sent::Styled(_, file) => file,
                Sent::Record(Record::SetToken { .. }) | Sent::ReopenedToken(..) => "app.forma",
                _ => continue,
            };
            return Err(format!(
                "The checkpoint predates the saved edit in {path}; revert that edit before reopening"
            ));
        }
        if let Some(app) = app {
            if exact_session_host::revision(app)? != self.host.about().design {
                return Err(
                    "app.contract or app.forma changed since publication; open a new session"
                        .into(),
                );
            }
        }
        let wanted = self.observation(n).clone();
        let base = self.journal[..n]
            .iter()
            .rposition(|sent| matches!(sent, Sent::ReopenedToken(..)));
        let base_url = base.map(|i| self.observation(i + 1).0.clone());
        let journal = &self.journal[..n];
        let points = &self.points[..=n];
        let checks = self.reads.iter().filter(|(point, _, _)| *point == n);
        let mut reached_at = Revisions::default();
        let mut released = vec![];
        let Launched::InPlace(carrier) = &mut self.host else {
            unreachable!("the in-place carrier stages its replay");
        };
        carrier.replay_checkpoint(&mut |host| {
            let mut start = 0;
            let mut current_url = String::new();
            if let Some((base, url)) = base.zip(base_url.as_ref()) {
                let Sent::ReopenedToken(_, prior) = &journal[base] else {
                    unreachable!()
                };
                released.extend_from_slice(&self.released[..*prior]);
                Self::replay_url(host, url)?;
                let (_, reached) = Self::observe(host)?;
                remember_releases(&mut released, &reached.1);
                current_url = reached.0;
                start = base + 1;
            }
            for (i, event) in journal.iter().enumerate().skip(start) {
                if matches!(
                    event,
                    Sent::Selection(_) | Sent::Styled(..) | Sent::Record(Record::SetToken { .. })
                ) {
                    if let PointReached::Observed(expected) = &points[i + 1].1 {
                        if current_url != expected.0 {
                            Self::replay_url(host, &expected.0)?;
                            let (_, reached) = Self::observe(host)?;
                            remember_releases(&mut released, &reached.1);
                            current_url = reached.0;
                        }
                    }
                }
                if matches!(event, Sent::Selection(_)) {
                    continue;
                }
                let record = Self::replay_record(event, &released)?;
                let answer = host.send(record);
                if !answer.result.as_ref().is_ok_and(Answered::admits_event) {
                    return Err(format!("Event {i} replays refused: {:?}", answer.result));
                }
                let (_, reached) = Self::observe(host)?;
                remember_releases(&mut released, &reached.1);
                current_url = reached.0;
            }
            let (at, reached) = Self::observe(host)?;
            reached_at = at;
            if reached != wanted {
                return Err(format!(
                    "The replay reaches {reached:?}, expected {wanted:?}"
                ));
            }
            for (_, test_id, expected) in checks.clone() {
                match host.send(Record::Texts(test_id.clone())).result {
                    Ok(Answered::Texts(actual)) if &actual == expected => {}
                    actual => {
                        return Err(format!(
                            "`{test_id}` replays as {actual:?}, expected {expected:?}"
                        ));
                    }
                }
            }
            Ok(())
        })?;
        self.at = reached_at;
        self.released = released;
        self.journal.truncate(n);
        self.points.truncate(n + 1);
        self.reads.retain(|(point, _, _)| *point <= n);
        self.selection.retain(|(point, _)| *point <= n);
        Ok(wanted.0)
    }

    fn replay_url(host: &mut dyn Host, url: &str) -> Result<(), String> {
        match host.send(Record::Open(url.to_owned())).result {
            Ok(Answered::Opened(Ok(_))) => Ok(()),
            result => Err(format!("Open the replay at {url}: {result:?}")),
        }
    }

    fn checkpoint(&self, n: usize) -> String {
        api::checkpoint(n as u64, self.points[n].0)
    }

    /// A token edit: checked against the design file, then sent; the file is written once
    /// the host takes it, and as it was when either refuses. A host that states it refuses
    /// the verb is not asked, and the file is not read.
    fn edit(
        &mut self,
        app: Option<PathBuf>,
        record: Record,
        permit: Option<&crate::paint_requests::Permit>,
    ) -> Result<Said, Refused> {
        let json =
            |v| serde_json::to_value(v).map_err(|e| Refused::new(Code::Malformed, e.to_string()));
        let (Record::SetToken { name, value, range }, None) = (&record, self.refuses(&record))
        else {
            return json(self.send(record)).map(Said::Host);
        };
        let no_app = "the session acts for no app directory, so it holds no design to edit";
        let (app, mut answer) = (app.ok_or(Refused::new(Code::Malformed, no_app))?, None);
        if matches!(self.host, Launched::InPlace(_)) {
            return self.edit_kept_design(&app, record, permit);
        }
        if range.is_some() {
            let d = Diagnostic::new(
                ids::SESSION_REFUSED,
                format!("`{name}`: use a kept web session to supply a dial range"),
            )
            .lost("Nothing ran.");
            return json(Answer {
                at: self.at,
                result: Err(Box::new(d)),
            })
            .map(Said::Host);
        }
        if contract::design_path(&app).is_none() {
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
    fn edit_kept_design(
        &mut self,
        app: &Path,
        record: Record,
        permit: Option<&crate::paint_requests::Permit>,
    ) -> Result<Said, Refused> {
        let malformed = |e: String| Refused::new(Code::Malformed, e);
        let host_answer =
            |answer: Answer| serde_json::to_value(answer).map_err(|e| malformed(e.to_string()));
        let Launched::InPlace(carrier) = &mut self.host else {
            unreachable!("only a kept carrier prepares and stages its design")
        };
        let dir = app.parent().expect("app directory");
        if exact_session_host::revision(dir).map_err(malformed)? != carrier.about().design {
            let diagnostic = Diagnostic::new(
                ids::SESSION_REFUSED,
                "The app changed since the page was published. Reopen it before editing.",
            )
            .lost("Nothing ran.");
            return host_answer(Answer {
                at: self.at,
                result: Err(Box::new(diagnostic)),
            })
            .map(Said::Host);
        }
        let path = contract::design_path(app);
        let mut staged = None;
        let mut diff = Vec::new();
        let holder = carrier.edit_holder().clone();
        let mut stage = |before: &str, after: &str| {
            let path = path
                .as_deref()
                .ok_or("The app has no selected design. Reopen it after adding one.")?;
            staged = Some(crate::edit::stage_text_for(
                path,
                before,
                after,
                holder.clone(),
            )?);
            for (old, new) in before.lines().zip(after.lines()) {
                if old != new {
                    diff.extend([format!("-{old}"), format!("+{new}")]);
                }
            }
            Ok(())
        };
        let checked = CheckedToken {
            stage: &mut stage,
            claim: &|| permit.is_none_or(crate::paint_requests::Permit::publish),
        };
        let mut taken = carrier.send_token(record.clone(), checked);
        if !matches!(taken.result, Ok(Answered::TokenSet(_))) {
            return host_answer(taken).map(Said::Host);
        }
        let stage = staged.expect("a kept design is staged before the carrier sends it");
        let sent = if matches!(
            taken.result,
            Ok(Answered::TokenSet(exact_session_host::Applied::Reopen))
        ) {
            Sent::ReopenedToken(record, self.released.len())
        } else {
            Sent::Record(record)
        };
        self.commit_offer(stage, sent, &mut taken)?;
        Ok(Said::Edited {
            diff,
            host: host_answer(taken)?,
            design: self.host.about().design.clone(),
        })
    }

    fn commit_offer(
        &mut self,
        stage: crate::edit::Staged,
        sent: Sent,
        taken: &mut Answer,
    ) -> Result<(), Refused> {
        let Launched::InPlace(carrier) = &mut self.host else {
            unreachable!("only a kept carrier can offer an edit")
        };
        let position = stage.commit().and_then(|committed| {
            carrier.position(false).map_err(|error| {
                let error = format!("Read the edit URL and outstanding work: {error}");
                match committed.restore() {
                    Ok(()) => error,
                    Err(restore) => format!("{error}; restore: {restore}"),
                }
            })
        });
        let frame = match position {
            Ok(frame) => frame,
            Err(error) => {
                let refusal = match carrier.decide_edit(false) {
                    Ok(_) => error,
                    Err(reload) => format!("{error}; restore the accepted page: {reload}"),
                };
                return Err(Refused::new(Code::EditRefused, refusal));
            }
        };
        self.at = frame.at;
        self.remember(&frame.work);
        self.publish(sent, Reached(frame.url, frame.work));
        taken.at = frame.at;
        let Launched::InPlace(carrier) = &mut self.host else {
            unreachable!("only a kept carrier can offer an edit")
        };
        let reloaded = carrier.decide_edit(true).map_err(|error| {
            Refused::new(
                Code::Busy,
                format!("The edit was saved. Reload its publication: {error}"),
            )
        })?;
        if let Some(at) = reloaded {
            self.at = at;
            taken.edit_reloaded(at);
        }
        Ok(())
    }

    fn observe(host: &mut dyn Host) -> Result<(Revisions, Reached), String> {
        let url = host.send(Record::Url);
        let Ok(Answered::Url(url)) = url.result else {
            return Err(format!("Read the edit URL: {:?}", url.result));
        };
        let requests = host.send(Record::Requests);
        let at = requests.at;
        let Ok(Answered::Requests(work)) = requests.result else {
            return Err(format!(
                "Read the edit's outstanding work: {:?}",
                requests.result
            ));
        };
        Ok((at, Reached(url, work)))
    }

    /// Check the authored edit before offering it to the carrier.
    /// The source is written once the host has taken it, and only if both accept.
    /// A host that states it refuses the verb is not asked.
    fn styled(
        &mut self,
        app: Option<&Path>,
        record: Record,
        permit: Option<&crate::paint_requests::Permit>,
    ) -> Result<Said, Refused> {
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
        let refused = |at, r: crate::edit::Refusal, range| {
            let target = matches!(r, crate::edit::Refusal::Target(_));
            let id = [ids::SESSION_REFUSED, ids::SESSION_NO_TARGET][target as usize];
            let title = format!("Read the rule for {}", id.name);
            let fix = Fix::command(title, Applicability::None, ["exact", "explain", id.name]);
            let mut d = Diagnostic::new(id, r.message())
                .lost("Nothing ran.")
                .fix(fix);
            d.range = range;
            json(Answer {
                at,
                result: Err(Box::new(d)),
            })
            .map(Said::Host)
        };
        let in_place = matches!(self.host, Launched::InPlace(_));
        let edit = if in_place {
            crate::edit::locate(dir, test_id, property, value, true)
        } else {
            crate::edit::check(dir, test_id, property, value)
        };
        let edit = match edit {
            Ok(edit) => edit,
            Err(r) => return refused(self.at, r, None),
        };
        let malformed = |e: String| Refused::new(Code::Malformed, e);
        let taken =
            if let Launched::InPlace(carrier) = &mut self.host {
                // The candidate and the live carrier must describe the same checked inputs.
                if exact_session_host::revision(dir).map_err(malformed)? != carrier.about().design {
                    return refused(self.at, crate::edit::Refusal::Compile(
                    "the app changed since the page was published; reopen it before editing".into()
                ), None);
                }
                if permit.is_some_and(crate::paint_requests::Permit::superseded) {
                    return json(exact_session_host::superseded_edit(self.at, "set-style"))
                        .map(Said::Host);
                }
                let compiled = match crate::edit::mapped(&edit) {
                    Ok(compiled) => compiled,
                    Err(error) => {
                        let file = error.file.as_deref().unwrap_or(&edit.path);
                        let text = if file == edit.path {
                            Some(edit.after.clone())
                        } else {
                            std::fs::read_to_string(file).ok()
                        };
                        let range = text.map(|text| {
                            let line = text
                                .split_inclusive('\n')
                                .take(error.span.line.saturating_sub(1) as usize)
                                .map(str::len)
                                .sum::<usize>();
                            exact_diag::Range::in_text(
                                file.strip_prefix(dir).unwrap_or(file).to_string_lossy(),
                                &text,
                                line + error.span.col.saturating_sub(1) as usize,
                                line + error.span.end_col.saturating_sub(1) as usize,
                            )
                        });
                        return refused(
                            self.at,
                            crate::edit::compile_refusal(error, dir, None),
                            range,
                        );
                    }
                };
                let staged = match crate::edit::stage_text_for(
                    &edit.path,
                    &edit.before,
                    &edit.after,
                    carrier.edit_holder().clone(),
                ) {
                    Ok(staged) => staged,
                    Err(error) => {
                        return refused(self.at, crate::edit::Refusal::Compile(error), None);
                    }
                };
                let claim = || permit.is_none_or(crate::paint_requests::Permit::publish);
                let checked = CheckedStyle {
                    before: &edit.before,
                    after: &edit.after,
                    compiled: &compiled,
                    range: crate::authored::Shift::range(&edit.before, edit.at),
                    claim: &claim,
                };
                let mut taken = carrier.send_style(record.clone(), checked);
                if taken.result.as_ref().is_ok_and(Answered::admits_event) {
                    let file = edit
                        .path
                        .strip_prefix(dir)
                        .unwrap_or(&edit.path)
                        .to_string_lossy();
                    self.commit_offer(staged, Sent::Styled(record, file.into_owned()), &mut taken)?;
                }
                taken
            } else if let Some(carrier) = self.host.staged() {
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
                    crate::edit::commit(&edit).map_err(malformed)?;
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
    owner: Option<mpsc::Sender<crate::Msg>>,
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
    pub fn new(
        hosts: Hosts,
        dir: &Path,
        app: Option<&Path>,
        owner: Option<mpsc::Sender<crate::Msg>>,
    ) -> Running {
        let (dir, held, sent) = (dir.to_path_buf(), BTreeMap::new(), 0);
        let app = app.map(|app| app.join("app.contract"));
        Running {
            hosts,
            dir,
            app,
            held,
            sent,
            owner,
        }
    }

    pub fn owner(&self) -> mpsc::Sender<crate::Msg> {
        self.owner.as_ref().expect("resident session owner").clone()
    }

    pub fn hear(&mut self, name: &str, key: &Arc<()>) {
        let Some(held) = self.held.get_mut(name) else {
            return;
        };
        let wake = held.replay.as_ref().and_then(|scope| scope.wake.as_ref());
        if !wake.is_some_and(|tag| Arc::ptr_eq(tag, key)) {
            return;
        }
        let carrier = held.host.calls().expect("scoped replay host");
        let woke = carrier.wake();
        let progress = held.note_answers();
        if matches!(progress, Ok(true)) {
            self.sent += 1;
        }
        if let Err(error) = woke.and(progress.map(drop)) {
            eprintln!(
                "{name} carrier notice refused: {error}. Inspect the host or reopen its checkpoint."
            );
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
            let mut host = self
                .hosts
                .launch_resident(carrier, app, &self.dir.join(name))
                .map_err(failed)?;
            let (at, journal, released, reads) = (Revisions::default(), vec![], vec![], vec![]);
            let replay = host.calls().map(|replay| {
                Box::new(ReplayScope {
                    points: vec![(replay.replay_point(), 0)],
                    wake: None,
                    releases: BTreeMap::new(),
                    #[cfg(test)]
                    release_probe: ReleaseProbe::default(),
                })
            });
            let initial = if replay.is_some() {
                RandomState::new().hash_one(name)
            } else {
                crate::digest(0, name.as_bytes())
            };
            let points = vec![(initial, PointReached::Observed(Reached::default()))];
            let mut held = Held {
                host,
                at,
                journal,
                points,
                replay,
                released,
                aliases: RestoredReleases::default(),
                reads,
                selection: vec![],
            };
            held.points[0].1 = held.reached().map_err(failed)?.into();
            if let Some(scope) = &mut held.replay {
                scope.points[0].1 = held.released.len();
            }
            held.attach_wake(name, self.owner.as_ref());
            self.held.insert(name.into(), held);
        }
        let held = self.held.get_mut(name).expect("launched");
        if let Launched::InPlace(carrier) = &mut held.host {
            carrier
                .ready()
                .map_err(|error| Refused::new(Code::Busy, error))?;
        }
        Ok(held)
    }

    /// The named host's checkpoint; empty when it is not running.
    pub fn checkpoint(&self, name: &str) -> String {
        (self.held.get(name)).map_or(String::new(), |h| h.checkpoint(h.journal.len()))
    }

    pub fn selection(&mut self, name: &str, query: Query) -> Result<Said, Refused> {
        let Some(held) = self.held.get_mut(name) else {
            if query == Query::Current {
                return Ok(Said::Selection(Ok(Selection::unselected())));
            }
            return Err(Refused::new(
                Code::Busy,
                format!("open `{name}` before selecting a node"),
            ));
        };
        let current = held.selection.last().and_then(|(_, mount)| mount.as_ref());
        let mut identity = None;
        let result = match query.candidate(current) {
            Some(candidate) => {
                let record = Record::SelectNode(candidate);
                let answer = if let Launched::InPlace(carrier) = &mut held.host {
                    carrier.send(record)
                } else {
                    held.send(record)
                };
                match answer.result {
                    Ok(Answered::SelectionRead(mut found)) => {
                        if let Ok(found) = &mut found {
                            identity = found.identity.take();
                        }
                        Selection::from_read(found, answer.at.presented)
                    }
                    Ok(Answered::SelectionStale(stale)) => Ok(Selection::Stale(stale)),
                    Ok(other) => Err(format!("selection received {other:?}; reopen the host")),
                    Err(error) if error.id == ids::CLI_HOST_UNSUPPORTED.name => {
                        return serde_json::to_value(Answer {
                            at: answer.at,
                            result: Err(error),
                        })
                        .map(Said::Host)
                        .map_err(|e| Refused::new(Code::Malformed, e.to_string()));
                    }
                    Err(error) => Err(error.message),
                }
            }
            None => Ok(Selection::unselected()),
        };
        if matches!(
            (&query, &result),
            (Query::Select(_), Ok(Selection::Mounted(_)))
        ) && identity.is_none()
        {
            return Ok(Said::Selection(Err(
                "the host supplied no authored identity; reopen the host and select again".into(),
            )));
        }
        if result.is_ok() {
            let current = held.selection.last().and_then(|(_, mount)| mount.as_ref());
            if let Some(change) = query.change(identity, current) {
                let reached = if let Launched::InPlace(carrier) = &mut held.host {
                    match carrier.position(matches!(query, Query::Select(_))) {
                        Ok(frame) => {
                            held.at = frame.at;
                            held.remember(&frame.work);
                            PointReached::Observed(Reached(frame.url, frame.work))
                        }
                        Err(error) => return Ok(Said::Selection(Err(error))),
                    }
                } else {
                    PointReached::Prior(held.reached_at(held.journal.len()))
                };
                held.publish(Sent::Selection(change.clone()), reached);
                held.selection.push((held.journal.len(), change));
            }
        }
        Ok(Said::Selection(result))
    }

    pub fn checked_edit(
        &mut self,
        name: &str,
        record: Record,
        permit: &crate::paint_requests::Permit,
    ) -> Result<Said, Refused> {
        if permit.superseded() {
            let at = self
                .held
                .get(name)
                .map_or_else(Revisions::default, |host| host.at);
            let verb = record.verb().expect("an edit names its verb");
            return serde_json::to_value(exact_session_host::superseded_edit(at, verb))
                .map(Said::Host)
                .map_err(|error| Refused::new(Code::Malformed, error.to_string()));
        }
        let app = self.app.clone();
        self.sent += 1;
        let host = self.get(name)?;
        match record {
            Record::SetStyle { .. } => host.styled(app.as_deref(), record, Some(permit)),
            Record::SetToken { .. } => host.edit(app, record, Some(permit)),
            _ => unreachable!("only an edit is offered for supersession"),
        }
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
            return self.get(name)?.edit(app, record, None);
        }
        if let Record::SetStyle { .. } = record {
            self.sent += 1;
            return self.get(name)?.styled(app.as_deref(), record, None);
        }
        let mut read = None;
        let answer = match record {
            Record::Relaunch | Record::Close => Err("the session relaunches hosts".into()),
            Record::Open(_)
            | Record::Press(_)
            | Record::Type { .. }
            | Record::Back
            | Record::Scroll { .. }
            | Record::Clock { .. } => held.event(Sent::Record(record)),
            Record::Reply { capability, reply } => match held.release_position(&capability) {
                Some(n) => held.event(Sent::Reply(n, reply)),
                None => Ok(held.send(Record::Reply { capability, reply })),
            },
            Record::Texts(id) => {
                let answer = held.send(Record::Texts(id.clone()));
                read = Some(id);
                Ok(answer)
            }
            record => Ok(held.send(record)),
        };
        let progress = held.note_answers();
        let answer = answer.and_then(|answer| {
            progress?;
            if let (Some(id), Ok(Answered::Texts(texts))) = (read, &answer.result) {
                held.reads.push((held.journal.len(), id, texts.clone()));
            }
            Ok(answer)
        });
        self.sent += 1;
        let answer = serde_json::to_value(answer.map_err(malformed)?);
        answer.map(Said::Host).map_err(|e| malformed(e.to_string()))
    }

    /// Relaunch the named host and replay its journal to checkpoint `id`; refused when the
    /// replay does not reach the URL, requests and texts read there.
    pub fn reopen(&mut self, name: &str, id: &str) -> Result<Said, Refused> {
        self.sent += 1;
        let app = self.app.clone();
        let held = self.get(name)?;
        let message = format!("no checkpoint {id} on `{name}`'s journal");
        let n = (api::parse_checkpoint(id).map(|c| c.0 as usize))
            .filter(|&n| n <= held.journal.len() && held.checkpoint(n) == id)
            .ok_or(Refused::new(Code::UnknownCheckpoint, message))?;
        let not = |message: String| Refused::new(Code::NotReproduced, message);
        let reached_at = held.reached_at(n);
        if let Some(scope) = &mut held.replay {
            let replay = held.host.calls().expect("scoped replay host");
            let points = &mut scope.points;
            let PointReached::Observed(wanted) = &held.points[reached_at].1 else {
                unreachable!("a checkpoint observation");
            };
            let first = held.reads.partition_point(|r| r.0 < n);
            let end = held.reads.partition_point(|r| r.0 <= n);
            let check = ReplayCheck {
                reached: &|url, work| {
                    let reached = Held::reached_by(url, work);
                    if &reached == wanted {
                        Ok(())
                    } else {
                        Err(format!(
                            "the replay reaches {reached:?}, expected {wanted:?}"
                        ))
                    }
                },
                texts: &held.reads[first..end],
            };
            let (point, released) = points[n];
            let Reopened { at, url, work } = replay.reopen(point, check).map_err(not)?;
            points.truncate(n + 1);
            held.selection.retain(|(after, _)| *after <= n);
            held.journal.truncate(n);
            held.points.truncate(n + 1);
            held.reads.truncate(end);
            held.at = at;
            for capability in held.released.drain(released..) {
                scope.releases.remove(&release_key(&capability));
            }
            held.remember(&work);
            return Ok(Said::ReopenedHost {
                url,
                text_verified: first != end,
            });
        }
        if matches!(held.host, Launched::InPlace(_)) {
            return held
                .reopen_in_place(n, app.as_deref().and_then(Path::parent))
                .map(Said::Url)
                .map_err(not);
        }
        let relaunched = held.host.send(Record::Relaunch);
        match relaunched.result {
            Ok(Answered::Relaunched) => {}
            Err(diagnostic) => return Err(not(diagnostic.message)),
            result => return Err(not(format!("`{name}` did not relaunch: {result:?}"))),
        }
        let PointReached::Observed(wanted) = &held.points[reached_at].1 else {
            unreachable!("a checkpoint observation");
        };
        let mut released = Vec::new();
        for (i, sent) in held.journal[..n].iter().enumerate() {
            if matches!(sent, Sent::Selection(_)) {
                continue;
            }
            let record = Held::replay_record(sent, &released).map_err(not)?;
            match held.host.send(record).result {
                Ok(answer) if answer.admits_event() => {}
                Ok(answer) => return Err(not(format!("event {i} replays refused: {answer:?}"))),
                Err(d) => return Err(not(format!("event {i} replays refused: {}", d.message))),
            }
            let (_, reached) = Held::observe(&mut held.host).map_err(not)?;
            remember_releases(&mut released, &reached.1);
        }
        held.host.send(Record::Cancelled);
        let (mut at, reached) = Held::observe(&mut held.host).map_err(not)?;
        remember_releases(&mut released, &reached.1);
        let mut differs = (&reached != wanted).then(|| format!("{reached:?}, not {wanted:?}"));
        for (_, test_id, texts) in held.reads.iter().filter(|r| r.0 == n) {
            let answer = held.host.send(Record::Texts(test_id.clone()));
            at = answer.at;
            match answer.result {
                Ok(Answered::Texts(t)) if t == *texts => {}
                now => differs = differs.or(Some(format!("`{test_id}`: {now:?}, not {texts:?}"))),
            }
        }
        if let Some(message) = differs {
            return Err(not(format!(
                "the replay reaches {message}; the app or the host changed since"
            )));
        }
        held.at = at;
        if held.host.about().host == exact_session_host::ENGINE {
            held.aliases = RestoredReleases::verified(&wanted.1, &reached.1);
        }
        held.released = released;
        held.journal.truncate(n);
        held.points.truncate(n + 1);
        held.reads.retain(|r| r.0 <= n);
        held.selection.retain(|(after, _)| *after <= n);
        Ok(Said::Url(reached.0))
    }

    /// Refuse unsupported observations before starting a wait; freeze its default revision.
    pub fn admit_wait(&mut self, name: &str, until: &mut Until) -> Result<(), Refused> {
        let held = self.get(name)?;
        let admitted = (|| {
            match until {
                Until::Presented(wanted) if wanted.is_none() => {
                    let answer = held.send(Record::Revisions);
                    match answer.result {
                        Ok(Answered::Revisions) => *wanted = Some(answer.at.applied),
                        other => {
                            return Err(Refused::new(
                                Code::Busy,
                                format!("presented wait on `{name}`: {other:?}"),
                            ));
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
        })();
        let progress = held
            .note_answers()
            .map_err(|message| Refused::new(Code::Busy, message));
        if progress? {
            self.sent += 1;
        }
        admitted
    }

    /// Whether a wait's condition holds on the named host: what satisfied it, or the last
    /// value seen.
    pub fn holds(&mut self, name: &str, until: &Until) -> Result<String, String> {
        let held = self.get(name).map_err(|r| r.message)?;
        let result = Self::observe_condition(held, until);
        if held.note_answers()? {
            self.sent += 1;
        }
        result
    }

    fn observe_condition(held: &mut Held, until: &Until) -> Result<String, String> {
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
        let mut held = self.held.remove(name)?;
        held.detach_wake();
        let mut answer = held.host.send(Record::Close);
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
            None,
        );
        if let Some(mut held) = self.held.remove(name) {
            held.detach_wake();
            task.held.insert(name.into(), held);
        }
        (task, self.dir.join(name))
    }
    /// The session's directory, which each host's and each verify's own is under.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }
    pub(crate) fn adopt(&mut self, mut task: Self) {
        if let Some(owner) = &self.owner {
            for (name, held) in &mut task.held {
                held.attach_wake(name, Some(owner));
            }
        }
        self.held.append(&mut task.held);
        self.sent += task.sent;
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
#[path = "hosts_tests.rs"]
mod tests;
