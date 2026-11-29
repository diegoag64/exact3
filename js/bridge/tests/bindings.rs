#![forbid(unsafe_code)]
#[path = "../examples/bindings/notes.rs"]
mod notes;

use exact_js_bridge::bindings::{Binding, TypedCall};
use exact_js_bridge::Manifest;
use exact_js_syntax::modules::Source;
use exact_js_vm_api::*;

#[derive(Default)]
struct Store {
    requests: Vec<RequestId>,
    rows: Vec<notes::Note>,
}
impl Host for Store {
    fn post(&mut self, id: RequestId, op: u32, args: Vec<HostArg>) {
        self.requests.push(id);
        if op == notes::store::save::OPERATION {
            self.rows = notes::store::save::decode(&args).unwrap().rows;
        } else {
            assert_eq!(op, platform::Operation::TimerSchedule as u32);
        }
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        unreachable!()
    }
}

#[test]
fn generated_bindings_call_a_typed_export_decode_the_save_and_settle_its_answer() {
    let definitions = notes::entries();
    let entries: Vec<_> = definitions.iter().map(|op| op.entry()).collect();
    let manifest = Manifest {
        units: BuiltinUnit::Timers as u32,
        entries: &entries,
        ..Default::default()
    };
    let source = Source {
        name: "notes.ts".into(),
        text: include_str!("../examples/notes.ts").into(),
    };
    let mut host = Store::default();
    let mut realm = exact_js_authoring::start(
        &manifest,
        &source,
        |_, _| None,
        Limits::default(),
        SessionInputs::default(),
        &mut host,
    )
    .unwrap()
    .realm;
    let TypedCall::Pending(call) =
        notes::exports::persist(&mut realm, &mut host, "draft".to_owned())
    else {
        panic!("missing storage request")
    };
    assert_eq!(
        host.rows,
        [
            notes::Note {
                text: "draft".into(),
                due: None
            },
            notes::Note {
                text: "review".into(),
                due: Some("tomorrow".into())
            }
        ]
    );
    let mut saved = realm.deliver(
        realm.generation(),
        host.requests[0],
        Completion::Ok(notes::store::save::reply(()).unwrap()),
        &mut host,
    );
    assert!(call.take(&mut saved).is_none());
    realm.set_clock_ms(50).unwrap();
    let mut fired = realm.deliver(
        realm.generation(),
        host.requests[1],
        Completion::Ok(HostValue::Bool(true)),
        &mut host,
    );
    assert_eq!(call.take(&mut fired), Some(Ok(50.0)));
    let wrong = HostArg::Plan(Value::list(vec![]), Shape::List(Box::new(Shape::Number)));
    assert!(notes::store::save::decode(&[wrong]).is_err());
    assert!(notes::Note::from_plan(&Value::record(vec![Value::Bool(false)])).is_err());
}

#[test]
fn binding_rejects_nonfinite_numbers_at_any_depth() {
    for n in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(n.into_plan().unwrap_err().message.contains("finite number"));
        assert!(vec![Some(1.), Some(n)].into_plan().is_err());
    }
    for n in [0., -0., f64::MAX, f64::MIN_POSITIVE] {
        let encoded = Some(vec![n]).into_plan().unwrap();
        let decoded = Option::<Vec<f64>>::from_plan(&encoded).unwrap().unwrap();
        assert_eq!(n.to_bits(), decoded[0].to_bits());
    }
}

fn generator() -> std::process::Command {
    let mut cmd = std::process::Command::new("python3");
    cmd.arg(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/check_bindings.py"
    ));
    cmd
}

#[test]
fn generated_files_match_the_declared_contract() {
    assert!(generator().status().unwrap().success());
}

#[test]
#[ignore = "requires a TypeScript type checker on PATH or in EXACT_TSC"]
fn seeded_wrong_fields_fail_both_type_checkers() {
    let test = std::env::current_exe().unwrap();
    assert!(generator()
        .arg("--deps")
        .arg(test.parent().unwrap())
        .status()
        .unwrap()
        .success());
}
