use super::{Held, PointReached};
use exact_session_host::selection::{Identity, Place};
use exact_session_host::{
    Answer, Answered, CapabilityInfo, Completion, JournalDisposition, JournalReceipt, Record,
    Verdict,
};

/// An external event, as a host's journal keeps it.
#[derive(Clone, Debug)]
pub(super) enum Sent {
    Record(Record),
    SecureType,
    #[cfg(test)]
    SeededSecureType(Record),
    Styled(Record, String, Option<Place>),
    ReopenedToken(Record, usize),
    Inverse(Record, usize),
    /// A completion to the request released `n`th since launch.
    Reply(usize, Completion),
    Carrier,
    Selection(Option<Identity>),
}

impl Sent {
    pub(super) fn digest_input(&self) -> String {
        match self {
            #[cfg(test)]
            Self::SeededSecureType(_) => Self::SecureType.digest_input(),
            Self::Selection(change) => format!("selection {change:?}"),
            Self::ReopenedToken(record, _) => format!("reopen {record:?}"),
            other => format!("{other:?}"),
        }
    }

    pub(super) fn is_edit(&self) -> bool {
        matches!(
            self,
            Self::Styled(..)
                | Self::ReopenedToken(..)
                | Self::Inverse(..)
                | Self::Record(Record::SetStyle { .. } | Record::SetToken { .. })
        )
    }

    pub(super) fn admits(&self, answer: &Answered) -> bool {
        if matches!(self, Self::Inverse(Record::SetToken { .. }, _)) {
            matches!(answer, Answered::TokenSet(_))
        } else if matches!(
            self,
            Self::Styled(..) | Self::Inverse(..) | Self::Record(Record::SetStyle { .. })
        ) {
            matches!(answer, Answered::StyleSet(_))
        } else {
            answer.admits_event()
        }
    }

    pub(super) fn replayed(&self, index: usize, receipt: JournalReceipt) -> Result<Answer, String> {
        let expected = if matches!(self, Self::SecureType) {
            JournalDisposition::SecureType
        } else {
            JournalDisposition::Keep
        };
        if receipt.disposition != expected {
            return Err(format!(
                "replay event {index} changed journal disposition from {expected:?} to {:?}",
                receipt.disposition
            ));
        }
        Ok(receipt.answer)
    }
}

impl Held {
    pub(super) fn ensure_replayable(&self, n: usize) -> Result<(), String> {
        if let Some(index) = self.first_secure_type.filter(|&index| index < n) {
            return Err(format!(
                "replay event {index} is secure field input and cannot be replayed; reopen a checkpoint before it"
            ));
        }
        Ok(())
    }

    pub(super) fn replay_record(
        sent: &Sent,
        released: &[CapabilityInfo],
    ) -> Result<Record, String> {
        match sent {
            Sent::Record(record) | Sent::Styled(record, ..) | Sent::Inverse(record, _) => {
                Ok(record.clone())
            }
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
            #[cfg(test)]
            Sent::SeededSecureType(_) => Self::replay_record(&Sent::SecureType, released),
            Sent::SecureType => Err("secure field input cannot be replayed".into()),
        }
    }

    /// Send an event and, unless it was refused, journal it with what it reached.
    pub(super) fn event(&mut self, sent: Sent) -> Result<Answer, String> {
        let record = Self::replay_record(&sent, &self.released)?;
        let JournalReceipt {
            answer,
            disposition,
        } = self.send_journaled(record);
        let sent = match disposition {
            JournalDisposition::Keep
                if answer.result.as_ref().is_ok_and(|reply| sent.admits(reply)) =>
            {
                sent
            }
            JournalDisposition::SecureType
                if matches!(
                    (&sent, &answer.result),
                    (
                        Sent::Record(Record::Type { .. }),
                        Err(_)
                            | Ok(Answered::Input {
                                verdict: Verdict::Accepted,
                                ..
                            })
                    )
                ) =>
            {
                Sent::SecureType
            }
            _ => return Ok(answer),
        };
        let reached = answer.result.is_ok().then(|| self.reached()).transpose();
        match reached {
            Ok(Some(reached)) => {
                self.publish(sent, reached);
                Ok(answer)
            }
            result => {
                if matches!(sent, Sent::SecureType) {
                    // The field accepted the input. This point will refuse replay even
                    // when no fresh observation is available.
                    let prior = self.reached_at(self.journal.len());
                    self.publish(sent, PointReached::Prior(prior));
                }
                result.map(|_| answer)
            }
        }
    }
}

impl super::Running {
    pub(crate) fn check_host_journal(
        &self,
        host: &str,
        index: usize,
        sample: &str,
    ) -> Result<(), &'static str> {
        let held = self
            .held
            .get(host)
            .ok_or("the session has no journal for the host")?;
        if held
            .journal
            .iter()
            .any(|entry| format!("{entry:?}").contains(sample))
        {
            return Err("the outer journal retained the typed sample");
        }
        if !matches!(held.journal.get(index), Some(Sent::SecureType)) {
            return Err(
                "the outer journal has no payload-free secure marker at the expected index",
            );
        }
        Ok(())
    }
}
