use exact_js_vm::{verify_with_units, IntlProvider, Realm};
use exact_js_vm_api::{CallOutcome, Host, HostArg, HostValue, JsRealm, RequestId, Shape, Value};

struct NoHost;

impl Host for NoHost {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected post")
    }

    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected host call")
    }
}

/// Runs a program the build compiled, with the unit mask the compiler selected.
pub fn check(compiled: &[u8], provider: Option<&'static dyn IntlProvider>, expected: &str) {
    let (units, code) = compiled.split_at(4);
    let units = u32::from_le_bytes(units.try_into().unwrap());
    let mut realm = Realm::new(Default::default(), Default::default());
    if let Some(provider) = provider {
        realm = realm.with_intl(provider);
    }
    let code = verify_with_units(code, units).unwrap();
    realm.load(code).unwrap();
    assert_eq!(
        realm.start_call("main", &[], &[], &Shape::String, &mut NoHost),
        CallOutcome::Settled(Ok(Value::str(expected)))
    );
    println!("{expected}");
}
