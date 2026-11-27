//! What Annex B's admitted built-ins (LLP 1189 E6) cost a realm: its charge
//! and creation time empty, and after the prototypes that carry them are
//! made, with and without them.
use super::*;
use exact_js_vm_api::bytecode::{BytecodeArtifact, Constant, Function, Op};

/// The admitted Annex B methods installed by name from the core registry.
pub(super) const ANNEX_B: [&str; 20] = [
    "substr",
    "anchor",
    "big",
    "blink",
    "bold",
    "fixed",
    "fontcolor",
    "fontsize",
    "italics",
    "link",
    "small",
    "strike",
    "sub",
    "sup",
    "getYear",
    "setYear",
    "__defineGetter__",
    "__defineSetter__",
    "__lookupGetter__",
    "__lookupSetter__",
];

struct NoHost;
impl Host for NoHost {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected host request");
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host request");
    }
}

/// An empty export, and one that reads a member of String.prototype and of
/// Object.prototype, making both.
fn artifact() -> Vec<u8> {
    let mut empty = Function::new("empty", 1);
    empty.emit(Op::LoadUndef, &[0]);
    empty.emit(Op::Return, &[0]);
    let mut touch = Function::new("touch", 3);
    touch.sites = 2;
    touch.emit(Op::LoadConst, &[0, 0]);
    touch.emit(Op::GetProp, &[1, 0, 1, 0]);
    touch.emit(Op::NewObject, &[2, 0]);
    touch.emit(Op::GetProp, &[1, 2, 2, 1]);
    touch.emit(Op::LoadUndef, &[0]);
    touch.emit(Op::Return, &[0]);
    let mut artifact = BytecodeArtifact::new(vec![empty, touch]);
    artifact.constants = vec![
        Constant::String(b"s".to_vec()),
        Constant::String(b"slice".to_vec()),
        Constant::String(b"hasOwnProperty".to_vec()),
    ];
    artifact.encode()
}

fn measure(without: bool, export: &str) -> (usize, u64, std::time::Duration) {
    let bytes = artifact();
    let mut best = std::time::Duration::MAX;
    let mut reading = (0, 0);
    for _ in 0..11 {
        let start = std::time::Instant::now();
        let mut r = Realm::new(Limits::default(), Default::default());
        r.without_annex_b = without;
        r.load(Realm::verify_bytecode(&bytes).unwrap()).unwrap();
        let outcome = r.start_call(export, &[], &[], &Shape::Unit, &mut NoHost);
        best = best.min(start.elapsed());
        assert_eq!(outcome, CallOutcome::Settled(Ok(Value::Unit)));
        reading = (r.charged(), r.fuel_spent());
    }
    (reading.0, reading.1, best)
}

#[test]
fn annex_b_methods_cost_only_the_prototypes_that_carry_them() {
    for export in ["empty", "touch"] {
        let with = measure(false, export);
        let without = measure(true, export);
        println!(
            "{export}: with Annex B {} bytes, {} fuel, {:?}; without {} bytes, {} fuel, {:?}",
            with.0, with.1, with.2, without.0, without.1, without.2
        );
        if export == "empty" {
            assert_eq!((with.0, with.1), (without.0, without.1));
        } else {
            assert!(with.0 > without.0 && with.1 > without.1);
        }
    }
}
