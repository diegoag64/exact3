use super::*;
use exact_apple_tool::calls_wire::{AppCallExchange, AppCallRequest};
use exact_engine_api::{Call, Reply};
use exact_session_host::{Applied, ScrollPosition, Through, Verdict, Work};

type Request = Work<CapabilityInfo>;
pub(super) type Reached = (String, Vec<Request>);
pub(super) type PendingCalls = BTreeMap<Ticket, Call<CapabilityInfo>>;

#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Open(String),
    Input(Verdict, Through),
    Scroll(ScrollPosition, Through),
    Clock(f64),
    Cancelled(Vec<Ticket>),
    Reply,
    #[cfg(test)]
    Build,
}

impl Outcome {
    fn read(record: &Record, answer: &Answered) -> Option<Self> {
        if !answer.admits_event() {
            return None;
        }
        Some(match (record, answer) {
            (Record::Open(_), Answered::Opened(Ok(url))) => Self::Open(url.clone()),
            (
                Record::Press(_) | Record::Type { .. } | Record::Back,
                Answered::Input { verdict, through },
            ) => Self::Input(*verdict, through.clone()),
            (Record::Scroll { .. }, Answered::Scrolled { position, through }) => {
                Self::Scroll(*position, through.clone())
            }
            (Record::Clock { .. }, Answered::Clocked { now_ms }) => Self::Clock(*now_ms),
            (Record::Cancelled, Answered::Cancelled(tickets)) => Self::Cancelled(tickets.clone()),
            (Record::Reply { .. }, Answered::Replied(_)) => Self::Reply,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Entry {
    Record(Recorded),
    AppCall(Call<CapabilityInfo>, Reply, Verdict),
}

#[cfg(test)]
impl Entry {
    pub(super) fn journaled_build() -> Self {
        Self::Record(Recorded {
            record: Record::Build,
            outcome: Outcome::Build,
            request: None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Recorded {
    record: Record,
    outcome: Outcome,
    request: Option<Request>,
}

fn same_request(before: &Request, after: &Request) -> bool {
    let Work {
        capability: _,
        target,
        method,
        url,
        headers,
        body,
        forced,
    } = before;
    target == &after.target
        && method == &after.method
        && url == &after.url
        && headers == &after.headers
        && body == &after.body
        && forced == &after.forced
}

pub(super) fn compare(
    (url, work): &Reached,
    (new_url, new_work): &Reached,
) -> Result<(), Box<Diagnostic>> {
    if url != new_url {
        return Err(refused(format!(
            "the edit changes the final URL from {url:?} to {new_url:?}"
        )));
    }
    if work.len() != new_work.len() || !work.iter().zip(new_work).all(|(a, b)| same_request(a, b)) {
        return Err(refused("the edit changes the final outstanding work"));
    }
    Ok(())
}

fn remember_calls(available: &mut PendingCalls, batch: AppCallExchange) {
    available.extend(
        batch
            .released
            .into_iter()
            .map(|call| (call.capability.ticket, call)),
    );
    for ticket in batch.cancelled {
        available.remove(&ticket);
    }
}

impl Ios {
    pub(super) fn record_event(&mut self, mut record: Record) -> Result<Answered, Box<Diagnostic>> {
        if matches!(record, Record::Open(_)) {
            let answer = self.open_event(&record)?;
            if matches!(answer, Answered::Opened(Ok(_))) {
                // A style or token replay presents the accepted candidate before any new open.
                let already_presented = self.active.is_some() && !self.reinstalled;
                self.open_reused = Some(self.open_reused.is_some() || already_presented);
            }
            self.remember_event(record, &answer, None);
            return Ok(answer);
        }
        if let Record::Reply { capability, .. } = &mut record {
            if let Some((old, current)) = self.restored_capabilities.get(&capability.ticket) {
                if capability == old {
                    *capability = current.clone();
                }
            }
        }
        let request = match &record {
            Record::Reply { capability, .. } => self
                .work()?
                .into_iter()
                .find(|row| &row.capability == capability),
            _ => None,
        };
        let mut answer = self.exchange(&record)?;
        if let Answered::Requests(work) = &mut answer {
            for row in work {
                if let Some((old, current)) = self.restored_capabilities.get(&row.capability.ticket)
                {
                    if current == &row.capability {
                        row.capability = old.clone();
                    }
                }
            }
        }
        self.remember_event(record, &answer, request);
        Ok(answer)
    }

    fn open_event(&mut self, record: &Record) -> Result<Answered, Box<Diagnostic>> {
        let previous = if self.journal.is_empty() {
            None
        } else {
            Some(self.reached()?)
        };
        let at = self.at;
        let answer = self.exchange(record);
        if let Err(error) = &answer {
            #[cfg(test)]
            if self.seed == "leaves-refused-open" {
                return answer;
            }
            if error.id == ids::SESSION_REFUSED.name && self.stream.is_some() {
                if let Err(recovery) = self.restore_open(previous) {
                    self.stream = None;
                    self.at = at;
                    return Err(refused(format!(
                        "{}; recovery failed: {}; reopen the checkpoint",
                        error.message, recovery.message
                    )));
                }
            }
        }
        answer
    }

    fn remember_event(&mut self, record: Record, answer: &Answered, request: Option<Request>) {
        if let Some(outcome) = Outcome::read(&record, answer) {
            self.journal.push(Entry::Record(Recorded {
                record,
                outcome,
                request,
            }));
        }
    }

    fn restore_open(&mut self, previous: Option<Reached>) -> Result<(), Box<Diagnostic>> {
        self.stop().map_err(refused)?;
        fs::remove_file(&self.socket).map_err(refused)?;
        self.start().map_err(refused)?;
        let Some(previous) = previous else {
            return Ok(());
        };
        let journal = std::mem::take(&mut self.journal);
        let publications = std::mem::take(&mut self.kept_publications);
        let restored = self.play_events(&journal, &publications, |_, _, _| Ok(()));
        self.journal = journal;
        self.kept_publications = publications;
        let pending = restored?;
        let reached = self.reached()?;
        compare(&previous, &reached)?;
        if previous
            .1
            .iter()
            .zip(&reached.1)
            .any(|(old, current)| old.capability.ticket != current.capability.ticket)
        {
            return Err(refused(
                "replay released outstanding requests in a different order",
            ));
        }
        self.restored_capabilities = previous
            .1
            .into_iter()
            .zip(reached.1)
            .map(|(old, current)| {
                let logical = self
                    .restored_capabilities
                    .get(&old.capability.ticket)
                    .filter(|(_, actual)| actual == &old.capability)
                    .map_or(old.capability, |(logical, _)| logical.clone());
                (current.capability.ticket, (logical, current.capability))
            })
            .collect();
        self.adopt_calls(pending);
        Ok(())
    }

    fn work(&mut self) -> Result<Vec<Request>, Box<Diagnostic>> {
        let Answered::Requests(work) = self.exchange(&Record::Requests)? else {
            return Err(refused("app did not answer its outstanding work"));
        };
        Ok(work)
    }

    pub(super) fn reached(&mut self) -> Result<Reached, Box<Diagnostic>> {
        let Answered::Url(url) = self.exchange(&Record::Url)? else {
            return Err(refused("app did not answer its URL"));
        };
        Ok((url, self.work()?))
    }

    fn replay_answer(&mut self, record: &Record) -> Result<Answered, Box<Diagnostic>> {
        let answer = self.exchange(record)?;
        #[cfg(test)]
        let answer = super::typed_tests::replay_answer(answer, &self.seed);
        Ok(answer)
    }

    pub(super) fn play(
        &mut self,
        journal: &[Entry],
        after: impl FnMut(&mut Self, &Record, &Answered) -> Result<(), Box<Diagnostic>>,
    ) -> Result<PendingCalls, Box<Diagnostic>> {
        self.play_events(journal, &[], after)
    }

    fn play_events(
        &mut self,
        journal: &[Entry],
        publications: &[KeptPublication],
        mut after: impl FnMut(&mut Self, &Record, &Answered) -> Result<(), Box<Diagnostic>>,
    ) -> Result<PendingCalls, Box<Diagnostic>> {
        let mut publications = publications.iter().peekable();
        let mut calls = BTreeMap::new();
        for (index, entry) in journal.iter().enumerate() {
            match entry {
                Entry::Record(record) => self.play_record(index, record, &mut after)?,
                Entry::AppCall(call, reply, verdict) => {
                    self.play_call(call, reply, *verdict, &mut calls)?;
                }
            }
            while let Some(kept) = publications.next_if(|kept| kept.point == index + 1) {
                let answer = self.exchange_wire(&kept.wire)?;
                if !matches!(answer, Answered::TokenSet(Applied::Kept)) {
                    return Err(refused(
                        "replay did not restore the accepted token publication",
                    ));
                }
            }
        }
        if self.carrier.is_some() {
            remember_calls(&mut calls, self.call_exchange(AppCallRequest::Take)?);
        }
        Ok(calls)
    }

    fn play_record(
        &mut self,
        index: usize,
        entry: &Recorded,
        after: &mut impl FnMut(&mut Self, &Record, &Answered) -> Result<(), Box<Diagnostic>>,
    ) -> Result<(), Box<Diagnostic>> {
        let rebound;
        let record = match &entry.record {
            Record::Reply { capability, reply } => {
                let ticket = capability.ticket;
                let missing = || {
                    refused(format!(
                        "replay event {index} cannot match recorded request {ticket}"
                    ))
                };
                let request = entry.request.as_ref().ok_or_else(missing)?;
                let Answered::Requests(work) = self.replay_answer(&Record::Requests)? else {
                    return Err(missing());
                };
                let fresh = work
                    .into_iter()
                    .find(|row| row.capability.ticket == ticket && same_request(request, row))
                    .ok_or_else(missing)?;
                rebound = Record::Reply {
                    capability: fresh.capability,
                    reply: reply.clone(),
                };
                &rebound
            }
            record => record,
        };
        let answer = self.replay_answer(record)?;
        after(self, record, &answer)?;
        if Outcome::read(record, &answer).as_ref() != Some(&entry.outcome) {
            return Err(refused(format!(
                "replay event {index} returned {answer:?}. Expected {:?}",
                entry.outcome
            )));
        }
        Ok(())
    }

    fn play_call(
        &mut self,
        old: &Call<CapabilityInfo>,
        reply: &Reply,
        verdict: Verdict,
        available: &mut PendingCalls,
    ) -> Result<(), Box<Diagnostic>> {
        let take = self.call_exchange(AppCallRequest::Take)?;
        remember_calls(available, take);
        let fresh = available
            .remove(&old.capability.ticket)
            .filter(|fresh| {
                fresh.target == old.target && fresh.source == old.source && fresh.args == old.args
            })
            .ok_or_else(|| {
                refused(format!(
                    "replay could not match app call {} to {}",
                    old.capability.ticket, old.source
                ))
            })?;
        let next = self.call_exchange(AppCallRequest::Deliver {
            capability: fresh.capability,
            reply: reply.clone(),
        })?;
        if next.verdict != Some(verdict) {
            return Err(refused(format!(
                "replay app call {} to {} returned {:?}, expected {verdict:?}",
                old.capability.ticket, old.source, next.verdict
            )));
        }
        remember_calls(available, next);
        Ok(())
    }
}
