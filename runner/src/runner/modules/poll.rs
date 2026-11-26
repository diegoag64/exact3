//! Polled live sources (LLP 1133.009 D1, D10 item 7): a name declared
//! `"poll": "<option>"` (or `{"option", "default"}`) is asked again each
//! period that option gives, on the session's clock, while a reader reads
//! it and its implementation answers it. A poll is no plan timer, so it
//! never stops a clock advance: the runner asks once after an advance that
//! crossed a period, however many it crossed, and the implementation's
//! answer covers the time since its last. At most one ask of a source is in
//! flight. On the live clock its next period is a wake (`timer_due_ms`);
//! under the agent a jump's reply waits for the ask it made
//! (`polls_asking`, the agent's `polls`).

use super::super::{CommitReceipt, DataSource, Runner, RunnerError, Target};
use super::{error_code, Json, ModulesRow, Route};

impl<D: DataSource> Runner<D> {
    /// `row`'s poll option and its default period, if it is polled.
    fn poll_of(&self, row: &ModulesRow) -> Option<(String, Option<f64>)> {
        match &self.substitute(row)["poll"] {
            Json::String(option) => Some((option.clone(), None)),
            Json::Object(poll) => Some((
                poll.get("option")?.as_str()?.to_owned(),
                poll.get("default").and_then(Json::as_f64),
            )),
            _ => None,
        }
    }

    /// A polled source's period now: the shortest its readers ask with, else
    /// its default; `None` when it is not polled now.
    fn poll_period(&self, row: &ModulesRow) -> Option<f64> {
        let (option, default) = self.poll_of(row)?;
        let readers: Vec<Json> = (self.extensions.readers.get(&self.key(row)).into_iter())
            .flat_map(|r| r.values())
            .filter_map(|args| serde_json::from_str::<Json>(args).ok())
            .collect();
        // A reader that names no handle (every handle option empty) reads
        // nothing a poll would change.
        let sub = self.substitute(row);
        let handles: Vec<&str> = (sub["handleOptions"].as_array().into_iter().flatten())
            .filter_map(Json::as_str)
            .collect();
        let names = |args: &Json| {
            handles.is_empty()
                || handles
                    .iter()
                    .any(|h| args[h].as_str().is_some_and(|id| !id.is_empty()))
        };
        let polling: Vec<&Json> = readers.iter().filter(|args| names(args)).collect();
        if !readers.is_empty() && polling.is_empty() {
            return None;
        }
        (polling.into_iter())
            .filter_map(|args| args[&option].as_f64())
            .filter(|ms| *ms > 0.0)
            .reduce(f64::min)
            .or(default.filter(|ms| *ms > 0.0))
    }

    /// The polled sources an implementation answers and a reader reads, each
    /// with when its next ask is due. The substitute's sampled sources are
    /// polled too: their batches are taken on the session clock (LLP
    /// 1133.013 §9).
    fn polled(&self) -> Vec<(String, f64)> {
        self.plan
            .modules
            .iter()
            .filter_map(|row| self.polled_source(row))
            .collect()
    }

    #[inline]
    fn polled_source(&self, row: &ModulesRow) -> Option<(String, f64)> {
        if !row.live
            || row.send
            || (self.route(row) == Route::Substitute && !self.substitute_polls(row))
        {
            return None;
        }
        let key = self.key(row);
        if self.extensions.failed.contains(&key) || self.poll_ended(&key) {
            return None;
        }
        let last = *self.extensions.polls.get(&key)?;
        let period = self.poll_period(row)?;
        Some((key, last + period))
    }

