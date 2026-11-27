//! Retained thrown values are paid for: each retained handle is a visit of
//! the collection that marks it, and the text the host reads is metered.
use super::*;
use exact_js_vm_api::bytecode::{BytecodeArtifact, Function, Op};

struct NoHost;
impl Host for NoHost {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected host request");
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host request");
    }
}

#[test]
fn seeded_collection_pays_for_every_retained_handle() {
    let mut fail = Function::new("fail", 1);
    fail.emit(Op::Throw, &[0]);
    let artifact = BytecodeArtifact::new(vec![fail]).encode();
    let mut costs = Vec::new();
    let mut bytes = Vec::new();
    for handles in [8, 64, 512] {
        let mut r = Realm::new(Limits::default(), Default::default());
        r.load(Realm::verify_bytecode(&artifact).unwrap()).unwrap();
        let mut kept = Vec::new();
        for _ in 0..handles {
            match r.start_call(
                "fail",
                &[Value::Number(42.)],
                &[Shape::Number],
                &Shape::Unit,
                &mut NoHost,
            ) {
                CallOutcome::Settled(Err(Failure::Thrown(Thrown {
                    handle: Some(h), ..
                }))) => kept.push(h),
                other => panic!("{other:?}"),
            }
        }
        r.remaining = u64::MAX;
        bytes.push(r.charged());
        let before = r.state.fuel;
        r.collect().unwrap();
        costs.push(r.state.fuel - before);
        assert_eq!(
            r.read_thrown(&kept[0], None, &Shape::Number),
            Ok(Some(Value::Number(42.)))
        );
    }
    println!(
        "collection fuel with 8, 64 and 512 retained handles: {costs:?}; charged bytes {bytes:?}"
    );
    // Each retained handle is charged its table row.
    assert_eq!(bytes[1] - bytes[0], 48 * 56);
    assert_eq!(bytes[2] - bytes[1], 48 * 448);
    // One fuel per 64 visits: 504 more handles are at least 7 more fuel, and
    // the 8-handle collection pays no more than one batch for them.
    assert!(costs[2] - costs[0] >= 7, "{costs:?}");
    assert!(costs[1] - costs[0] <= 2, "{costs:?}");
}
