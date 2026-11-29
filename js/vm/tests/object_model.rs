//! Semantics the object-model stage's direct paths must keep. Each program's
//! answer is compared with the answer the same program gives with the
//! production site sent down its general path, so a direct path that changes
//! what a program can observe fails here.
use exact_js_compile::compile_and_verify;
use exact_js_syntax::Mode;
use exact_js_vm::{Realm, Seed};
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

fn realm(source: &str, seed: Option<Seed>) -> Realm {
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
    let _ = seed;
    realm
}

fn call(realm: &mut Realm, name: &str) -> String {
    match realm.start_call(name, &[], &[], &Shape::String, &mut Local) {
        CallOutcome::Settled(Ok(v)) => v.text().to_owned(),
        other => panic!("{name}: {other:?}"),
    }
}

/// `setup` and then `check` in one realm, and `check` again in the realm an
/// encoded image of it restores to.
fn answers(source: &str, seed: Option<Seed>) -> [String; 3] {
    let mut live = realm(source, seed);
    let setup = call(&mut live, "setup");
    let image = Realm::encode_snapshot(&live.snapshot().unwrap());
    let check = call(&mut live, "check");
    let limits = Limits {
        call_fuel: 1 << 32,
        ..Default::default()
    };
    let mut restored = Realm::from_checkpoint(&image, limits).unwrap();
    // A restored realm is unseeded: the restored leg takes the seed again.
    #[cfg(debug_assertions)]
    if let Some(seed) = seed {
        restored.seed(seed);
    }
    [setup, check, call(&mut restored, "check")]
}

const SYMBOL_KEYS: &str = "const kept = Symbol('kept');
let held = null;
let lone = null;
let frozen = null;
const name = k => typeof k === 'symbol' ? k.toString() : k;
const keys = o => Reflect.ownKeys(o).map(name).join(',');
function describe(o) {
    return [keys(o), Object.keys(o).join(','), JSON.stringify(o),
        Object.getOwnPropertySymbols(o).map(name).join(','),
        Reflect.ownKeys(o).map(k => String(o[k])).join(',')].join(' ');
}
export function setup() {
    const o = {};
    o.b = 1;
    o[kept] = 2;
    o[2] = 3;
    o.a = 4;
    o[Symbol.iterator] = 5;
    o[0] = 6;
    held = o;
    lone = {x: 1};
    lone[Symbol('only in a shape')] = 7;
    frozen = {v: 1, [kept]: 2};
    Object.defineProperty(frozen, Symbol.toStringTag, {value: 'Tagged', enumerable: false});
    Object.freeze(frozen);
    return describe(o) + ' ' + describe(lone);
}
export function check() {
    let junk = null;
    for (let i = 0; i < 60000; i++) junk = {i, s: Symbol('t' + (i & 7))};
    const late = Symbol('late');
    const out = [describe(held), describe(lone), String(lone[late]),
        Object.getOwnPropertySymbols(lone)[0].toString()];
    const copy = {};
    copy[kept] = 9;
    copy.z = 8;
    out.push(describe(copy), String(held[kept] === 2 && Object.getOwnPropertySymbols(held)[0] === kept));
    delete copy[kept];
    out.push(describe(copy));
    copy[kept] = 10;
    out.push(describe(copy));
    Object.defineProperty(copy, late, {value: 11, enumerable: false, configurable: true});
    const assigned = Object.assign({}, copy);
    out.push(describe(assigned), JSON.stringify(Object.getOwnPropertyDescriptor(copy, late)));
    let threw = false;
    try { frozen[kept] = 3; } catch (e) { threw = e instanceof TypeError; }
    out.push(String(threw), String(Object.isFrozen(frozen)), String(frozen[kept]),
        Object.prototype.toString.call(frozen), describe(frozen));
    const twin = {};
    twin[kept] = 1;
    twin.q = 2;
    const sealed = Object.seal({[kept]: 1, r: 2});
    let refused = false;
    try { delete sealed[kept]; } catch (e) { refused = e instanceof TypeError; }
    out.push(String(refused), describe(sealed), describe({...held}));
    return out.join(' | ');
}";

/// An object with symbol keys lists, defines, deletes, freezes, copies and
/// survives a collection and an image exactly as the dictionary it was
/// before: integer keys, then strings, then symbols, each in creation order.
#[test]
fn symbol_keyed_objects_behave_as_dictionaries_did() {
    let direct = answers(SYMBOL_KEYS, None);
    eprintln!("{direct:#?}");
    assert_eq!(
        direct[0],
        "0,2,b,a,Symbol(kept),Symbol(iterator) 0,2,b,a {\"0\":6,\"2\":3,\"b\":1,\"a\":4} \
         Symbol(kept),Symbol(iterator) 6,3,1,4,2,5 x,Symbol(only in a shape) x {\"x\":1} \
         Symbol(only in a shape) 1,7"
    );
    assert_eq!(
        direct[1], direct[2],
        "the restored realm answers as the live one"
    );
    assert!(direct[1].contains("| undefined | Symbol(only in a shape) |"));
    #[cfg(debug_assertions)]
    assert_eq!(direct, answers(SYMBOL_KEYS, Some(Seed::SymbolDictionary)));
}

