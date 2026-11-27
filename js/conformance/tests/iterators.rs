#![forbid(unsafe_code)]
//! Every built-in iterator kind, fresh, partly consumed and exhausted, through
//! every consumer of the iteration protocol. Each consumer's answer is compared
//! with the same consumer over a plain iterable that yields what repeated
//! `next()` calls on an identically prepared iterator yield (ECMA-262 §7.4).
use exact_js_compile::compile;
use exact_js_syntax::{parse, Mode};
use exact_js_typed_arrays::TypedArrays;
use exact_js_value::Shape;
use exact_js_vm::Realm;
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
    ArrayDefault,
    ArrayValues,
    ArrayKeys,
    ArrayEntries,
    MapDefault,
    MapKeys,
    MapValues,
    MapEntries,
    SetDefault,
    SetValues,
    SetEntries,
    String,
    TypedValues,
    TypedKeys,
    TypedEntries,
    RegExpMatches,
    Generator,
    Arguments,
}

const KINDS: [Kind; Kind::Arguments as usize + 1] = [
    Kind::ArrayDefault,
    Kind::ArrayValues,
    Kind::ArrayKeys,
    Kind::ArrayEntries,
    Kind::MapDefault,
    Kind::MapKeys,
    Kind::MapValues,
    Kind::MapEntries,
    Kind::SetDefault,
    Kind::SetValues,
    Kind::SetEntries,
    Kind::String,
    Kind::TypedValues,
    Kind::TypedKeys,
    Kind::TypedEntries,
    Kind::RegExpMatches,
    Kind::Generator,
    Kind::Arguments,
];