    pub(in crate::runner) fn scheduled_polls(
        &self,
        cutoff_ms: f64,
    ) -> impl Iterator<Item = (usize, f64)> + '_ {
        self.plan
            .modules
            .iter()
            .enumerate()
            .filter_map(move |(i, row)| {
                // Recording the first ask has already read this row's substitute.
                if !self
                    .extensions
                    .substitutes
                    .borrow()
                    .contains_key(&row.substitute.0)
                {
                    return None;
                }
                let (key, due) = self.polled_source(row)?;
                if due > cutoff_ms {
                    return None;
                }
                // This key already names a declared source. Match pending requests
                // directly so looking up a deadline leaves other rows cold.
                let asking = self.pending.iter().any(|p| {
                    p.keepable
                        .as_ref()
                        .and_then(|r| poll_request_key(&r.body))
                        .as_deref()
                        == Some(key.as_str())
                });
                (!asking).then_some((i, due))
            })
    }

    pub(in crate::runner) fn run_poll_row(
        &mut self,
        row: usize,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let key = self.key(&self.plan.modules[row]);
        self.run_poll(key)
    }

    /// A polled source was asked now.
    pub(in crate::runner) fn note_poll(&mut self, row: &ModulesRow) {
        if self.poll_of(row).is_some() {
            (self.extensions.polls).insert(self.key(row), self.now_ms);
        }
    }

    /// A polled source answered: an error (a reader of a recorder or a track
    /// the session does not hold) is not polled again until a reader asks
    /// anew or the implementation announces a change, so a reader waiting
    /// for an id asks nothing each period. Nor is a source whose every
    /// Contract reader's last answer is outside its `while` (LLP 1133.016
    /// D15 item 3: a response no longer generating changes no more).
    pub(in crate::runner) fn note_poll_answer(
        &mut self,
        row: &ModulesRow,
        target: Target,
        answer: &Json,
    ) {
        if self.poll_of(row).is_none() {
            return;
        }
        let key = self.key(row);
        match error_code(answer).is_some() {
            true => self.extensions.failed.insert(key.clone()),
            false => self.extensions.failed.remove(&key),
        };
        let sub = self.substitute(row);
        let (Some(within), Target::Resource(i)) = (sub["poll"]["while"].as_object(), target) else {
            return;
        };
        let inside = (within.iter()).all(|(field, values)| {
            values
                .as_array()
                .is_some_and(|v| v.contains(&answer[field]))
        });
        self.extensions
            .within
            .entry(key)
            .or_default()
            .insert(i, inside);
    }

    /// Whether every Contract reader of `key` last read an answer outside
    /// its `while`.
    fn poll_ended(&self, key: &str) -> bool {
        let (Some(readers), Some(within)) = (
            self.extensions.readers.get(key),
            self.extensions.within.get(key),
        ) else {
            return false;
        };
        !readers.is_empty() && readers.keys().all(|i| within.get(i) == Some(&false))
    }

    /// When the next poll is due, for a host on the live clock to wake at.
    pub(in crate::runner) fn poll_due_ms(&self) -> Option<f64> {
        (self.polled().into_iter())
            .filter(|(key, _)| !self.asking(key))
            .map(|(_, due)| due)
            .chain(self.stale_due_ms())
            .reduce(f64::min)
    }

    pub(in crate::runner) fn poll_one_due(
        &mut self,
        cutoff: f64,
    ) -> Result<Vec<CommitReceipt>, RunnerError> {
        let poll = self
            .scheduled_polls(cutoff)
            .min_by(|(_, a), (_, b)| a.total_cmp(b));
        if let Some((row, at)) = poll {
            let receipt = self.scheduled(at, |runner| runner.run_poll_row(row))?;
            return Ok(receipt.into_iter().collect());
        }
        if self.stale_due_ms().is_some_and(|at| at <= cutoff) {
            return self.ask_stale();
        }
        Ok(Vec::new())
    }

    /// After an advance: each polled source whose period passed and whose
    /// last ask has landed is asked again, once.
    pub(in crate::runner) fn poll(&mut self) -> Result<Vec<CommitReceipt>, RunnerError> {
        let due: Vec<String> = (self.polled().into_iter())
            .filter(|(key, due)| *due <= self.now_ms && !self.asking(key))
            .map(|(key, _)| key)
            .collect();
        let mut receipts = Vec::new();
        for key in due {
            receipts.extend(self.run_poll(key)?);
        }
        receipts.extend(self.ask_stale()?);
        Ok(receipts)
    }

    #[inline]
    fn run_poll(&mut self, key: String) -> Result<Option<CommitReceipt>, RunnerError> {
        self.extensions.polls.insert(key.clone(), self.now_ms);
        self.log(format!("poll {key}"));
        self.changed(&key)
    }

    /// Whether a polled source's ask is in flight, or a stale answer's
    /// (`stale.rs`): what an agent's jump waits for before it replies.
    pub fn polls_asking(&self) -> bool {
        self.polled().iter().any(|(key, _)| self.asking(key)) || self.stale_asking()
    }
}

// A declared poll key needs no plan lookup after decoding the request.
fn poll_request_key(body: &[u8]) -> Option<String> {
    let value: Json = serde_json::from_slice(body).ok()?;
    let owner = value["owner"]
        .as_str()
        .map(|name| format!("#{name}"))
        .unwrap_or_default();
    Some(format!(
        "{}.{}{owner}",
        value.get("extension")?.as_str()?,
        value.get("source")?.as_str()?
    ))
}
