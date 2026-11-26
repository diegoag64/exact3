use super::runner_crate::{
    Answer, DataError, DataSource, Dispatch, Outcome, Reply, Request, Runner, RunnerLinks, Store,
    Work,
};
use exact_kernel::{Kernel, NodeType, SCHEMA_DIGEST};
use exact_plan::{asm::Asm, builder::PlanBuilder, MutationMode, TypeKind, Value};
use serde_json::{json, Value as Json};
use std::sync::{Arc, Mutex};

struct Data;

impl DataSource for Data {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }

    fn answer(&mut self, _: &mut Store, name: &str, _: &[Value]) -> Result<Answer, DataError> {
        assert_eq!(name, "scan_from_data");
        Ok(Answer::Later(Request::native(
            br#"{"extension":"fixture","send":"scan"}"#.to_vec(),
        )))
    }
}

pub fn run() {
    let mut b = PlanBuilder::new(SCHEMA_DIGEST, 1);
    let number = b.primitive(TypeKind::Number);
    b.source("scan_from_data", &[], number);
    let scan = b.source("scan", &[], number);
    let reading = b.source("reading", &[], number);
    for (source, name, send, substitute) in [
        (
            scan,
            "scan",
            true,
            r#"{"from":"reading","ticket":"value","stopped":{"error":"Stopped"}}"#,
        ),
        (reading, "reading", false, "{}"),
    ] {
        b.module(
            source,
            ("fixture", "fixture"),
            name,
            send,
            false,
            "never",
            "",
            substitute,
        );
    }
    let slot_type = b.option(number);
    let none = b.constant(&Value::NONE);
    let slot = b.slot("reading_result", slot_type, none);
    let mutation = b.mutation("reading_result", slot, number);
    b.set_mutation_mode(mutation, MutationMode::Newest);
    let mut action = Asm::new();
    action.send(mutation, b.str("scan_from_data"), 0);
    let action = b.code(action);
    b.action("scan", &[], &[slot], action);
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let plan = b.finish().unwrap();
    let mut runner = Runner::boot_with_delivery_linked(
        RunnerLinks::required(&plan),
        plan,
        Data,
        Kernel::with_monospace(),
        None,
        Vec::new(),
        Default::default(),
        Default::default(),
        "/",
    )
    .unwrap();

    let events: Arc<Mutex<Vec<Json>>> = Default::default();
    let native = events.clone();
    runner
        .native_slot()
        .host(Some(Arc::new(move |body: Vec<u8>, _: Reply| {
            native
                .lock()
                .unwrap()
                .push(serde_json::from_slice(&body).unwrap());
        })));

    let missing = Request::native(br#"{"extension":"fixture","send":"missing"}"#.to_vec());
    let Dispatch::Run(Work::Now(answer)) = runner.native_work(&missing) else {
        panic!("an undeclared send answers immediately");
    };
    let Outcome::Response(answer) = answer() else {
        panic!("an undeclared send returns an error response");
    };
    assert_eq!(
        serde_json::from_slice::<Json>(&answer.body).unwrap(),
        json!({"error":"NotSupportedError"})
    );
    assert!(runner.device_holds().is_empty());

    runner.act("scan", vec![]).unwrap();
    let [first] = runner.take_requests().try_into().ok().expect("one request");
    let Dispatch::Run(Work::Later(work)) = runner.native_work(&first.request) else {
        panic!("the declared send waits for a value");
    };
    let heard = events.clone();
    work(Reply::new(move |outcome| {
        let Outcome::Response(answer) = outcome else {
            panic!("the held call returns its stopped response");
        };
        heard
            .lock()
            .unwrap()
            .push(serde_json::from_slice(&answer.body).unwrap());
    }));
    assert!(events.lock().unwrap().is_empty());
    let [hold] = runner.device_holds() else {
        panic!("the declared call has one held ticket");
    };
    let hold = hold.ticket;

    assert!(runner.act("scan", vec![Value::Number(1.)]).is_err());
    assert!(runner.holds(first.ticket));
    assert_eq!(runner.device_holds()[0].ticket, hold);
    assert!(events.lock().unwrap().is_empty());

    runner.act("scan", vec![]).unwrap();
    let [replacement] = runner
        .take_requests()
        .try_into()
        .ok()
        .expect("one replacement");
    assert_ne!(first.ticket, replacement.ticket);
    assert!(!runner.holds(first.ticket));
    assert!(runner.holds(replacement.ticket));
    assert!(!runner.device_holds().iter().any(|h| h.ticket == hold));
    assert_eq!(
        *events.lock().unwrap(),
        [
            json!({"extension":"fixture","cancel":1}),
            json!({"error":"Stopped"}),
        ]
    );
}

#[test]
fn a_superseded_data_send_cancels_then_retires_its_held_call() {
    run();
}
