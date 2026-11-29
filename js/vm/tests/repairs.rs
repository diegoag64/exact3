//! What the dispatch and object-model stages must keep from the general path
//! they shortcut: `instanceof`'s depth limit through bound functions, the
//! collection of symbols only dead objects named, and walks that are counted
//! and bounded.
use exact_js_compile::compile_and_verify;
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
#[cfg(debug_assertions)]
use exact_js_vm::Seed;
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

fn realm_with(source: &str, limits: Limits) -> Realm {
    let (_, code) = compile_and_verify::<Realm>(source, Mode::Module, &Default::default()).unwrap();
    let mut realm = Realm::new(limits, Default::default());
    realm.load(code).unwrap();
    realm
}

fn realm(source: &str) -> Realm {
    realm_with(
        source,
        Limits {
            call_fuel: 1 << 32,
            ..Default::default()
        },
    )
}

fn text(realm: &mut Realm, name: &str) -> String {
    match realm.start_call(name, &[], &[], &Shape::String, &mut Local) {
        CallOutcome::Settled(Ok(v)) => v.text().to_owned(),
        other => panic!("{name}: {other:?}"),
    }
}

const BOUND: &str = "function F() {}
// Each bound function's name is made a number, so the next one is named
// \"bound \" and the chain's names do not grow with its depth.
function wrap(C, n) {
    for (let i = 0; i < n; i++) {
        C = C.bind(null);
        Object.defineProperty(C, 'name', {value: 0});
    }
    return C;
}
function chain(n) { return wrap(F, n); }
function test(C, v) {
    try { return String(v instanceof C); } catch (e) { return e.name + ': ' + e.message; }
}
export function forty() { return test(chain(40), new F()); }
export function thirty() { return test(chain(30), new F()); }
export function deep() { return test(chain(10000), new F()); }
export function built() { return typeof chain(10000); }
function middle(outer) {
    let C = chain(10);
    Object.defineProperty(C, Symbol.hasInstance, {value: v => v === 1});
    C = wrap(C, outer);
    return test(C, 1) + ' ' + test(C, 2);
}
export function handled() { return middle(10); }
export function handledDeep() { return middle(40); }
export function handledDeeper() { return middle(10000); }";

/// `instanceof` through bound functions stands in for one call of the
/// realm's `Function.prototype[@@hasInstance]` at each bound target, so a
/// chain deeper than the native callback limit (32) throws the catchable
/// `RangeError` the call makes, a shallower one answers, and a target in the
/// middle with its own `Symbol.hasInstance` is asked at its depth.
#[test]
fn instanceof_through_bound_functions_keeps_the_depth_limit() {
    let expected = [
        ("thirty", "true"),
        ("forty", "RangeError: builtin callback depth"),
        ("handled", "true false"),
        (
            "handledDeep",
            "RangeError: builtin callback depth RangeError: builtin callback depth",
        ),
    ];
    for (name, answer) in expected {
        let mut direct = realm(BOUND);
        assert_eq!(text(&mut direct, name), answer, "{name}");
        #[cfg(debug_assertions)]
        {
            let mut called = realm(BOUND);
            called.seed(Seed::InstanceOfCall);
            assert_eq!(
                text(&mut called, name),
                answer,
                "{name}, calling the handler"
            );
        }
    }
}

/// A chain of 10,000 bound functions is refused at the same depth, without
/// recursing on the host's stack for each target.
#[test]
fn instanceof_through_ten_thousand_bound_functions_throws() {
    let mut direct = realm_with(
        BOUND,
        Limits {
            call_fuel: 1 << 32,
            heap_bytes: 64 << 20,
            ..Default::default()
        },
    );
    assert_eq!(text(&mut direct, "built"), "function");
    assert_eq!(
        text(&mut direct, "deep"),
        "RangeError: builtin callback depth"
    );
    assert_eq!(
        text(&mut direct, "handledDeeper"),
        "RangeError: builtin callback depth RangeError: builtin callback depth"
    );
}

const SYMBOLS: &str = "export function step(i) {
    const o = {};
    o[Symbol('x'.repeat(8192) + i)] = 1;
    return 0;
}
let kept = null;
let keep = null;
export function hold() {
    keep = Symbol('kept');
    kept = {};
    kept[keep] = 'held';
    kept.after = 1;
    return 'held';
}
export function read() {
    const fresh = {};
    const late = Symbol('late');
    fresh[late] = 'fresh';
    return [kept[keep], Object.getOwnPropertySymbols(kept)[0] === keep,
        Reflect.ownKeys(kept).length, fresh[late], Object.getOwnPropertySymbols(fresh).length,
        String(kept[late]), String(fresh[keep])].join(',');
}";

