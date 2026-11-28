//! The background ticket, the runner half (LLP 1097 D5): a scripted module
//! whose background work is a count of rounds, no engine.
use super::super::*;
use crate::{Outcome, Reply, Request, Response, Store, Work};
use exact_kernel::Kernel;

/// `save(v)` answers `v` now and leaves `rounds` operations to the
/// background; `bad` refuses. Each round lands one operation.
#[derive(Default)]
struct Saving {
    /// Background operations still to land.
    left: u64,
    /// A round is out.
    out: bool,
    /// The next round fails in the executor.
    fail: bool,
    logs: Vec<String>,
    landed: u64,
    module: Option<ModuleIdentity>,
}

impl DataSource for Saving {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        unreachable!("the fixture implements answer")
    }

    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        match (source, args.first()) {
            ("save", Some(Value::Number(n))) => {
                self.left += *n as u64;
                self.logs.push(format!("console: saving {n}"));
                Ok(Answer::Now(Value::Record(vec![Value::Number(*n)].into())))
            }
            _ => Err(DataError::Unavailable("refused".into())),
        }
    }

    fn background(&mut self, _: &Store) -> Option<Request> {
        if self.out || self.left == 0 {
            return None;
        }
        self.out = true;
        Some(Request::continuation(BACKGROUND))
    }

    fn background_landed(
        &mut self,
        _: &Store,
        outcome: Outcome,
    ) -> Result<Option<Request>, DataError> {
        self.out = false;
        if std::mem::take(&mut self.fail) {
            return Err(DataError::Unavailable("the store went away".into()));
        }
        assert!(matches!(outcome, Outcome::Response(_)));
        self.left -= 1;
        self.landed += 1;
        Ok(self.background(&Store::new("", Vec::<(String, Vec<u8>)>::new())))
    }

    fn background_state(&self) -> Option<BackgroundState> {
        Some(BackgroundState {
            queued: self.left.saturating_sub(1),
            in_flight: u64::from(self.left > 0),
            done: self.landed,
            ..Default::default()
        })
    }

    fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    fn module_identity(&self, _: &str) -> Option<ModuleIdentity> {
        self.module.clone()
    }
}

