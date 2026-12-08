//! A tool call's reply through `Storage` over a placed worker: the token the
//! runner hands back reaches the child's turn, so it ends and frees the Store.

use super::*;
use exact_data::Placed;
use exact_runner::{Reply, Work};
use std::sync::mpsc::channel;

/// Each answer reads the kept `count` and keeps one more.
#[derive(Default)]
struct Counter {
    identity: exact_runner::ModuleIdentity,
}
impl DataSource for Counter {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::Number(0.0))
    }
    fn app_id(&self) -> &str {
        "com.exact.test"
    }
    fn grants(&self) -> &str {
        "secret.keep count"
    }
    fn module_identity(&self, _: &str) -> Option<exact_runner::ModuleIdentity> {
        Some(self.identity.clone())
    }
    fn answer(&mut self, store: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        let count: u32 = store.get("count").unwrap_or("0").parse().unwrap();
        store.set("count", &(count + 1).to_string())?;
        Ok(Answer::Now(Value::Number(f64::from(count + 1))))
    }
}

type Host = Storage<Placed<Counter>>;
/// How `Storage` hands a tool's reply to its child, for the seed.
type ParseTool = fn(&mut Host, Option<u64>, &mut Store, Outcome) -> Result<Answer, DataError>;

/// The outcome of the worker turn `token` names, run as the host runs it.
fn ran(host: &mut Host, store: &Store, token: u64) -> Outcome {
    let Dispatch::Run(Work::Later(work)) = host.dispatch(token, store) else {
        panic!("{token}: a worker turn that runs now")
    };
    let (tx, rx) = channel();
    work(Reply::new(move |outcome| {
        let _ = tx.send(outcome);
    }));
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .expect("the worker replies")
}

/// What goes wrong when a tool call's turn replies through `parse`, with
/// `Storage`'s tokens ahead of its child's: the reply answers, and the
/// mutation's turn after it runs at once and sees the tool's write.
fn tool_reply_problems(parse: ParseTool) -> Vec<&'static str> {
    let mut problems = Vec::new();
    let mut placed = Placed::new(Counter::default(), Placement::Worker);
    placed.activate().unwrap();
    let mut host = Storage::new(placed);
    host.activate().unwrap();
    host.next = 100;
    let mut store = Store::new("secret.keep count", []);
    let Ok(Answer::Later(request)) = host.answer(&mut store, "tool:bump", &[]) else {
        panic!("a worker turn")
    };
    let outer = request.continuation.expect("a continuation");
    let Some(Pending::Tool(inner)) = host.pending.get(&outer) else {
        panic!("a tool call's continuation")
    };
    assert_ne!(outer, *inner, "Storage's token is not its child's");
    let outcome = ran(&mut host, &store, outer);
    match parse(&mut host, Some(outer), &mut store, outcome) {
        Ok(Answer::Now(Value::Number(n))) if n == 1.0 => {}
        _ => problems.push("the tool's reply does not answer"),
    }
    if !host.pending.is_empty() {
        problems.push("the tool's token outlives its reply");
    }
    let Ok(Answer::Later(next)) = host.answer_for(Target::Mutation(0), &mut store, "bump", &[])
    else {
        panic!("a worker turn")
    };
    match host.dispatch(next.continuation.unwrap(), &store) {
        Dispatch::Run(Work::Later(work)) => {
            let (tx, rx) = channel();
            work(Reply::new(move |outcome| {
                let _ = tx.send(outcome);
            }));
            let outcome = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            let answer = host.parse_for(Target::Mutation(0), &mut store, "bump", &[], outcome);
            if !matches!(answer, Ok(Answer::Now(Value::Number(n))) if n == 2.0) {
                problems.push("the next turn does not see the tool's write");
            }
        }
        Dispatch::Held => problems.push("the next turn is held: the Store is still reserved"),
        _ => problems.push("the next turn does not run"),
    }
    problems
}

