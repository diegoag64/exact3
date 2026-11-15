use exact_kernel::Kernel;
use exact_model::{Answer as WireAnswer, Completion, State, fixtures::Fixture};
use exact_plan::{Plan, Value};
use exact_runner::{Answer, DataError, DataSource, Outcome, Request, Runner, Store};
use std::sync::Arc;

/// Compiled once per factory, never in process-wide storage.
#[derive(Clone)]
pub struct Prepared {
    pub(crate) app: Fixture,
    pub(crate) plan: Arc<Plan>,
    pub(crate) host: HostPolicy,
}

/// How the host treats completions that outlive a runner instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostPolicy {
    Discard,
    Keep,
}

impl HostPolicy {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "discard" => Ok(Self::Discard),
            "keep" => Ok(Self::Keep),
            _ => Err("Use host discard or keep.".into()),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Discard => "discard",
            Self::Keep => "keep",
        }
    }
}

impl Prepared {
    pub fn with_host(mut self, host: HostPolicy) -> Self {
        self.host = host;
        self
    }

    pub fn host(&self) -> HostPolicy {
        self.host
    }

    pub fn compile(app: Fixture) -> Result<Self, String> {
        let source = match app {
            Fixture::Counter => include_str!("../apps/counter.contract"),
            Fixture::RetiredReply => include_str!("../apps/retired-reply.contract"),
            Fixture::MutationRefetch => include_str!("../apps/mutation-refetch.contract"),
            Fixture::Overlap => include_str!("../apps/overlap.contract"),
            Fixture::Subscription => include_str!("../apps/subscription.contract"),
            Fixture::Timer => include_str!("../apps/timer.contract"),
            Fixture::Durable => include_str!("../apps/durable.contract"),
            Fixture::RefusedCommit => include_str!("../apps/refused-commit.contract"),
            Fixture::Unrecoverable => include_str!("../apps/unrecoverable.contract"),
            Fixture::DurableOrdered => include_str!("../apps/durable-ordered.contract"),
        };
        let plan = contract::compile(source).map_err(|e| format!("{app:?}: {e}"))?;
        Ok(Self {
            app,
            plan: Arc::new(plan),
            host: HostPolicy::Discard,
        })
    }

    fn carrier(&self) -> Carrier {
        Carrier {
            stream: self.app == Fixture::Subscription,
            independent: self.app == Fixture::Overlap,
            completion: None,
            refuse: false,
            parsed: 0,
        }
    }

    pub(crate) fn reload(&self, carried: &exact_runner::Carried) -> Runner<Carrier> {
        Runner::boot_carrying(
            (*self.plan).clone(),
            self.carrier(),
            Kernel::with_monospace(),
            carried,
            Default::default(),
            "/",
        )
        .expect("reload fixture")
    }

    pub(crate) fn boot(&self, stored: Vec<(String, Vec<u8>)>) -> Runner<Carrier> {
        Runner::boot_stored(
            (*self.plan).clone(),
            self.carrier(),
            Kernel::with_monospace(),
            stored,
            Default::default(),
            "/",
        )
        .expect("a compiled fixture boots")
    }
}

/// An inert transport. No request leaves this process.
pub(crate) struct Carrier {
    stream: bool,
    independent: bool,
    completion: Option<Completion>,
    pub refuse: bool,
    pub parsed: usize,
}

impl DataSource for Carrier {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
    fn answer(&mut self, _: &mut Store, source: &str, _: &[Value]) -> Result<Answer, DataError> {
        if source != "reply" && source != "mutate" {
            return Err(DataError::UnknownSource(source.into()));
        }
        let mut request = if source == "mutate" {
            Request::post_json("https://example.test/reply", "{}")
        } else {
            Request::get("https://example.test/reply")
        };
        if self.independent {
            request = request.independent_http(1024);
        }
        Ok(if self.stream && source == "reply" {
            Answer::stream(request)
        } else {
            Answer::Later(request)
        })
    }
    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        self.parsed += 1;
        let completion = self
            .completion
            .expect("the transport supplies the completion");
        let (value, failed) = match completion.answer {
            WireAnswer::Value(v) => (v, false),
            WireAnswer::Failed(_) => (0, true),
        };
        Ok(Answer::Now(Value::record(vec![
            Value::Number(value as f64),
            Value::Number(completion.sequence as f64),
            Value::Bool(failed),
            Value::Bool(self.refuse),
        ])))
    }
}

pub(crate) fn state(runner: &Runner<Carrier>) -> State {
    ["p0", "p1", "p2"]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let Some(Value::Number(value)) = runner.slot(name) else {
                panic!("fixture slot {name} is numeric")
            };
            assert!(
                value.is_finite()
                    && value.fract() == 0.0
                    && *value >= i64::MIN as f64
                    && *value < -(i64::MIN as f64),
                "fixture observations use exact integers"
            );
            (i as u16, *value as i64)
        })
        .collect()
}

pub(crate) fn deliver(
    runner: &mut Runner<Carrier>,
    ticket: u64,
    completion: Completion,
    refuse: bool,
) -> (bool, bool) {
    runner.data().completion = Some(completion);
    runner.data().refuse = refuse;
    let before = runner.data_ref().parsed;
    let is_stream = runner.data_ref().stream
        && runner
            .pending()
            .iter()
            .any(|(name, pending)| name == "primary" && *pending == ticket);
    let outcome = if is_stream {
        Outcome::Message(exact_runner::Message {
            event: "message".into(),
            data: "fixture".into(),
            ..Default::default()
        })
    } else {
        Outcome::Response(exact_runner::Response {
            status: match completion.answer {
                WireAnswer::Failed(code) => code,
                _ => 200,
            },
            headers: vec![],
            body: vec![],
        })
    };
    let journal_before = runner.journal_start() + runner.journal().count();
    let result = runner.fulfill(ticket, outcome);
    let parsed = runner.data_ref().parsed > before;
    let refused = result.is_err()
        || runner
            .journal()
            .skip(journal_before.saturating_sub(runner.journal_start()))
            .any(|line| line.contains(" refused: "));
    assert!(
        !refused || (parsed && refuse),
        "only the injected reply may refuse"
    );
    if !refused {
        result.expect("fixture reply settles");
    }
    let landed = runner.land_then();
    assert!(
        landed.error.is_none(),
        "fixture continuation settles: {:?}",
        landed.error
    );
    runner.data().refuse = false;
    (parsed, refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_injected_flag_without_a_trap_cannot_report_refusal() {
        let mut prepared = Prepared::compile(Fixture::Overlap).unwrap();
        let source = include_str!("../apps/overlap.contract").replace("reply.reject ? 0 : 1", "1");
        prepared.plan = Arc::new(contract::compile(&source).unwrap());
        let mut runner = prepared.boot(vec![]);
        runner.act("a0", vec![Value::Bool(false)]).unwrap();
        let requests = runner.take_requests();
        let (applied, refused) = deliver(
            &mut runner,
            requests[1].ticket,
            Completion {
                sequence: 0,
                answer: WireAnswer::Value(1),
            },
            true,
        );
        assert!(applied);
        assert!(!refused);
        assert_eq!(state(&runner)[&0], 1);
    }
}