/// A symbol a shape transition names is collected once no live object's
/// shape descends from the transition: a thousand turns, each keying a
/// throwaway object by a fresh 8 KiB symbol, run under a 4 MiB heap and
/// leave the charge where it was after the tenth; an object still holding
/// its symbol keeps it; and an image written afterwards restores.
#[test]
fn a_dead_symbol_key_is_collected_with_its_object() {
    let limits = Limits {
        call_fuel: 1 << 32,
        heap_bytes: 4 << 20,
        ..Default::default()
    };
    let mut realm = realm_with(SYMBOLS, limits);
    assert_eq!(text(&mut realm, "hold"), "held");
    let mut tenth = 0;
    for i in 0..1000 {
        match realm.start_call(
            "step",
            &[Value::Number(f64::from(i))],
            &[Shape::Number],
            &Shape::Number,
            &mut Local,
        ) {
            CallOutcome::Settled(Ok(_)) => {}
            other => panic!("turn {i}: {other:?} at {} bytes", realm.charged_bytes()),
        }
        if i == 10 {
            tenth = realm.charged_bytes();
        }
    }
    let last = realm.charged_bytes();
    eprintln!("charge after turn 10: {tenth}; after turn 1000: {last}");
    // Keeping every symbol a transition ever named fills the heap.
    #[cfg(debug_assertions)]
    {
        let mut kept = realm_with(SYMBOLS, limits);
        kept.seed(Seed::ShapeTableScan);
        let refused = (0..1000).any(|i| {
            !matches!(
                kept.start_call(
                    "step",
                    &[Value::Number(f64::from(i))],
                    &[Shape::Number],
                    &Shape::Number,
                    &mut Local,
                ),
                CallOutcome::Settled(Ok(_))
            )
        });
        assert!(
            refused,
            "the seeded collector kept every symbol within the heap"
        );
    }
    assert!(last <= tenth + (256 << 10), "{tenth} then {last}");
    let expected = "held,true,2,fresh,1,undefined,undefined";
    assert_eq!(text(&mut realm, "read"), expected);
    let image = Realm::encode_snapshot(&realm.snapshot().unwrap());
    let mut restored = Realm::from_checkpoint(&image, limits).unwrap();
    assert_eq!(text(&mut restored, "read"), expected);
}

#[cfg(debug_assertions)]
const NAMES: &str = "let junk = null;
export function main(n) {
    for (let i = 0; i < n; i++) { const o = {}; o['k' + i] = i; }
    for (let i = 0; i < 40000; i++) junk = [i, i, i, i];
    return n;
}";

/// A collection examines only the shape-table nodes that name a symbol:
/// after 1,024 and 8,192 distinct string-keyed transitions it examines none.
#[cfg(debug_assertions)]
#[test]
fn a_collection_examines_only_symbol_nodes() {
    for n in [1024u32, 8192] {
        let mut realm = realm(NAMES);
        realm.reset_counts();
        let start = realm.fuel_spent();
        match realm.start_call(
            "main",
            &[Value::Number(f64::from(n))],
            &[Shape::Number],
            &Shape::Number,
            &mut Local,
        ) {
            CallOutcome::Settled(Ok(_)) => {}
            other => panic!("{other:?}"),
        }
        let counts = realm.counts();
        let (collections, nodes) = (counts.collections.get(), counts.shape_nodes.get());
        eprintln!(
            "{n} transitions: {collections} collections examined {nodes} shape nodes; fuel {}",
            realm.fuel_spent() - start
        );
        assert!(collections > 0, "{n}: no collection ran");
        assert_eq!(
            nodes, 0,
            "{n}: {nodes} shape nodes over {collections} collections"
        );
        let mut scanned = realm_with_seed(NAMES, Seed::ShapeTableScan);
        scanned.reset_counts();
        match scanned.start_call(
            "main",
            &[Value::Number(f64::from(n))],
            &[Shape::Number],
            &Shape::Number,
            &mut Local,
        ) {
            CallOutcome::Settled(Ok(_)) => {}
            other => panic!("{other:?}"),
        }
        let seeded = scanned.counts().shape_nodes.get();
        assert!(
            seeded >= u64::from(n),
            "{n}: the seeded scan examined {seeded}"
        );
    }
}

#[cfg(debug_assertions)]
const DEEP: &str = "let o = null;
export function main(n) {
    o = null;
    for (let i = 0; i < n; i++) o = Object.create(o);
    return String(o.missing);
}";

/// Deciding that a read site may remember an absence takes no prototype step
/// beyond the lookup that found it, at chains of 500 and 4,000 links.
#[cfg(debug_assertions)]
#[test]
fn remembering_an_absence_walks_no_chain_again() {
    for n in [500u32, 4000] {
        let mut realm = realm(DEEP);
        realm.reset_counts();
        let start = realm.fuel_spent();
        match realm.start_call(
            "main",
            &[Value::Number(f64::from(n))],
            &[Shape::Number],
            &Shape::String,
            &mut Local,
        ) {
            CallOutcome::Settled(Ok(v)) => assert_eq!(v.text(), "undefined"),
            other => panic!("{other:?}"),
        }
        let steps = realm.counts().admission_steps.get();
        eprintln!(
            "{n} links: {steps} admission steps; fuel {}",
            realm.fuel_spent() - start
        );
        assert_eq!(steps, 0, "{n}: {steps} admission steps");
        let mut walked = realm_with_seed(DEEP, Seed::AdmissionWalk);
        walked.reset_counts();
        match walked.start_call(
            "main",
            &[Value::Number(f64::from(n))],
            &[Shape::Number],
            &Shape::String,
            &mut Local,
        ) {
            CallOutcome::Settled(Ok(v)) => assert_eq!(v.text(), "undefined"),
            other => panic!("{other:?}"),
        }
        let seeded = walked.counts().admission_steps.get();
        assert!(seeded >= u64::from(n), "{n}: the seeded walk took {seeded}");
    }
}

#[cfg(debug_assertions)]
fn realm_with_seed(source: &str, seed: Seed) -> Realm {
    let mut realm = realm(source);
    realm.seed(seed);
    realm
}