#[test]
fn a_tool_reply_through_storage_ends_its_placed_turn() {
    let parse: ParseTool = |host, continuation, store, outcome| {
        host.parse_tool(None, continuation, store, "tool:bump", &[], outcome)
    };
    assert_eq!(tool_reply_problems(parse), Vec::<&str>::new());
}

/// Seed: `Storage` forwarding the runner's token to its child as it was.
#[test]
fn seeded_a_tool_reply_forwarded_untranslated_is_refused() {
    let parse: ParseTool = |host, continuation, store, outcome| {
        (host.source).parse_tool(None, continuation, store, "tool:bump", &[], outcome)
    };
    assert_eq!(
        tool_reply_problems(parse),
        [
            "the tool's reply does not answer",
            "the tool's token outlives its reply",
            "the next turn is held: the Store is still reserved"
        ]
    );
}

/// A source whose tool turn issues a follow-up native storage request on `parse_tool`,
/// then returns `Answer::Now` once the storage reply arrives.
#[derive(Default)]
struct ToolThenStorage {
    identity: exact_runner::ModuleIdentity,
    stage: u8,
}
impl DataSource for ToolThenStorage {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::Number(0.0))
    }
    fn app_id(&self) -> &str {
        "com.exact.test"
    }
    fn grants(&self) -> &str {
        "storage.read *"
    }
    fn module_identity(&self, _: &str) -> Option<exact_runner::ModuleIdentity> {
        Some(self.identity.clone())
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        self.stage = 1;
        Ok(Answer::Later(exact_runner::Request::storage(
            b"{\"op\":\"exists\",\"root\":\"data\",\"path\":\"probe.txt\"}".to_vec(),
        )))
    }
    fn parse_tool(
        &mut self,
        _: Option<u64>,
        _: Option<u64>,
        _: &mut Store,
        _: &str,
        _: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        if self.stage == 1 {
            self.stage = 2;
            Ok(Answer::Later(exact_runner::Request::storage(
                b"{\"op\":\"exists\",\"root\":\"data\",\"path\":\"probe2.txt\"}".to_vec(),
            )))
        } else {
            Ok(Answer::Now(Value::Bool(true)))
        }
    }
}

#[test]
fn a_tools_followup_native_storage_request_survives_forgotten_before_dispatch() {
    let dir = std::env::temp_dir().join(format!("exact-tool-storage-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut host = Storage::new(ToolThenStorage::default());
    host.configure_storage(dir.join("data"), dir.join("cache"), dir.join("tmp"))
        .unwrap();
    host.activate().unwrap();
    let mut store = Store::new("storage.read *", []);
    // First storage request from tool answer:
    let Ok(Answer::Later(req1)) = host.answer(&mut store, "tool:probe", &[]) else {
        panic!("expected storage continuation");
    };
    let tok1 = req1.continuation.expect("storage token");
    // Runner calls forgotten with no tool requests in flight; tool storage token must stay.
    host.forgotten(&store, &[]);
    let Dispatch::Run(Work::Now(work1)) = host.dispatch(tok1, &store) else {
        panic!("tool storage token was dropped by forgotten");
    };
    let out1 = work1();
    // Follow-up storage request returned from parse_tool:
    let Ok(Answer::Later(req2)) =
        host.parse_tool(None, Some(tok1), &mut store, "tool:probe", &[], out1)
    else {
        panic!("expected follow-up storage continuation");
    };
    let tok2 = req2.continuation.expect("follow-up storage token");
    // Intervening forgotten before follow-up storage dispatch must also keep tok2.
    host.forgotten(&store, &[]);
    let Dispatch::Run(Work::Now(work2)) = host.dispatch(tok2, &store) else {
        panic!("follow-up tool storage token was dropped by forgotten");
    };
    let out2 = work2();
    let ans = host
        .parse_tool(None, Some(tok2), &mut store, "tool:probe", &[], out2)
        .expect("final tool answer");
    assert_eq!(ans, Answer::Now(Value::Bool(true)));
    assert!(host.pending.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
