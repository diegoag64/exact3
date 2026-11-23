use crate::{Carrier, Prepared, RawWork, runtime};
use exact_model::{Command, Completion, State, Verdict};
use exact_plan::Value;
use exact_runner::Runner;

/// The verdict observed at the delivery boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Reported(Verdict),
    Duplicate,
    Gap,
    Settling,
    Ended,
}

/// The real engine operations used by the explorer's host and law projections.
pub trait Subject: Sized {
    fn boot(prepared: &Prepared, stored: Vec<(String, Vec<u8>)>) -> Self;
    fn reload(self, prepared: &Prepared) -> Self;
    fn action(&mut self, action: u16, refuse: bool) -> bool;
    fn act(&mut self, action: &str, args: Vec<Value>) -> Result<(), String>;
    fn deliver_work(
        &mut self,
        work: &RawWork,
        completion: Completion,
        refuse: bool,
    ) -> Option<Delivery>;
    fn take_requests(&mut self) -> Vec<(u64, crate::differential::RequestDescription)>;
    fn take_cancelled(&mut self) -> Vec<u64>;
    fn holds(&self, ticket: u64) -> bool;
    fn pending(&self) -> Vec<(String, u64)>;
    fn timer(&self) -> Option<(f64, u64)>;
    fn state(&self) -> State;
    fn key(&self) -> String;
    fn stored(self) -> Vec<(String, Vec<u8>)>;
    fn can_step(&self, command: &Command) -> Result<(), String>;
}

impl Subject for Runner<Carrier> {
    fn boot(p: &Prepared, stored: Vec<(String, Vec<u8>)>) -> Self {
        p.boot(stored)
    }
    fn reload(self, p: &Prepared) -> Self {
        p.reload(&self.carry())
    }
    fn action(&mut self, action: u16, refuse: bool) -> bool {
        if action == 0 && !refuse {
            let Some(key) = self.kernel().find_first_by_test_id("ask") else {
                return false;
            };
            let view = self
                .kernel()
                .node_by_key(key)
                .expect("attached fixture node")
                .id;
            self.dispatch(view, exact_runner::Event::Press).is_ok()
        } else {
            self.act(&format!("a{action}"), vec![Value::Bool(refuse)])
                .is_ok()
        }
    }
    fn act(&mut self, action: &str, args: Vec<Value>) -> Result<(), String> {
        Runner::act(self, action, args)
            .map(|_| ())
            .map_err(|e| format!("{e:?}"))
    }
    fn deliver_work(
        &mut self,
        work: &RawWork,
        completion: Completion,
        refuse: bool,
    ) -> Option<Delivery> {
        match *work {
            RawWork::Request(ticket) => runtime::deliver(self, ticket, completion, refuse),
            RawWork::Subscription { ref deliver, .. } => Some(runtime::deliver_subscription(
                self,
                deliver.as_ref(),
                completion,
                refuse,
            )),
            RawWork::Timer { due, .. } => {
                let live = work.held(self);
                let mut refused = false;
                if live {
                    let (value, failed) = match completion.answer {
                        exact_model::Answer::Value(v) => (v, false),
                        exact_model::Answer::Failed(_) => (0, true),
                    };
                    self.act(
                        "configure",
                        vec![
                            Value::Number(value as f64),
                            Value::Bool(failed),
                            Value::Bool(refuse),
                        ],
                    )
                    .expect("configure timer");
                    refused = self.advance(due).is_err();
                    assert!(
                        !refused || refuse,
                        "only the injected timer commit may refuse"
                    );
                }
                live.then_some(Delivery::Reported(if refused {
                    Verdict::CommitRefused
                } else {
                    Verdict::Accepted
                }))
            }
        }
    }
    fn take_requests(&mut self) -> Vec<(u64, crate::differential::RequestDescription)> {
        Runner::take_requests(self)
            .into_iter()
            .map(|r| {
                (
                    r.ticket,
                    crate::differential::RequestDescription::from_request(&r.request),
                )
            })
            .collect()
    }
    fn take_cancelled(&mut self) -> Vec<u64> {
        let from = self.data_ref().notification_at;
        let next = self.journal_start() + self.journal().count();
        let mut out = self
            .journal()
            .enumerate()
            .filter(|(i, _)| self.journal_start() + i >= from)
            .filter_map(|(_, line)| {
                line.split_once(' ')?
                    .1
                    .strip_prefix("forget request ")?
                    .split_whitespace()
                    .next()?
                    .parse()
                    .ok()
            })
            .collect::<Vec<u64>>();
        self.data().notification_at = next;
        out.extend(self.take_explicit_aborts());
        out
    }
    fn holds(&self, ticket: u64) -> bool {
        Runner::holds(self, ticket)
    }
    fn pending(&self) -> Vec<(String, u64)> {
        Runner::pending(self)
    }
    fn timer(&self) -> Option<(f64, u64)> {
        self.timer_due_ms().map(|due| {
            let Some(Value::Number(serial)) = self.slot("serial") else {
                panic!("the timer fixture declares its instance serial")
            };
            (due, *serial as u64)
        })
    }
    fn state(&self) -> State {
        runtime::state(self)
    }
    fn key(&self) -> String {
        format!("{:?}", self.carry())
    }
    fn stored(self) -> Vec<(String, Vec<u8>)> {
        self.store().snapshot()
    }
    fn can_step(&self, _: &Command) -> Result<(), String> {
        Ok(())
    }
}
