use super::*;
use exact_engine_interim::{CapturedInputs, CapturesShown};

/// App sources with independently selected captured deadline and shown receivers.
#[derive(Default)]
pub struct CapturedAppSources<const CLOCK: bool, const SHOWN: bool>(AppSources);

impl<const CLOCK: bool, const SHOWN: bool> CapturedAppSources<CLOCK, SHOWN> {
    #[cfg(exact_app_calls)]
    pub fn take_ticket_visits(&self, seed: bool) -> usize {
        self.0.take_ticket_visits(seed)
    }

    /// Why the delivery to `ticket` was refused, when its answer did not fit its call.
    pub fn refusal(&self, ticket: Ticket) -> Option<&str> {
        self.0.refusal(ticket)
    }
}

impl<const CLOCK: bool, const SHOWN: bool> DataSource for CapturedAppSources<CLOCK, SHOWN> {
    #[inline(always)]
    fn selects_timer_index() -> bool {
        CLOCK
    }

    fn query(&mut self, name: &str, args: &[Value]) -> Result<Value, DataError> {
        self.0.query(name, args)
    }
    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        self.0.answer(store, source, args)
    }
    fn parse(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        self.0.parse(store, source, args, outcome)
    }
    fn discard(&mut self, token: u64) {
        self.0.discard(token);
    }
}

impl<const CLOCK: bool, const SHOWN: bool> TicketHistory for CapturedAppSources<CLOCK, SHOWN> {
    fn finished_ticket(&mut self, ticket: Ticket, verdict: Verdict) {
        self.0.finished_ticket(ticket, verdict);
    }
    fn ticket_verdict(&self, ticket: Ticket) -> Option<Verdict> {
        self.0.ticket_verdict(ticket)
    }
    #[cfg(exact_app_calls)]
    fn keep_finished_tickets(&self) -> bool {
        self.0.keep_finished_tickets()
    }
    #[cfg(exact_app_calls)]
    fn visit_ticket(&self) {
        self.0.visit_ticket();
    }
}

impl<const CLOCK: bool, const SHOWN: bool> Answering for CapturedAppSources<CLOCK, SHOWN>
where
    CapturedInputs<CLOCK, SHOWN>: Answering,
{
    type Clock = <CapturedInputs<CLOCK, SHOWN> as Answering>::Clock;
    const CALLS: bool = true;
    const CAPTURES_SHOWN: bool = SHOWN;
    const LEGACY_CLOCK: bool = false;

    fn fresh() -> Self {
        Self(AppSources::fresh())
    }
    fn issued(&mut self, out: &RequestOut, capability: &Capability) -> bool {
        self.0.issued(out, capability)
    }
    fn released(&mut self) -> Vec<Call<Capability>> {
        self.0.released()
    }
    fn land(&mut self, plan: &Plan, ticket: Ticket, reply: Reply) -> Result<Outcome, String> {
        self.0.land(plan, ticket, reply)
    }
    fn wrote(runner: &mut Runner<Self>, verdict: Verdict, writes: &mut Vec<Write>) {
        runner.data().0.landing = None;
        let targets = std::mem::take(&mut runner.data().0.landed);
        write_landed(runner, verdict, targets, writes);
    }
}

impl<const CLOCK: bool> CapturesShown for CapturedAppSources<CLOCK, true> where
    CapturedInputs<CLOCK, true>: Answering
{
}
