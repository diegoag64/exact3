//! Semantics the allocation pass's direct paths must keep: an arguments
//! object's `@@iterator` is the realm's `%Array.prototype.values%`, whether
//! or not a collection ran and after the public property is replaced; and a
//! class field is defined, never set, over an inherited setter, on a proxy
//! and on a non-extensible object (ECMA-262 §7.3.33 DefineField).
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

fn answer(source: &str) -> String {
    answer_seeded(source, None)
}

fn answer_seeded(source: &str, seed: Option<exact_js_vm::Seed>) -> String {
    let (_, code) = compile_and_verify::<Realm>(source, Mode::Module, &Default::default()).unwrap();
    let limits = Limits {
        call_fuel: 1 << 32,
        ..Default::default()
    };
    let mut realm = Realm::new(limits, Default::default());
    realm.load(code).unwrap();
    #[cfg(debug_assertions)]
    if let Some(seed) = seed {
        realm.seed(seed);
    }
    #[cfg(not(debug_assertions))]
    assert!(seed.is_none());
    match realm.start_call("main", &[], &[], &Shape::String, &mut Local) {
        CallOutcome::Settled(Ok(v)) => v.text().to_owned(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn arguments_iterate_with_the_realms_original_values() {
    let source = "const args = function () { return arguments; };
export function main() {
    const original = Array.prototype.values;
    const first = args(1, 2);
    first[Symbol.iterator].tag = 'kept';
    Array.prototype.values = function () { return 'replaced'; };
    const second = args(3);
    let junk = null;
    for (let i = 0; i < 100000; i++) junk = [i, {i}];
    const third = args(4, 5, 6);
    const same = [first, second, third].map(a => a[Symbol.iterator] === original);
    const spread = [...third].join(',');
    return same.join(',') + '|' + third[Symbol.iterator].tag + '|' + spread;
}";
    assert_eq!(answer(source), "true,true,true|kept|4,5,6");
    // The seed gives each arguments object a function of its own.
    #[cfg(debug_assertions)]
    assert_eq!(
        answer_seeded(source, Some(exact_js_vm::Seed::ArgumentsIterator)),
        "false,false,false|undefined|4,5,6"
    );
}

#[test]
fn a_class_field_is_defined_not_set() {
    let source = "let setterCalls = 0;
class Base {
    constructor(target) { return target; }
}
Object.defineProperty(Base.prototype, 'x', { set(v) { setterCalls++; }, configurable: true });
class Plain extends Base { x = 1; }
const traps = [];
const proxy = new Proxy({}, {
    defineProperty(t, k, d) { traps.push('define ' + String(k)); return Reflect.defineProperty(t, k, d); },
    set(t, k, v) { traps.push('set ' + String(k)); return Reflect.set(t, k, v); },
});
class OnProxy extends Base { y = 2; }
class Sealed extends Base { z = 3; }
export function main() {
    const plain = new Plain({});
    const own = Object.getOwnPropertyDescriptor(plain, 'x');
    const inherited = new Plain(Object.create(Base.prototype));
    new OnProxy(proxy);
    let refused = 'none';
    try {
        new Sealed(Object.preventExtensions({}));
    } catch (e) {
        refused = e.constructor.name;
    }
    return [setterCalls, own.value, own.writable, own.enumerable, own.configurable,
        Object.getOwnPropertyDescriptor(inherited, 'x').value, traps.join(';'), refused].join(',');
}";
    assert_eq!(answer(source), "0,1,true,true,true,1,define y,TypeError");
}
