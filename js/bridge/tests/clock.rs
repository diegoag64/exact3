#![forbid(unsafe_code)]
use exact_js_compile::compile_graph_with_provenance;
use exact_js_syntax::{
    modules::{link, Source},
    Options,
};
use exact_js_vm::{verify_with_units, Realm};
use exact_js_vm_api::*;
#[derive(Default)]
struct Timer(Vec<(RequestId, Vec<HostArg>)>);
impl Host for Timer {
    fn post(&mut self, id: RequestId, op: u32, args: Vec<HostArg>) {
        assert_eq!(op, platform::Operation::TimerSchedule as u32);
        self.0.push((id, args));
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected sync call")
    }
}
#[test]
fn seeded_clock_advances_a_pending_retry_and_replays_from_its_checkpoint() {
    let timers = exact_js_platform::selected(BuiltinUnit::Timers as u32)
        .next()
        .unwrap();
    let graph = link("app.ts", "import 'exact:timers'; export async function retry(){const start=Date.now();await new Promise(done=>setTimeout(done,500));return Date.now()-start}", &Options{platform_units: BuiltinUnit::Timers as u32,..Default::default()},|_,_|Some(Source{name:timers.module.into(),text:timers.source.into()})).unwrap();
    let (code, _) = compile_graph_with_provenance(&graph, timers.entries).unwrap();
    let mut realm = Realm::new(
        Default::default(),
        SessionInputs {
            clock_ms: 1000,
            ..Default::default()
        },
    );
    realm
        .load(verify_with_units(&code.encode(), code.required_units).unwrap())
        .unwrap();
    let mut timer = Timer::default();
    let CallOutcome::Pending(call) =
        realm.start_call("retry", &[], &[], &Shape::Number, &mut timer)
    else {
        panic!("timer did not post")
    };
    assert_eq!(timer.0.len(), 1);
    let request = timer.0[0].0;
    let image = Realm::encode_snapshot(&realm.snapshot().unwrap());
    let mut replay = Realm::from_checkpoint(&image, Limits::default()).unwrap();
    let before = (
        realm.charged_bytes(),
        realm.fuel_spent(),
        realm.generation(),
    );
    let recorded = realm.set_clock_ms(1500).unwrap();
    replay.apply_session_input(recorded).unwrap();
    assert!(realm.set_clock_ms(1499).is_err());
    assert_eq!(
        before,
        (
            realm.charged_bytes(),
            realm.fuel_spent(),
            realm.generation()
        )
    );
    for r in [&mut realm, &mut replay] {
        let out = r.deliver(
            r.generation(),
            request,
            Completion::Ok(HostValue::Bool(true)),
            &mut timer,
        );
        assert_eq!(out.settled, [(call, Ok(Value::Number(500.)))]);
    }
    assert_eq!(realm.fuel_spent(), replay.fuel_spent());
    assert_eq!(
        Realm::encode_snapshot(&realm.snapshot().unwrap()).bytes,
        Realm::encode_snapshot(&replay.snapshot().unwrap()).bytes
    );
}
