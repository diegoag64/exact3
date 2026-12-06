//! Authorize, deliver and report a reply from its own turn.
use super::*;

impl<E: Carries + crate::Resolved + crate::Provenance> State<E> {
    pub(super) fn answer_report(
        &mut self,
        capability: CapabilityInfo,
        reply: Reply,
    ) -> api::DeliveryReport {
        let turn = self.turns();
        let ticket = capability.ticket;
        let verdict = self.answer(capability, reply);
        let refusal = if matches!(verdict, Verdict::CommitRefused | Verdict::ReplyRefused) {
            self.engine
                .turns(turn)
                .into_iter()
                .find(|turn| turn.cause == Cause::Deliver(ticket))
                .and_then(|turn| self.engine.detail(turn.index))
                .and_then(|detail| detail.refusal)
        } else {
            None
        };
        api::DeliveryReport { verdict, refusal }
    }

    pub(super) fn answer(&mut self, capability: CapabilityInfo, reply: Reply) -> Verdict {
        match self.authorize(&capability) {
            Ok(held) => self.land(capability.ticket, held.clone(), reply),
            Err(verdict) => {
                if verdict == Verdict::OwnerGone && capability.owner == 0 {
                    self.offer_current(&capability);
                }
                verdict
            }
        }
    }

    pub(super) fn land(&mut self, ticket: Ticket, held: E::Capability, reply: Reply) -> Verdict {
        let mut saved = None;
        let landed = self
            .engine
            .deliver_recorded(&held, reply, |reply| saved = Some(reply.clone()));
        match landed {
            Err(refused) => {
                if self.engine.next_turn_index() > self.turns() {
                    self.absorb(None);
                }
                refused
            }
            Ok(verdict) => {
                self.books.outstanding.remove(&ticket);
                self.absorb(Some((
                    ticket,
                    saved.expect("admitted reply has no journal record"),
                )));
                verdict
            }
        }
    }

    pub fn test_delivery(&mut self, ticket: Ticket, reply: Reply) -> Result<Seen, String> {
        let work = self.books.held[&ticket].1.clone();
        let answer = self
            .handle(Op::Answer {
                capability: work.capability.clone(),
                reply,
            })
            .map_err(|refusal| refusal.message)?;
        match answer {
            Answer::Verdict(verdict) if verdict.delivered() => Ok(work),
            other => Err(format!("the door refused the test failure: {other:?}")),
        }
    }
}
