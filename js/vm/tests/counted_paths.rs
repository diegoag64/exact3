//! Counted laws at the production lookup sites. Each runs a compiled program
//! through the realm and reads the development counts the VM keeps where the
//! work happens; each seed switches the production site to its general path.
#![cfg(debug_assertions)]
use exact_js_compile::compile_and_verify;
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
use exact_js_vm_api::*;

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected effect")
    }
    fn call_sync(&mut self, op: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host operation {op}")
    }
}

const OBJECTS: &str = "export function main(n) {
    let k = 0;
    for (let i = 0; i < n; i++) {
        const o = {};
        if (Object.getPrototypeOf(o) === Object.prototype) k += Object.keys(o).length + 1;
    }
    return k;
}";

/// Attribute-table probes made by one call of `main(size)`.
fn attribute_probes(size: usize, slow: bool) -> u64 {
    let (_, code) =
        compile_and_verify::<Realm>(OBJECTS, Mode::Module, &Default::default()).unwrap();
    let mut realm = Realm::new(Default::default(), Default::default());
    realm.load(code).unwrap();
    if slow {
        realm.seed_slow_paths();
    }
    let n = Value::Number(size as f64);
    let call = |realm: &mut Realm| match realm.start_call(
        "main",
        &[n.clone()],
        &[Shape::Number],
        &Shape::Number,
        &mut Local,
    ) {
        CallOutcome::Settled(Ok(v)) => assert_eq!(v, Value::Number(size as f64)),
        other => panic!("{other:?}"),
    };
    call(&mut realm);
    realm.reset_counts();
    call(&mut realm);
    realm.counts().attribute_probes.get()
}

/// An ordinary object's own storage is itself and its default prototype
/// takes one attribute probe: a warm iteration that creates an object, reads
/// its prototype and lists its keys probes the table at most twice.
#[test]
fn seeded_ordinary_storage_and_prototype_probe_once_each() {
    let bound = |size: usize, probes: u64| probes <= 2 * size as u64 + 8;
    for size in [64, 512] {
        let direct = attribute_probes(size, false);
        let seeded = attribute_probes(size, true);
        eprintln!("{size} objects: {direct} attribute probes, general path {seeded}");
        assert!(bound(size, direct), "{size}: {direct} probes");
        assert!(
            !bound(size, seeded),
            "{size}: the general path must exceed the bound"
        );
    }
}
