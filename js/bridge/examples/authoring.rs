#![forbid(unsafe_code)]
use exact_js_bridge::Manifest;
use exact_js_syntax::modules::Source;
use exact_js_vm::Realm;
use exact_js_vm_api::{
    platform::{DeclaredHostEntry, Operation},
    *,
};

#[derive(Default)]
struct Storage {
    posts: Vec<(RequestId, u32, Vec<HostArg>)>,
}
impl Host for Storage {
    fn post(&mut self, id: RequestId, op: u32, args: Vec<HostArg>) {
        self.posts.push((id, op, args));
    }
    fn call_sync(&mut self, op: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        Err(format!("unknown synchronous operation {op}"))
    }
}

pub fn replay() {
    let rows = Shape::List(Box::new(Shape::Record(vec![
        ("text".into(), Shape::String),
        ("due".into(), Shape::Option(Box::new(Shape::String))),
    ])));
    let entry = DeclaredHostEntry {
        module: "notes:store",
        name: "save",
        operation: 1,
        asynchronous: true,
        parameters: &[("rows", rows.clone())],
    };
    let manifest = Manifest {
        units: BuiltinUnit::Timers as u32,
        entries: &[entry],
        ..Default::default()
    };
    let source = Source {
        name: "notes.ts".into(),
        text: include_str!("notes.ts").into(),
    };
    let mut host = Storage::default();
    let limits = Limits {
        task_fuel: 1,
        ..Limits::default()
    };
    let started = exact_js_authoring::start(
        &manifest,
        &source,
        |_, _| None,
        limits,
        SessionInputs::default(),
        &mut host,
    )
    .unwrap();
    assert!(started.initializing.is_none());
    let mut live = started.realm;

    let result = live.start_call(
        "persist",
        &[Value::str("draft")],
        &[Shape::String],
        &Shape::Number,
        &mut host,
    );
    let CallOutcome::Pending(call) = result else {
        panic!("expected a storage request: {result:?}")
    };
    let (request, op, args) = host.posts.pop().unwrap();
    assert_eq!(op, 1);
    let expected = Value::list(vec![
        Value::record(vec![Value::str("draft"), Value::NONE]),
        Value::record(vec![
            Value::str("review"),
            Value::some(Value::str("tomorrow")),
        ]),
    ]);
    assert_eq!(args, [HostArg::Plan(expected, rows)]);

    let image = Realm::encode_snapshot(&live.snapshot().unwrap());
    let mut restored = manifest.restore_checkpoint(&image, limits).unwrap();
    let clock = SessionInput::ClockMs(50);
    let mut timers = Vec::new();
    for realm in [&mut live, &mut restored] {
        let saved = realm.deliver(
            realm.generation(),
            request,
            Completion::Ok(HostValue::Undefined),
            &mut host,
        );
        let (timer, op, args) = host.posts.pop().unwrap();
        assert_eq!(saved.posted, [timer]);
        assert_eq!(op, Operation::TimerSchedule as u32);
        assert_eq!(args, [HostArg::Number(1.), HostArg::Number(50.)]);
        timers.push(timer);
        realm.apply_session_input(clock).unwrap();
        let fired = realm.deliver(
            realm.generation(),
            timer,
            Completion::Ok(HostValue::Bool(true)),
            &mut host,
        );
        assert_eq!(fired.settled, [(call, Ok(Value::Number(50.)))]);
    }
    assert_eq!(timers[0], timers[1]);
    assert_eq!(live.fuel_spent(), restored.fuel_spent());
    assert_eq!(live.charged_bytes(), restored.charged_bytes());
    assert_eq!(
        Realm::encode_snapshot(&live.snapshot().unwrap()).digest,
        Realm::encode_snapshot(&restored.snapshot().unwrap()).digest
    );
}

fn main() {
    replay();
}
