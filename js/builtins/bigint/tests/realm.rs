#![forbid(unsafe_code)]

use exact_js_bigint::{BigIntTypedArrays, BigInts};
use exact_js_vm::{verify_with_units, Realm};
use exact_js_vm_api::bytecode::{BytecodeArtifact, Constant, Function, Op};
use exact_js_vm_api::{
    BuiltinUnit, CallOutcome, Failure, Host, HostArg, JsRealm, LimitKind, Limits, RequestId, Shape,
    Value,
};

struct NoHost;
impl Host for NoHost {
    fn call_sync(
        &mut self,
        _: u32,
        _: Vec<exact_js_vm_api::HostArg>,
    ) -> Result<exact_js_vm_api::HostValue, String> {
        Err("synchronous operation unavailable".into())
    }
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        unreachable!()
    }
}

fn fixture() -> BytecodeArtifact {
    use Op::*;
    let mut init = Function::new("__init__", 12);
    init.sites = 4;
    for (op, args) in [
        (NewObject, &[0, 0][..]),
        (StoreGlobal, &[2, 0]),
        (NewObject, &[1, 0]),
        (StoreGlobal, &[3, 1]),
        (NewObject, &[1, 0]),
        (StoreGlobal, &[4, 1]),
        (GetProp, &[2, 0, 0, 0]),
        (LoadConst, &[3, 4]),
        (Call, &[4, 2, 3, 1]),
        (StoreGlobal, &[5, 4]),
        (CoreGlobal, &[5, 3]),
        (StoreGlobal, &[6, 5]),
        (GetProp, &[6, 0, 1, 1]),
        (LoadInt, &[7, 1]),
        (CallConstructor, &[8, 6, 1, 7, 1]),
        (GetProp, &[6, 0, 2, 2]),
        (GetProp, &[7, 8, 5, 3]),
        (CallConstructor, &[9, 6, 1, 7, 1]),
        (LoadInt, &[10, 0]),
        (SetElem, &[8, 10, 4]),
        (StoreGlobal, &[7, 8]),
        (StoreGlobal, &[8, 9]),
        (LoadUndef, &[11]),
        (Return, &[11]),
    ] {
        init.emit(op, args);
    }
    let mut product = Function::new("product", 4);
    for (op, args) in [
        (LoadGlobal, &[0, 5][..]),
        (Mul, &[1, 0, 0]),
        (LoadGlobal, &[2, 6]),
        (Call, &[3, 2, 1, 1]),
        (Return, &[3]),
    ] {
        product.emit(op, args);
    }
    let mut views = Function::new("views", 7);
    for (op, args) in [
        (LoadGlobal, &[0, 7][..]),
        (LoadGlobal, &[1, 8]),
        (LoadInt, &[2, 0]),
        (GetElem, &[3, 0, 2]),
        (GetElem, &[4, 1, 2]),
        (Add, &[5, 3, 4]),
        (LoadGlobal, &[6, 6]),
        (Call, &[0, 6, 5, 1]),
        (Return, &[0]),
    ] {
        views.emit(op, args);
    }
    let mut p = BytecodeArtifact::new(vec![init, product, views]);
    p.globals = 9;
    p.required_units |= BuiltinUnit::BigInt as u32 | BuiltinUnit::TypedArrays as u32;
    p.constants = [
        "BigInt",
        "BigInt64Array",
        "BigUint64Array",
        "String",
        "18446744073709551615",
        "buffer",
    ]
    .into_iter()
    .map(|s| Constant::String(s.as_bytes().to_vec()))
    .collect();
    p
}

fn call(realm: &mut Realm, name: &str, shape: Shape) -> CallOutcome {
    realm.start_call(name, &[], &[], &shape, &mut NoHost)
}

#[test]
fn selected_integer_and_views_replay_through_the_same_heap() {
    let p = fixture();
    let limits = Limits::default();
    let mut r = Realm::with_builtins(limits, Default::default(), &BigIntTypedArrays)
        .with_bigint_provider(&BigInts);
    assert!(Realm::verify_bytecode(&p.encode()).is_err());
    r.load(verify_with_units(&p.encode(), p.required_units).unwrap())
        .unwrap();
    assert!(matches!(
        call(&mut r, "__init__", Shape::Unit),
        CallOutcome::Settled(Ok(_))
    ));
    let encoded = Realm::encode_snapshot(&r.snapshot().unwrap());
    assert_eq!(encoded.bytes[4], 16);
    let mut restored = r.restore_in_session(&encoded, limits, None).unwrap();
    for (name, expected) in [
        ("product", "340282366920938463426481119284349108225"),
        ("views", "18446744073709551614"),
    ] {
        let result = CallOutcome::Settled(Ok(Value::str(expected)));
        assert_eq!(call(&mut r, name, Shape::String), result);
        assert_eq!(call(&mut restored, name, Shape::String), result);
        assert_eq!(r.fuel_spent(), restored.fuel_spent());
        assert_eq!(
            Realm::encode_snapshot(&r.snapshot().unwrap()).bytes,
            Realm::encode_snapshot(&restored.snapshot().unwrap()).bytes
        );
    }
    assert!(Realm::from_checkpoint(&encoded, limits).is_err());
    let mut launch = r
        .restore_in_session(
            &encoded,
            Limits {
                call_fuel: 8,
                ..limits
            },
            Some(Default::default()),
        )
        .unwrap();
    assert_eq!(
        call(&mut launch, "product", Shape::String),
        CallOutcome::Settled(Err(Failure::Limit(LimitKind::Fuel)))
    );
    assert!(launch.is_retired());
    assert_eq!(
        call(&mut restored, "product", Shape::String),
        CallOutcome::Settled(Ok(Value::str("340282366920938463426481119284349108225")))
    );
}
