use super::*;
use exact_core::door::DoorVerdict;
use exact_core::CoreVerdict;
use exact_core_plan::{ActionError, TicketState, WorkCapability};

#[derive(Clone, Debug)]
pub struct Capability {
    record: WorkCapability,
    info: CapabilityInfo,
    stamp: reply_authority::ReplyStamp,
}

impl Capability {
    pub(super) fn info(&self) -> CapabilityInfo {
        self.info.clone()
    }
}

/// What a delivery, a release and a turn record need of the product's sources. A
/// product without sources answers each with nothing, so it links none of them.
pub trait DataPath {
    fn deliver_reply(&mut self, cap: &Capability, reply: Reply) -> Verdict;
    fn released_http(&mut self) -> Vec<Work<Capability>>;
    fn cancelled_work(&mut self) -> Vec<Ticket>;
    fn work_events(&mut self) -> exact_core_plan::WorkEvents;
}

impl<const EDITS: bool> DataPath for CoreEngine<'_, false, EDITS> {
    fn deliver_reply(&mut self, _: &Capability, _: Reply) -> Verdict {
        Verdict::UnknownCapability
    }
    fn released_http(&mut self) -> Vec<Work<Capability>> {
        Vec::new()
    }
    fn cancelled_work(&mut self) -> Vec<Ticket> {
        Vec::new()
    }
    fn work_events(&mut self) -> exact_core_plan::WorkEvents {
        exact_core_plan::WorkEvents::default()
    }
}

impl<const EDITS: bool> DataPath for CoreEngine<'_, true, EDITS> {
    fn deliver_reply(&mut self, cap: &Capability, reply: Reply) -> Verdict {
        CoreEngine::deliver_reply(self, cap, reply)
    }
    fn released_http(&mut self) -> Vec<Work<Capability>> {
        CoreEngine::released_http(self)
    }
    fn cancelled_work(&mut self) -> Vec<Ticket> {
        self.session
            .as_mut()
            .map_or_else(Vec::new, |s| s.take_cancelled())
    }
    fn work_events(&mut self) -> exact_core_plan::WorkEvents {
        self.session
            .as_mut()
            .map_or_else(exact_core_plan::WorkEvents::default, |s| s.work_events())
    }
}