const INSTANCES: &str = "class Base {}
class Leaf extends Base {}
class Even { static [Symbol.hasInstance](n) { return n % 2 === 0; } }
function Plain() {}
const bound = Base.bind(null);
const outcome = f => { try { return String(f()); } catch (e) { return e.name; } };
let held = null;
export function setup() {
    held = new Leaf();
    return check();
}
export function check() {
    const plain = new Plain();
    Plain.prototype = {};
    const tests = [
        () => held instanceof Base, () => held instanceof Leaf, () => held instanceof Object,
        () => 4 instanceof Even, () => 3 instanceof Even, () => 1 instanceof Base,
        () => held instanceof bound, () => plain instanceof Plain, () => new Plain() instanceof Plain,
        () => held instanceof {}, () => held instanceof (() => 1),
        () => { const f = function () {}; f.prototype = 1; return held instanceof f; },
        () => held instanceof new Proxy(Base, {}),
        () => Object.create(Leaf.prototype) instanceof Base,
        () => Function.prototype[Symbol.hasInstance].call(Base, held),
    ];
    return tests.map(outcome).join(',');
}";

/// `instanceof` answers as the call of the realm's `@@hasInstance` did: a
/// class's own handler, primitives, bound functions, a replaced `prototype`,
/// non-callable and non-object targets, proxies and the method called directly.
#[test]
fn instanceof_answers_as_the_ordinary_handler_call_did() {
    let direct = answers(INSTANCES, None);
    eprintln!("{direct:#?}");
    assert_eq!(
        direct[0],
        "true,true,true,true,false,false,true,false,true,TypeError,TypeError,TypeError,true,true,true"
    );
    assert_eq!(direct[1], direct[2]);
    #[cfg(debug_assertions)]
    assert_eq!(direct, answers(INSTANCES, Some(Seed::InstanceOfCall)));
}

const ABSENT: &str = "class Base {}
const proto = {};
let held = null;
let child = null;
function read(o) { return String(o.late); }
export function setup() {
    held = new Base();
    child = Object.create(proto);
    return check();
}
export function check() {
    Object.setPrototypeOf(child, proto);
    const out = [];
    for (let round = 0; round < 3; round++) out.push(read(held), read(child));
    proto.late = 'proto';
    out.push(read(child));
    delete proto.late;
    out.push(read(child));
    Object.defineProperty(proto, 'late', {get() { return 'getter'; }, configurable: true});
    out.push(read(child));
    delete proto.late;
    out.push(read(child));
    Object.prototype.late = 'root';
    out.push(read(held), read(child));
    delete Object.prototype.late;
    out.push(read(held), read(child));
    Base.prototype.late = 'class';
    out.push(read(held));
    delete Base.prototype.late;
    out.push(read(held));
    held.late = 'own';
    out.push(read(held));
    delete held.late;
    out.push(read(held));
    Object.setPrototypeOf(child, {late: 'swapped'});
    out.push(read(child));
    Object.setPrototypeOf(child, new Proxy({}, {get: () => 'trapped'}));
    out.push(read(child));
    return out.join(',');
}";

/// A remembered absence answers as the walk did after a property is added
/// to the object, to a prototype or to `Object.prototype`, defined as a
/// getter, deleted again, and after the prototype is swapped or is a proxy;
/// and a read spends the same fuel whether its site remembers or walks.
#[test]
fn a_remembered_absence_answers_and_spends_as_the_walk() {
    let direct = answers(ABSENT, None);
    eprintln!("{direct:#?}");
    let expected = "undefined,undefined,undefined,undefined,undefined,undefined,proto,undefined,\
         getter,undefined,root,root,undefined,undefined,class,undefined,own,undefined,swapped,trapped";
    assert_eq!(direct[0], expected);
    assert_eq!(direct[1], expected);
    assert_eq!(direct[2], expected);
    #[cfg(debug_assertions)]
    {
        assert_eq!(direct, answers(ABSENT, Some(Seed::AbsentWalk)));
        let spent = |seed| {
            let mut live = realm(ABSENT, seed);
            call(&mut live, "setup");
            call(&mut live, "check");
            live.fuel_spent()
        };
        assert_eq!(spent(None), spent(Some(Seed::AbsentWalk)));
    }
}