impl Kind {
    /// The expression that makes a fresh iterator, and what the protocol yields from it.
    fn row(self) -> (&'static str, &'static str) {
        match self {
            Kind::ArrayDefault => ("[10,20,30][Symbol.iterator]()", "[10,20,30]"),
            Kind::ArrayValues => ("[10,20,30].values()", "[10,20,30]"),
            Kind::ArrayKeys => ("[10,20,30].keys()", "[0,1,2]"),
            Kind::ArrayEntries => ("[10,20,30].entries()", "[[0,10],[1,20],[2,30]]"),
            Kind::MapDefault => (
                "new Map([[1,'a'],[2,'b'],[3,'c']])[Symbol.iterator]()",
                "[[1,\"a\"],[2,\"b\"],[3,\"c\"]]",
            ),
            Kind::MapKeys => ("new Map([[1,'a'],[2,'b'],[3,'c']]).keys()", "[1,2,3]"),
            Kind::MapValues => (
                "new Map([[1,'a'],[2,'b'],[3,'c']]).values()",
                "[\"a\",\"b\",\"c\"]",
            ),
            Kind::MapEntries => (
                "new Map([[1,'a'],[2,'b'],[3,'c']]).entries()",
                "[[1,\"a\"],[2,\"b\"],[3,\"c\"]]",
            ),
            Kind::SetDefault => ("new Set([4,5,6])[Symbol.iterator]()", "[4,5,6]"),
            Kind::SetValues => ("new Set([4,5,6]).values()", "[4,5,6]"),
            Kind::SetEntries => ("new Set([4,5,6]).entries()", "[[4,4],[5,5],[6,6]]"),
            Kind::String => (
                "'ab\\u{1F600}'[Symbol.iterator]()",
                "[\"a\",\"b\",\"\u{1F600}\"]",
            ),
            Kind::TypedValues => ("new Uint8Array([7,8,9]).values()", "[7,8,9]"),
            Kind::TypedKeys => ("new Uint8Array([7,8,9]).keys()", "[0,1,2]"),
            Kind::TypedEntries => ("new Uint8Array([7,8,9]).entries()", "[[0,7],[1,8],[2,9]]"),
            Kind::RegExpMatches => ("'a1b2c3'.matchAll(/[0-9]/g)", "[[\"1\"],[\"2\"],[\"3\"]]"),
            Kind::Generator => ("(function*(){ yield 1; yield 2; yield 3 })()", "[1,2,3]"),
            Kind::Arguments => (
                "(function(){ return arguments })(1,2,3)[Symbol.iterator]()",
                "[1,2,3]",
            ),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Consumer {
    SpreadArray,
    SpreadCall,
    SpreadNew,
    ForOf,
    DestructureRest,
    DestructureElements,
    DelegateYield,
    ArrayFrom,
    SetConstructor,
    MapConstructor,
    TypedArrayConstructor,
    PromiseAll,
    PromiseAllSettled,
    PromiseAny,
    PromiseRace,
}

const CONSUMERS: [Consumer; Consumer::PromiseRace as usize + 1] = [
    Consumer::SpreadArray,
    Consumer::SpreadCall,
    Consumer::SpreadNew,
    Consumer::ForOf,
    Consumer::DestructureRest,
    Consumer::DestructureElements,
    Consumer::DelegateYield,
    Consumer::ArrayFrom,
    Consumer::SetConstructor,
    Consumer::MapConstructor,
    Consumer::TypedArrayConstructor,
    Consumer::PromiseAll,
    Consumer::PromiseAllSettled,
    Consumer::PromiseAny,
    Consumer::PromiseRace,
];

impl Consumer {
    /// A function of the iterable `it`; an asynchronous consumer returns a promise.
    fn body(self) -> (&'static str, bool) {
        match self {
            Consumer::SpreadArray => ("it => [...it]", false),
            Consumer::SpreadCall => ("it => ((...a) => a)(...it)", false),
            Consumer::SpreadNew => ("it => new (class { constructor(...a) { this.a = a } })(...it).a", false),
            Consumer::ForOf => ("it => { const o = []; for (const v of it) o.push(v); return o }", false),
            Consumer::DestructureRest => ("it => { const [...r] = it; return r }", false),
            Consumer::DestructureElements => ("it => { const [a, b, c, d] = it; return [a, b, c, d] }", false),
            Consumer::DelegateYield => ("it => { const o = []; for (const v of (function*(){ yield* it })()) o.push(v); return o }", false),
            Consumer::ArrayFrom => ("it => Array.from(it)", false),
            Consumer::SetConstructor => ("it => { const o = []; new Set(it).forEach(v => o.push(v)); return o }", false),
            Consumer::MapConstructor => ("it => { const o = []; new Map(it).forEach((v, k) => o.push([k, v])); return o }", false),
            Consumer::TypedArrayConstructor => ("it => Array.from(new Uint8Array(it))", false),
            Consumer::PromiseAll => ("it => Promise.all(it)", true),
            Consumer::PromiseAllSettled => ("it => Promise.allSettled(it).then(r => r.map(e => e.value))", true),
            Consumer::PromiseAny => ("it => Promise.any(it)", true),
            Consumer::PromiseRace => ("it => Promise.race(it)", true),
        }
    }
}

const STATES: usize = 3;

fn module(kind: Kind) -> String {
    let (source, expected) = kind.row();
    let mut sync = String::new();
    let mut asynchronous = String::new();
    for consumer in CONSUMERS {
        let (body, is_async) = consumer.body();
        let list = if is_async {
            &mut asynchronous
        } else {
            &mut sync
        };
        list.push_str(&format!("[{:?}, {body}],\n", format!("{consumer:?}")));
    }
    format!(
        r#"
function ser(v) {{
    if (v === undefined) return 'u';
    if (typeof v === 'string') return JSON.stringify(v);
    if (typeof v !== 'object' || v === null) return String(v);
    let s = '[';
    for (let i = 0; i < v.length; i++) s += (i ? ',' : '') + ser(v[i]);
    return s + ']';
}}
function attempt(f) {{
    try {{ return ser(f()) }} catch (e) {{ return 'throw:' + (e && e.name) }}
}}
function make() {{ return {source} }}
function prepare(state) {{
    const it = make();
    if (state >= 1) it.next();
    if (state === 2) {{ while (!it.next().done) {{}} it.next() }}
    return it;
}}
function protocol(state) {{
    const it = prepare(state), out = [];
    for (;;) {{ const r = it.next(); if (r.done) break; out.push(r.value) }}
    return out;
}}
function plain(list) {{
    return {{ [Symbol.iterator]() {{
        let i = 0;
        return {{ next() {{ return i < list.length ? {{ value: list[i++], done: false }} : {{ value: undefined, done: true }} }} }};
    }} }};
}}
const consumers = [{sync}];
const asynchronous = [{asynchronous}];
const mismatches = [];
const settled = {{}};
function settle(key, f) {{
    let p;
    try {{ p = f() }} catch (e) {{ settled[key] = 'throw:' + (e && e.name); return }}
    p.then(v => {{ settled[key] = ser(v) }}, e => {{ settled[key] = 'reject:' + ser(e && e.errors ? e.errors : e) }});
}}
export function main() {{
    const fresh = ser(protocol(0));
    if (fresh !== {expected:?}) mismatches.push('next(): ' + fresh);
    let compared = 0;
    for (let s = 0; s < {STATES}; s++) {{
        const list = protocol(s);
        for (const [name, consume] of consumers) {{
            const got = attempt(() => consume(prepare(s)));
            const want = attempt(() => consume(plain(list)));
            if (got !== want) mismatches.push(s + ' ' + name + ': got ' + got + ', want ' + want);
            compared++;
        }}
        for (const [name, consume] of asynchronous) {{
            settle(s + ' ' + name + ' got', () => consume(prepare(s)));
            settle(s + ' ' + name + ' want', () => consume(plain(list)));
            compared++;
        }}
    }}
    return compared;
}}
export function report() {{
    for (let s = 0; s < {STATES}; s++) {{
        for (const [name] of asynchronous) {{
            const got = settled[s + ' ' + name + ' got'], want = settled[s + ' ' + name + ' want'];
            if (got !== want) mismatches.push(s + ' ' + name + ': got ' + got + ', want ' + want);
        }}
    }}
    return mismatches.join('\n');
}}
"#
    )
}

fn realm(source: &str) -> Result<Realm, String> {
    let m = parse(source, Mode::Module, &Default::default()).map_err(|e| format!("{e:?}"))?;
    let (artifact, program) = compile::<Realm>(&m).map_err(|e| format!("{e:?}"))?;
    let mut realm = if artifact.required_units & BuiltinUnit::TypedArrays as u32 != 0 {
        Realm::with_builtins(Limits::default(), Default::default(), &TypedArrays)
    } else {
        Realm::new(Limits::default(), Default::default())
    };
    if artifact.required_units & BuiltinUnit::RegExp as u32 != 0 {
        realm = realm.with_regexp(&exact_js_regexp::RegExp);
    }
    realm.load(program).map_err(|e| format!("{e:?}"))?;
    Ok(realm)
}

/// Runs one kind's row; returns the number of compared cases and every mismatch.
fn run(kind: Kind) -> Result<(usize, String), String> {
    let mut realm = realm(&module(kind))?;
    let compared = match realm.start_call("main", &[], &[], &Shape::Number, &mut Local) {
        CallOutcome::Settled(Ok(Value::Number(n))) => n as usize,
        other => return Err(format!("{kind:?}: main answered {other:?}")),
    };
    match realm.start_call("report", &[], &[], &Shape::String, &mut Local) {
        CallOutcome::Settled(Ok(value)) => Ok((compared, value.text().to_owned())),
        other => Err(format!("{kind:?}: report answered {other:?}")),
    }
}

#[test]
fn every_iterator_kind_meets_every_consumer_in_every_state() {
    for (index, kind) in KINDS.iter().enumerate() {
        assert_eq!(
            *kind as usize, index,
            "the kind table is in declaration order"
        );
    }
    for (index, consumer) in CONSUMERS.iter().enumerate() {
        assert_eq!(*consumer as usize, index);
    }
    let mut failures = Vec::new();
    let mut compared = 0;
    for kind in KINDS {
        match run(kind) {
            Ok((count, mismatches)) => {
                compared += count;
                for line in mismatches.lines() {
                    failures.push(format!("{kind:?} {line}"));
                }
            }
            Err(error) => failures.push(error),
        }
    }
    println!("compared {compared} cases");
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert_eq!(compared, KINDS.len() * CONSUMERS.len() * STATES);
}

#[test]
fn seeded_an_iterator_whose_consumer_path_skips_a_value_is_refused() {
    // The defect this matrix guards: a consumer reaching the iterator by another
    // path than `next()`. The seed makes `[Symbol.iterator]` skip one value.
    let anchor = "function make() { return [10,20,30].values() }";
    let clean = module(Kind::ArrayValues);
    assert_eq!(
        clean.matches(anchor).count(),
        1,
        "the seed's anchor matches once"
    );
    let source = clean.replace(
        anchor,
        "function make() { const it = [10,20,30].values(); \
         it[Symbol.iterator] = () => { it.next(); return it }; return it }",
    );
    let mut realm = realm(&source).unwrap();
    let _ = realm.start_call("main", &[], &[], &Shape::Number, &mut Local);
    let CallOutcome::Settled(Ok(report)) =
        realm.start_call("report", &[], &[], &Shape::String, &mut Local)
    else {
        panic!("report did not settle")
    };
    let report = report.text().to_owned();
    for line in [
        "0 SpreadArray: got [20,30], want [10,20,30]",
        "1 ForOf: got [30], want [20,30]",
    ] {
        assert!(report.contains(line), "{line} missing from:\n{report}");
    }
}

#[test]
fn seeded_a_proxy_iterates_before_any_intrinsic_names_its_iterator_symbol() {
    use exact_js_conformance::{Case, Expect};
    for body in [
        "const g = Object.groupBy(new Proxy([1, 2, 3], {}), x => 'k' + (x % 2)); return g.k1.length === 2 && g.k0[0] === 2",
        "let seen = []; const p = new Proxy([4], {get(t, k, r) { seen.push(typeof k); return Reflect.get(t, k, r); }}); const g = Object.groupBy(p, x => 'k'); return g.k[0] === 4 && seen[0] === 'symbol'",
        "let threw = false; try { Object.groupBy({}, x => x); } catch (e) { threw = e instanceof TypeError; } return threw",
    ] {
        assert_eq!(Case { body, expect: Expect::Truth }.run(), Ok(()), "{body}");
    }
}