fn runner() -> Runner<Saving> {
    let plan = contract::compile(
        r#"
shape Saved
  n: number
component App
  mutation saved as shape Saved
  action save(n: number)
    send saved = save(n)
  state d = 1
  action bad
    send saved = bad()
  action trap
    d = 0
  view
    column
      text "saving"
      for probe in range(1 / d) key=probe
        text "probe"
"#,
    )
    .unwrap();
    Runner::boot_with_delivery_linked(
        RunnerLinks::required(&plan),
        plan,
        Saving::default(),
        Kernel::with_monospace(),
        None,
        Vec::new(),
        Default::default(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn done() -> Outcome {
    Outcome::Response(Response {
        status: 204,
        headers: vec![],
        body: vec![],
    })
}

/// The one round a host holds: its ticket.
fn round(r: &mut Runner<Saving>) -> Option<u64> {
    let mut out = r.take_requests();
    assert!(out.len() <= 1, "one round at a time: {out:?}");
    let req = out.pop()?;
    assert_eq!(req.target, "background");
    assert_eq!(req.request.continuation, Some(BACKGROUND));
    Some(req.ticket)
}

#[test]
fn a_round_is_in_flight_held_and_pending_and_its_rounds_never_forget() {
    let mut r = runner();
    #[cfg(debug_assertions)]
    r.measure(true, false);
    assert!(round(&mut r).is_none(), "an idle module hands out none");
    r.act("save", vec![Value::Number(3.)]).unwrap();
    let first = round(&mut r).expect("the background's round");
    assert!(r.holds(first) && r.has_pending());
    assert_eq!(r.in_flight(), [("background".to_string(), first)]);
    let mut tickets = vec![first];
    let mut ticket = first;
    for _ in 0..3 {
        assert_eq!(r.fulfill(ticket, done()).unwrap(), None, "no commit");
        match round(&mut r) {
            Some(next) => {
                assert!(!r.holds(ticket), "a fresh ticket each round");
                tickets.push(next);
                ticket = next;
            }
            None => break,
        }
    }
    assert_eq!(tickets.len(), 3);
    assert!(!r.has_pending());
    let journal: Vec<&str> = r.journal().collect();
    assert!(
        journal.iter().all(|l| !l.contains("forgot")),
        "{journal:#?}"
    );
    assert!(journal
        .iter()
        .any(|l| l.ends_with("background: storage (2 waiting)")));
    assert!(journal
        .iter()
        .any(|l| l.ends_with("background: done (3 operations)")));
    assert!(journal.iter().any(|l| l.ends_with("console: saving 3")));
    assert_eq!(r.data().landed, 3);
    #[cfg(debug_assertions)]
    {
        assert_eq!(r.ids.work.request_entries.get(), 0);
        assert_eq!(r.ids.work.transport_entries.get(), 0);
    }
}

#[test]
fn a_refused_commit_keeps_the_live_round_and_a_failure_is_journaled_alone() {
    let mut r = runner();
    r.act("save", vec![Value::Number(2.)]).unwrap();
    let ticket = round(&mut r).unwrap();
    assert!(r.act("bad", vec![]).is_err(), "the commit is refused");
    assert!(r.holds(ticket), "the restore kept the live round");
    let batch = r.batch;
    r.data().fail = true;
    assert_eq!(r.fulfill(ticket, done()).unwrap(), None);
    assert_eq!(r.batch, batch, "no commit, no update");
    assert!(r
        .journal()
        .any(|l| l.ends_with("background failed: the store went away")));
}

#[test]
fn a_refused_update_keeps_the_round_and_the_next_commit_stands() {
    let mut r = runner();
    r.act("save", vec![Value::Number(4.)]).unwrap();
    let ticket = round(&mut r).unwrap();
    assert!(r.act("trap", vec![]).is_err(), "the view fails to render");
    assert!(
        r.holds(ticket) && r.has_pending(),
        "the refusal kept the round"
    );
    assert_eq!(r.slot("d"), Some(&Value::Number(1.)));
    r.act("save", vec![Value::Number(1.)]).unwrap();
    assert_eq!(r.fulfill(ticket, done()).unwrap(), None);
    assert!(round(&mut r).is_some(), "the rounds go on");
    assert!(r.journal().all(|l| !l.contains("dropped")));
}

#[test]
fn a_request_free_plan_releases_its_sources_background_round() {
    let mut r = request_free(
        "component App\n  view\n    text \"Ready\"\n",
        Saving {
            left: 1,
            ..Saving::default()
        },
    );
    let ticket = round(&mut r).expect("the source's background round");
    assert!(r.holds(ticket));
    assert!(r.fulfill(ticket, done()).unwrap().is_none());
    assert!(round(&mut r).is_none());
    assert!(!r.holds(ticket));
    assert_eq!(r.data().landed, 1);
}

fn request_free(source: &str, data: Saving) -> Runner<Saving> {
    let plan = contract::compile(source).unwrap();
    let links = RunnerLinks::required(&plan);
    assert!(links.requests.is_none());
    Runner::boot_with_delivery_linked(
        links,
        plan,
        data,
        Kernel::with_monospace(),
        None,
        Vec::new(),
        Default::default(),
        Default::default(),
        "/",
    )
    .unwrap()
}

#[test]
fn a_request_free_plan_matches_its_background_generations_retirement() {
    let module = ModuleIdentity::default();
    let mut r = request_free(
        "component App\n  view\n    text \"Ready\"\n",
        Saving {
            left: 1,
            module: Some(module.clone()),
            ..Saving::default()
        },
    );
    let ticket = round(&mut r).expect("the source's background round");
    module.retire("the storage worker retired".into());
    r.collect_aborts();
    let (failed, outcome) = r
        .take_aborted_answer()
        .expect("the retired round is cancelled");
    assert_eq!(failed, ticket);
    assert!(outcome.summary().contains("the storage worker retired"));
    assert!(r.fulfill(ticket, outcome).unwrap().is_none());
    assert!(!r.holds(ticket));
    assert!(r.failed_tickets.is_empty());
    assert!(round(&mut r).is_none());
}

#[test]
fn a_request_free_plan_can_service_a_host_call_and_run_a_tool() {
    let mut r = request_free(
        r#"component App
  state shown = "Ready"
  tool show writes additive closed "Show the result." = show
  action show
    shown = "Done"
  view
    text shown
"#,
        Saving::default(),
    );
    let native = r.native_slot();
    native.host(Some(std::sync::Arc::new(|body, reply| {
        assert_eq!(body, b"{}");
        reply.send(done());
    })));
    let Dispatch::Run(Work::Later(work)) = r.native_work(&Request::native(b"{}".to_vec())) else {
        panic!("the host supplied a native handler");
    };
    work(Reply::new(|outcome| {
        assert!(matches!(outcome, Outcome::Response(_)))
    }));
    r.call_tool(
        "show",
        "{}",
        crate::CallHow {
            door: "agent".into(),
            ..Default::default()
        },
    )
    .unwrap();
    r.advance(0.0).unwrap();
    assert_eq!(r.slot("shown"), Some(&Value::str("Done")));
    assert!(round(&mut r).is_none());
}

#[test]
fn a_request_free_background_round_passes_the_fault_dispatch_hook() {
    let mut runner = request_free(
        "component App\n  view\n    text \"Ready\"\n",
        Saving {
            left: 1,
            ..Saving::default()
        },
    );
    let [request] = runner.take_requests().try_into().unwrap();
    assert!(runner.fault_dispatch(&request).is_none());
    assert!(runner.holds(request.ticket));
}
