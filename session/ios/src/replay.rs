use super::*;
use exact_session_host::{CapabilityInfo, ScrollPosition, Through, Ticket, Verdict, Work};

type Request = Work<CapabilityInfo>;
pub(super) type Reached = (String, Vec<Request>);

#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Open(String),
    Input(Verdict, Through),
    Scroll(ScrollPosition, Through),
    Clock(f64),
    Cancelled(Vec<Ticket>),
    Reply,
}

impl Outcome {
    fn read(record: &Record, answer: &Answered) -> Option<Self> {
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
            (Record::Reply { .. }, Answered::Replied(Verdict::Accepted)) => Self::Reply,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Entry {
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

impl Ios {
    pub(super) fn record_event(&mut self, record: Record) -> Result<Answered, Box<Diagnostic>> {
        let request = match &record {
            Record::Reply { capability, .. } => self
                .work()?
                .into_iter()
                .find(|row| &row.capability == capability),
            _ => None,
        };
        let answer = self.exchange(&record)?;
        if let Some(outcome) = Outcome::read(&record, &answer) {
            self.journal.push(Entry {
                record,
                outcome,
                request,
            });
        }
        Ok(answer)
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
        mut after: impl FnMut(&mut Self, &Record, &Answered) -> Result<(), Box<Diagnostic>>,
    ) -> Result<(), Box<Diagnostic>> {
        for (index, entry) in journal.iter().enumerate() {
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
        }
        Ok(())
    }
}
