use super::*;

#[doc(hidden)]
pub trait TicketHistory {
    fn finished_ticket(&mut self, ticket: Ticket, verdict: Verdict);
    fn ticket_verdict(&self, ticket: Ticket) -> Option<Verdict>;
    #[cfg(exact_app_calls)]
    fn keep_finished_tickets(&self) -> bool;
    #[cfg(exact_app_calls)]
    fn visit_ticket(&self);
}

impl TicketHistory for Declared {
    fn finished_ticket(&mut self, _: Ticket, _: Verdict) {}
    fn ticket_verdict(&self, _: Ticket) -> Option<Verdict> {
        None
    }
    #[cfg(exact_app_calls)]
    fn keep_finished_tickets(&self) -> bool {
        false
    }
    #[cfg(exact_app_calls)]
    fn visit_ticket(&self) {}
}

impl<S: Answering> Interim<S> {
    #[inline(always)]
    pub(super) fn ticket_cancelled(runner: &Runner<S>, ticket: Ticket, status: Verdict) -> bool {
        #[cfg(exact_app_calls)]
        runner.data_ref().visit_ticket();
        status == Verdict::Queued && !runner.holds(ticket)
    }

    #[inline(always)]
    pub(super) fn turn_effects(&mut self, cause: &Cause) -> (Vec<Ticket>, Vec<Ticket>) {
        if S::CALLS {
            if let (Cause::Deliver(ticket), Some(runner)) = (cause, self.runner.as_mut()) {
                if self.at.issued.get(ticket) == Some(&Verdict::Consumed) {
                    Self::retire_ticket(
                        &mut self.at,
                        &mut self.replies,
                        runner,
                        *ticket,
                        Verdict::Consumed,
                    );
                }
            }
        }
        self.effects()
    }

    #[inline(always)]
    pub(super) fn keep_cancelled(
        at: &mut Ledger,
        replies: &mut Option<Box<ReplyBook>>,
        runner: Option<&mut Runner<S>>,
        tickets: &[Ticket],
    ) {
        at.cancelled.extend(tickets);
        if S::CALLS {
            if let Some(runner) = runner {
                for &ticket in tickets {
                    Self::retire_ticket(at, replies, runner, ticket, Verdict::Cancelled);
                }
            }
        }
    }

    fn retire_ticket(
        at: &mut Ledger,
        replies: &mut Option<Box<ReplyBook>>,
        runner: &mut Runner<S>,
        ticket: Ticket,
        verdict: Verdict,
    ) {
        #[cfg(exact_app_calls)]
        if runner.data_ref().keep_finished_tickets() {
            return;
        }
        at.issued.remove(&ticket);
        if let Some(replies) = replies {
            replies.forget(ticket);
        }
        runner.data().finished_ticket(ticket, verdict);
    }

    pub(super) fn past_ticket(&self, ticket: Ticket) -> Verdict {
        if S::CALLS {
            if let Some(verdict) = self
                .runner
                .as_ref()
                .and_then(|r| r.data_ref().ticket_verdict(ticket))
            {
                return verdict;
            }
        }
        Verdict::UnknownCapability
    }
}
