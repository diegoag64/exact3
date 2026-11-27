#![forbid(unsafe_code)]
//! A realm holding every kind of value, unboxed and boxed, in every container,
//! encodes, restores and forks to the same bytes and the same answers.
use exact_js_compile::compile_artifact;
use exact_js_syntax::{parse, Mode};
use exact_js_typed_arrays::TypedArrays;
use exact_js_value::Shape;
use exact_js_vm::{verify_with_units, Realm};
use exact_js_vm_api::*;
use exact_plan::Value;

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected host operation")
    }

    fn call_sync(&mut self, op: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host operation {op}")
    }
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Undefined,
    Null,
    Boolean,
    Number,
    NegativeZero,
    String,
    LongString,
    Symbol,
    BigInt,
    Object,
    Array,
    Function,
    Arrow,
    Class,
    Bound,
    Date,
    RegExp,
    Map,
    Set,
    WeakMap,
    WeakSet,
    Promise,
    Proxy,
    TypedArray,
    ArrayBuffer,
    Generator,
    Error,
    Arguments,
    ArrayIterator,
    MapIterator,
    StringIterator,
}

const KINDS: [Kind; Kind::StringIterator as usize + 1] = [
    Kind::Undefined,
    Kind::Null,
    Kind::Boolean,
    Kind::Number,
    Kind::NegativeZero,
    Kind::String,
    Kind::LongString,
    Kind::Symbol,
    Kind::BigInt,
    Kind::Object,
    Kind::Array,
    Kind::Function,
    Kind::Arrow,
    Kind::Class,
    Kind::Bound,
    Kind::Date,
    Kind::RegExp,
    Kind::Map,
    Kind::Set,
    Kind::WeakMap,
    Kind::WeakSet,
    Kind::Promise,
    Kind::Proxy,
    Kind::TypedArray,
    Kind::ArrayBuffer,
    Kind::Generator,
    Kind::Error,
    Kind::Arguments,
    Kind::ArrayIterator,
    Kind::MapIterator,
    Kind::StringIterator,
];

impl Kind {
    /// An expression making a fresh value of this kind, and whether `Object(v)` boxes it.
    fn row(self) -> (&'static str, bool) {
        match self {
            Kind::Undefined => ("undefined", false),
            Kind::Null => ("null", false),
            Kind::Boolean => ("true", true),
            Kind::Number => ("4.5", true),
            Kind::NegativeZero => ("-0", true),
            Kind::String => ("'text'", true),
            Kind::LongString => ("'\\u00e9'.repeat(300)", true),
            Kind::Symbol => ("Symbol('held')", true),
            Kind::BigInt => ("12345678901234567890123n", true),
            Kind::Object => ("({a: 1, b: [2]})", false),
            Kind::Array => ("[1, , 'x']", false),
            Kind::Function => ("(function named(a, b) { return a })", false),
            Kind::Arrow => ("((x) => x + 1)", false),
            Kind::Class => (
                "(class Base { #p = 1; static s = 2; get p() { return this.#p } })",
                false,
            ),
            Kind::Bound => (
                "(function (a) { return this.k + a }).bind({k: 1}, 2)",
                false,
            ),
            Kind::Date => ("new Date(86400000)", false),
            Kind::RegExp => ("/a(b)+/gi", false),
            Kind::Map => ("new Map([[1, 'one'], ['k', {}]])", false),
            Kind::Set => ("new Set([1, 'two'])", false),
            Kind::WeakMap => ("new WeakMap()", false),
            Kind::WeakSet => ("new WeakSet()", false),
            Kind::Promise => ("Promise.resolve(7)", false),
            Kind::Proxy => (
                "new Proxy({t: 1}, {get(t, k) { return k === 't' ? 2 : t[k] }})",
                false,
            ),
            Kind::TypedArray => ("new Uint8Array([1, 2, 3])", false),
            Kind::ArrayBuffer => ("new ArrayBuffer(8)", false),
            Kind::Generator => ("(function* () { yield 1; yield 2 })()", false),
            Kind::Error => ("new TypeError('bad')", false),
            Kind::Arguments => ("(function () { return arguments })(1, 2)", false),
            Kind::ArrayIterator => ("[5, 6].entries()", false),
            Kind::MapIterator => ("new Map([[1, 2]]).keys()", false),
            Kind::StringIterator => ("'ab'[Symbol.iterator]()", false),
        }
    }
}

/// Each container stores the value `v` and reads it back through `read()`.
const CONTAINERS: &[(&str, &str, &str)] = &[
    ("global", "g = v", "g"),
    ("array element", "box.push(v)", "box[box.length - 1]"),
    ("object property", "o.p = v", "o.p"),
    ("map value", "m.set('k', v)", "m.get('k')"),
    ("map key", "m.set(v, 1)", "[...m.keys()][0]"),
    ("set element", "s.add(v)", "[...s][0]"),
    (
        "closure",
        "c = (() => { const x = v; return () => x })()",
        "c()",
    ),
    ("class static field", "c = class { static f = v }", "c.f"),
    (
        "private field",
        "c = new (class { #f = v; get f() { return this.#f } })()",
        "c.f",
    ),
    (
        "promise result",
        "Promise.resolve().then(() => { r = v })",
        "r",
    ),
    (
        "suspended generator",
        "c = (function* () { const x = v; yield; yield x })(); c.next()",
        "c.next().value",
    ),
];