impl<const EDITS: bool> CoreEngine<'_, true, EDITS> {
    pub(super) fn capability(&mut self, record: WorkCapability) -> Capability {
        let (info, stamp) = self
            .reply_epoch
            .as_mut()
            .expect("selected data carrier")
            .issue_for_owner(self.scene.session(), record.ticket(), record.ticket());
        Capability {
            record,
            info,
            stamp,
        }
    }

    pub(super) fn deliver_reply(&mut self, cap: &Capability, reply: Reply) -> Verdict {
        let ticket = cap.record.ticket();
        let (verdict, writes) = self.land_reply(cap, reply);
        #[cfg(test)]
        if verdict == Verdict::CommitRefused && self.seed == crate::Seed::RefusalDropsProjection {
            self.last = None;
        }
        #[cfg(all(test, not(exact_native)))]
        match (self.seed, verdict, &mut self.last) {
            (crate::Seed::RefusalForgetsRoot, Verdict::CommitRefused, Some(last)) => {
                last.rows.remove(self.sites.roots[0]);
            }
            (crate::Seed::SpentDropsProjection, Verdict::Consumed, last) => *last = None,
            _ => {}
        }
        self.record(Cause::Deliver(ticket), verdict, writes);
        verdict
    }

    pub(super) fn released_http(&mut self) -> Vec<Work<Capability>> {
        let work = self
            .session
            .as_mut()
            .map_or_else(Vec::new, |s| s.take_http());
        work.into_iter()
            .map(|issued| Work {
                capability: self.capability(issued.capability),
                target: issued.work.target,
                method: issued.work.request.method,
                url: issued.work.request.url,
                headers: issued.work.request.headers,
                body: issued.work.request.body,
                forced: issued.work.forced,
            })
            .collect()
    }

    fn land_reply(&mut self, cap: &Capability, reply: Reply) -> (Verdict, Vec<Write>) {
        let mut writes = Vec::new();
        let empty = |verdict| (verdict, Vec::new());
        if cap.info.session != self.scene.session() {
            return empty(Verdict::WrongSession);
        }
        let (Some(session), Some(epoch)) = (&mut self.session, &self.reply_epoch) else {
            return empty(Verdict::StaleGeneration);
        };
        let verdict = epoch.admit(self.scene.session(), &cap.info, &cap.stamp, |ticket| {
            let verdict = match session.work_state(cap.record) {
                TicketState::Live => Verdict::Queued,
                TicketState::Consumed => Verdict::Consumed,
                TicketState::Cancelled => Verdict::Cancelled,
                TicketState::Unknown => return None,
            };
            Some((ticket, verdict))
        });
        if verdict != Verdict::Queued {
            return empty(verdict);
        }
        let http = session.is_http(cap.record);
        let resource = match session.work_target(cap.record) {
            Some(exact_core_plan::WorkTarget::Resource(index)) => Some(index),
            _ => None,
        };
        let (value, invalid) = match (http, reply) {
            (true, Reply::Response { status, body, .. }) => {
                let value = (200..300)
                    .contains(&status)
                    .then(|| session.decode_http(cap.record, &body))
                    .flatten();
                (value, false)
            }
            (true, Reply::Failed { .. }) | (false, Reply::Called(Err(_))) => (None, false),
            (false, Reply::Called(Ok(bytes))) => {
                let ty = session
                    .call_type(cap.record)
                    .expect("live source signature");
                let value = exact_plan::Value::from_bytes(&bytes)
                    .ok()
                    .filter(|v| v.conforms(self.plan, ty));
                let invalid = value.is_none();
                (value, invalid)
            }
            _ => (None, true),
        };
        let answered = value.is_some();
        let settled = session.settle_work(cap.record, value.clone());
        if let Ok(changed) = &settled {
            for &slot in changed {
                writes.push(journal::write(
                    self.plan,
                    slot,
                    session.slot(slot).expect("committed slot"),
                ));
            }
            if let (Some(value), Some(index)) = (value.filter(|_| !http), resource) {
                let row = &self.plan.resources[index];
                let mut text = String::new();
                exact_core_plan::untyped(&value, &mut text);
                writes.push(Write {
                    slot: self.plan.str(row.name).to_owned(),
                    value: text,
                    source: None,
                });
            }
            self.publication.changed(false);
        }
        // The verdict says whether the ticket was spent. A delivery that left it live
        // committed nothing, and the carrier keeps its reply.
        let live = matches!(session.work_state(cap.record), TicketState::Live);
        if settled.is_err() && !live {
            // The spent request reported its failure in a following commit.
            self.publication.changed(false);
        }
        // A valid app-source answer whose commit was refused journals the value kept.
        if let (Err(_), false, false, true, Some(index)) =
            (&settled, live, http, answered, resource)
        {
            if let Some(kept) = session.resource_value(index) {
                let mut text = String::new();
                exact_core_plan::untyped(kept, &mut text);
                writes.push(Write {
                    slot: self.plan.str(self.plan.resources[index].name).to_owned(),
                    value: text,
                    source: None,
                });
            }
        }
        let verdict = match settled {
            _ if live => match settled {
                Err(ActionError::Core(CoreVerdict::Door(DoorVerdict::Suspended))) => {
                    Verdict::Suspended
                }
                Err(ActionError::Core(CoreVerdict::Door(_))) => Verdict::UnknownCapability,
                _ => Verdict::QueueFull,
            },
            Ok(_) if !invalid => Verdict::Accepted,
            _ => Verdict::CommitRefused,
        };
        (verdict, writes)
    }
}

impl<const EDITS: bool> Calls for CoreEngine<'_, true, EDITS> {
    fn take_calls(&mut self) -> Vec<Call<Self::Capability>> {
        let calls = self
            .session
            .as_mut()
            .map_or_else(Vec::new, |s| s.take_calls());
        calls
            .into_iter()
            .map(|issued| Call {
                capability: self.capability(issued.capability),
                target: issued.call.target,
                source: issued.call.source,
                args: issued.call.args,
            })
            .collect()
    }
}
