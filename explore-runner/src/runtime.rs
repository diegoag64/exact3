use crate::Delivery;
use exact_kernel::Kernel;
use exact_model::{Answer as WireAnswer, Completion, State, Verdict, fixtures::Fixture};
use exact_plan::{Plan, Value};
use exact_runner::runner::reply::SubscriptionRefusal;
use exact_runner::{Answer, DataError, DataSource, Outcome, Request, Runner, Store};
use std::sync::Arc;

/// Compiled once per factory, never in process-wide storage.
#[derive(Clone)]
pub struct Prepared {
    pub(crate) app: Fixture,
    pub(crate) plan: Arc<Plan>,
    pub(crate) host: HostPolicy,
    #[cfg(test)]
    pub(crate) wrong_delivery_refusal: bool,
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
        let source = Self::source(app);
        let plan = contract::compile(source).map_err(|e| format!("{app:?}: {e}"))?;
        Ok(Self {
            app,
            plan: Arc::new(plan),
            host: HostPolicy::Discard,
            #[cfg(test)]
            wrong_delivery_refusal: false,
        })
    }

    pub fn with_plan(mut self, plan: Plan) -> Self {
        self.plan = Arc::new(plan);
        self
    }
    pub fn source(app: Fixture) -> &'static str {
        match app {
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
        }
    }

    pub fn subject_id(&self) -> u16 {
        self.app as u16
    }

    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    fn carrier(&self) -> Carrier {
        Carrier {
            stream: self.app == Fixture::Subscription,
            independent: self.app == Fixture::Overlap,
            completion: None,
            refuse: false,
            parsed: 0,
            notification_at: 0,
            #[cfg(test)]
            wrong_delivery_refusal: self.wrong_delivery_refusal,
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
pub struct Carrier {
    stream: bool,
    independent: bool,
    completion: Option<Completion>,
    pub refuse: bool,
    pub parsed: usize,
    pub(crate) notification_at: usize,
    #[cfg(test)]
    pub(crate) wrong_delivery_refusal: bool,
}

impl DataSource for Carrier {
    fn numbered_subscriptions() -> bool {
        true
    }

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

type DeliveryResult = Result<Option<exact_kernel::CommitReceipt>, exact_runner::RunnerError>;
pub type StreamDelivery =
    dyn Fn(
        &mut Runner<Carrier>,
        u64,
        exact_runner::Message,
    ) -> Result<Option<exact_kernel::CommitReceipt>, SubscriptionRefusal>;

fn message() -> exact_runner::Message {
    exact_runner::Message {
        event: "message".into(),
        data: "fixture".into(),
        ..Default::default()
    }
}

pub(crate) fn deliver(
    runner: &mut Runner<Carrier>,
    ticket: u64,
    completion: Completion,
    refuse: bool,
) -> Option<Delivery> {
    let is_stream = runner.data_ref().stream
        && runner
            .pending()
            .iter()
            .any(|(name, pending)| name == "primary" && *pending == ticket);
    let outcome = if is_stream {
        Outcome::Message(message())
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
    deliver_reply(runner, completion, refuse, |runner| {
        runner.fulfill(ticket, outcome)
    })
}

pub(crate) fn deliver_subscription(
    runner: &mut Runner<Carrier>,
    deliver: &StreamDelivery,
    completion: Completion,
    refuse: bool,
) -> Delivery {
    with_completion(runner, completion, refuse, |runner| {
        let verdict = match deliver(runner, completion.sequence, message()) {
            Ok(Some(_)) => Verdict::Accepted,
            Err(SubscriptionRefusal::Commit(error)) => {
                assert!(refuse, "only the injected reply may refuse: {error:?}");
                Verdict::CommitRefused
            }
            Err(SubscriptionRefusal::Duplicate) => return Delivery::Duplicate,
            Err(SubscriptionRefusal::Gap { .. }) => return Delivery::Gap,
            Err(SubscriptionRefusal::Settling(_)) => return Delivery::Settling,
            Err(SubscriptionRefusal::Ended) => return Delivery::Ended,
            Err(SubscriptionRefusal::Consumed) => return Delivery::Reported(Verdict::Consumed),
            Err(SubscriptionRefusal::StaleConstruction) => {
                return Delivery::StaleConstruction;
            }
            Ok(None) => {
                panic!("fixture sends mapper messages, so an admitted delivery must settle")
            }
        };
        land_then(runner);
        Delivery::Reported(verdict)
    })
}

fn deliver_reply(
    runner: &mut Runner<Carrier>,
    completion: Completion,
    refuse: bool,
    fulfill: impl FnOnce(&mut Runner<Carrier>) -> DeliveryResult,
) -> Option<Delivery> {
    with_completion(runner, completion, refuse, |runner| {
        let before = runner.data_ref().parsed;
        let journal_before = runner.journal_start() + runner.journal().count();
        let result = fulfill(runner);
        if matches!(result, Ok(None)) && runner.data_ref().parsed == before {
            return None;
        }
        let refused = result.is_err()
            || runner
                .journal()
                .skip(journal_before.saturating_sub(runner.journal_start()))
                .any(|line| line.contains(" refused: "));
        assert!(
            !refused || (runner.data_ref().parsed > before && refuse),
            "only the injected reply may refuse"
        );
        land_then(runner);
        Some(Delivery::Reported(if refused {
            Verdict::CommitRefused
        } else {
            Verdict::Accepted
        }))
    })
}

fn with_completion<T>(
    runner: &mut Runner<Carrier>,
    completion: Completion,
    refuse: bool,
    fulfill: impl FnOnce(&mut Runner<Carrier>) -> T,
) -> T {
    runner.data().completion = Some(completion);
    runner.data().refuse = refuse;
    let result = fulfill(runner);
    runner.data().completion = None;
    runner.data().refuse = false;
    result
}

fn land_then(runner: &mut Runner<Carrier>) {
    let landed = runner.land_then();
    assert!(
        landed.error.is_none(),
        "fixture continuation settles: {:?}",
        landed.error
    );
}

#[cfg(test)]
#[path = "../tests/regression/runtime.rs"]
mod regression;