fn describe() -> &'static str {
    "function describe(x) {
        const t = typeof x;
        if (x === null || t !== 'object' && t !== 'function') {
            if (t === 'symbol') return 'symbol:' + x.description;
            if (t === 'number' && Object.is(x, -0)) return 'number:-0';
            return t + ':' + String(x).length + ':' + String(x).slice(0, 12);
        }
        const tag = Object.prototype.toString.call(x);
        const keys = Reflect.ownKeys(x).length;
        let primitive = '';
        try { primitive = String(x.valueOf()).slice(0, 12) } catch (e) { primitive = 'throws' }
        return t + ':' + tag + ':' + keys + ':' + primitive;
    }"
}

fn module(boxed: bool) -> String {
    let mut stores = String::new();
    let mut reads = String::new();
    for (kind_index, kind) in KINDS.iter().enumerate() {
        let (make, boxable) = kind.row();
        if boxed && !boxable {
            continue;
        }
        let make = if boxed {
            format!("Object({make})")
        } else {
            make.to_owned()
        };
        for (container_index, (_, store, read)) in CONTAINERS.iter().enumerate() {
            let slot = kind_index * 100 + container_index;
            stores += &format!(
                "{{ let g, box = [], o = {{}}, m = new Map(), s = new Set(), c, r; const v = {make}; {store}; \
                 held[{slot}] = () => {read}; }}\n"
            );
            reads += &format!("out.push({slot} + '=' + describe(held[{slot}]()));\n");
        }
    }
    format!(
        "{describe}
         const held = [];
         export function store() {{ {stores} }}
         export function read() {{ const out = []; {reads} return out.join('\\n') }}",
        describe = describe()
    )
}

fn realm(source: &str) -> Realm {
    let m = parse(source, Mode::Module, &Default::default()).unwrap();
    let artifact = compile_artifact(&m).unwrap();
    let program = verify_with_units(&artifact.encode(), artifact.required_units).unwrap();
    let mut realm = Realm::with_builtins(Limits::default(), Default::default(), &TypedArrays)
        .with_regexp(&exact_js_regexp::RegExp)
        .with_bigint_provider(&exact_js_bigint::BigInts);
    realm.load(program).unwrap();
    realm
}

fn read(realm: &mut Realm) -> String {
    match realm.start_call("read", &[], &[], &Shape::String, &mut Local) {
        CallOutcome::Settled(Ok(Value::Unit)) => String::new(),
        CallOutcome::Settled(Ok(value)) => value.text().to_owned(),
        other => panic!("read answered {other:?}"),
    }
}

fn round_trip(boxed: bool) -> usize {
    let mut live = realm(&module(boxed));
    let before = live.fuel_spent();
    assert_eq!(
        live.start_call("store", &[], &[], &Shape::Unit, &mut Local),
        CallOutcome::Settled(Ok(Value::Unit))
    );
    println!("store spent {}", live.fuel_spent() - before);
    // Settle the jobs the stores queued before the image is taken.
    read(&mut live);
    let snapshot = live.snapshot().unwrap();
    let encoded = Realm::encode_snapshot(&snapshot);
    let mut forked = Realm::fork(&snapshot).unwrap();
    let mut restored = live
        .restore_in_session(&encoded, Limits::default(), None)
        .unwrap_or_else(|e| panic!("restore refused what it encoded: {e:?}"));
    let mut expected = None;
    let images: Vec<_> = [&mut live, &mut forked, &mut restored]
        .into_iter()
        .map(|branch| {
            let answer = read(branch);
            assert_eq!(&answer, expected.get_or_insert_with(|| answer.clone()));
            (
                branch.fuel_spent(),
                branch.charged_bytes(),
                Realm::encode_snapshot(&branch.snapshot().unwrap()).bytes,
            )
        })
        .collect();
    assert_eq!(images[0], images[1], "fork differs");
    assert_eq!(images[0], images[2], "restore differs");
    expected.unwrap_or_default().lines().count()
}

#[test]
fn every_value_kind_in_every_container_restores_and_forks_alike() {
    for (index, kind) in KINDS.iter().enumerate() {
        assert_eq!(*kind as usize, index);
    }
    let unboxed = round_trip(false);
    let boxed = round_trip(true);
    let boxable = KINDS.iter().filter(|k| k.row().1).count();
    assert_eq!(unboxed, KINDS.len() * CONTAINERS.len());
    assert_eq!(boxed, boxable * CONTAINERS.len());
}
