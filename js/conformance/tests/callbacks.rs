#![forbid(unsafe_code)]
//! Every built-in that calls back into script, with each callback returning a
//! fresh object and each receiver reached through a getter and through a proxy.
//! Under `EXACT_JS_GC_STRESS=1` the realm collects before every allocation, so a
//! value a built-in holds only in a native local across the callback is freed
//! and the program's answer is wrong.
use exact_js_conformance::{Case, Expect};

/// How the receiver of a row is reached.
#[derive(Clone, Copy, Debug)]
enum Receiver {
    /// A plain array whose elements are fresh objects.
    Plain,
    /// An array-like whose elements are produced by getters that allocate.
    Getter,
    /// A proxy over an array whose `get` trap returns fresh objects.
    Proxy,
}

const RECEIVERS: [Receiver; Receiver::Proxy as usize + 1] =
    [Receiver::Plain, Receiver::Getter, Receiver::Proxy];

impl Receiver {
    /// Declares `R`, holding the boxed values 1, 2 and 3 as `{v: n}` objects.
    fn prelude(self) -> &'static str {
        match self {
            Receiver::Plain => "const R = [{v: 1}, {v: 2}, {v: 3}];",
            Receiver::Getter => {
                "const R = {length: 3};
                 for (let i = 0; i < 3; i++)
                     Object.defineProperty(R, i, {get() { return {v: i + 1, pad: [i]} }, enumerable: true});"
            }
            Receiver::Proxy => {
                "const R = new Proxy([1, 2, 3], {get(t, k, r) {
                     const v = Reflect.get(t, k, r);
                     return typeof v === 'number' && k !== 'length' ? {v, pad: [v]} : v;
                 }});"
            }
        }
    }
}

/// One built-in that calls back into script: its name and a body over `R` that
/// returns true when every value survived.
const ROWS: &[(&str, &str)] = &[
    ("Array.prototype.map", "const o = Array.prototype.map.call(R, x => ({w: x.v * 2})); return o[0].w + o[1].w + o[2].w === 12"),
    ("Array.prototype.filter", "const o = Array.prototype.filter.call(R, x => x.v > 1 && {}); return o.length === 2 && o[1].v === 3"),
    ("Array.prototype.forEach", "let s = 0; Array.prototype.forEach.call(R, x => { s += x.v; return {} }); return s === 6"),
    ("Array.prototype.reduce", "return Array.prototype.reduce.call(R, (a, x) => ({v: a.v + x.v}), {v: 0}).v === 6"),
    ("Array.prototype.reduce without seed", "return Array.prototype.reduce.call(R, (a, x) => ({v: a.v + x.v})).v === 6"),
    ("Array.prototype.reduceRight", "return Array.prototype.reduceRight.call(R, (a, x) => ({v: a.v * 10 + x.v}), {v: 0}).v === 321"),
    ("Array.prototype.find", "return Array.prototype.find.call(R, x => x.v === 2 && {}).v === 2"),
    ("Array.prototype.findIndex", "return Array.prototype.findIndex.call(R, x => x.v === 3 && {}) === 2"),
    ("Array.prototype.findLast", "return Array.prototype.findLast.call(R, x => x.v < 3 && {}).v === 2"),
    ("Array.prototype.findLastIndex", "return Array.prototype.findLastIndex.call(R, x => x.v === 1 && {}) === 0"),
    ("Array.prototype.some", "return Array.prototype.some.call(R, x => x.v === 3 && {})"),
    ("Array.prototype.every", "return Array.prototype.every.call(R, x => x.v > 0 && {})"),
    ("Array.prototype.sort", "const a = Array.from(R).reverse(); a.sort((x, y) => { const t = {d: x.v - y.v}; return t.d }); return a[0].v === 1 && a[2].v === 3"),
    ("Array.prototype.toSorted", "const o = Array.prototype.toSorted.call(R, (x, y) => ({d: y.v - x.v}).d); return o[0].v === 3 && o[2].v === 1"),
    ("Array.from with a map function", "const o = Array.from(R, x => ({w: x.v + 1})); return o[2].w === 4"),
    ("Array.prototype.join", "const a = Array.from(R, x => ({toString() { return String(x.v) + {}.constructor.name[0] }})); return a.join('-') === '1O-2O-3O'"),
    ("Map.prototype.forEach", "const m = new Map(Array.from(R, x => [x.v, x])); let s = 0; m.forEach((x, k) => { s += x.v + k; return {} }); return s === 12"),
    ("Set.prototype.forEach", "const t = new Set(Array.from(R)); let s = 0; t.forEach(x => { s += x.v; return {} }); return s === 6"),
    ("Object.entries", "const e = Object.entries(R); return e.length >= 3 && e[0][1].v === 1 && e[2][1].v === 3"),
    ("Object.values", "const e = Object.values(R); return e[0].v + e[1].v + e[2].v === 6"),
    ("Object.assign", "const o = Object.assign({}, R); return o[0].v + o[1].v + o[2].v === 6"),
    ("object spread", "const o = {...R}; return o[0].v + o[2].v === 4"),
    ("Object.fromEntries", "const o = Object.fromEntries(Array.from(R, x => ['k' + x.v, {w: x.v}])); return o.k3.w === 3"),
    ("JSON.stringify with a replacer", "return JSON.stringify(Array.from(R), (k, v) => typeof v === 'object' && v && 'v' in v ? {w: v.v} : v) === '[{\"w\":1},{\"w\":2},{\"w\":3}]'"),
    ("JSON.stringify with toJSON", "return JSON.stringify(Array.from(R, x => ({toJSON() { return {w: x.v} }}))) === '[{\"w\":1},{\"w\":2},{\"w\":3}]'"),
    ("JSON.parse with a reviver", "const o = JSON.parse('[1,2,3]', (k, v) => typeof v === 'number' ? {w: Array.from(R)[v - 1].v} : v); return o[2].w === 3"),
    ("Function.prototype.call", "function f(a, b) { return {s: this.v + a.v + b.v} } return f.call(R[0], R[1], R[2]).s === 6"),
    ("Function.prototype.apply", "function f(a, b, c) { return {s: a.v + b.v + c.v} } return f.apply(null, R).s === 6"),
    ("Function.prototype.bind", "function f(a, b, c) { return {s: a.v + b.v + c.v} } return f.bind(null, R[0])(R[1], R[2]).s === 6"),
    ("Reflect.apply", "return Reflect.apply((a, b, c) => ({s: a.v + b.v + c.v}), null, R).s === 6"),
    ("Reflect.construct", "function F(a, b, c) { this.s = a.v + b.v + c.v; this.pad = {} } return Reflect.construct(F, R).s === 6"),
    ("spread call", "return ((a, b, c) => ({s: a.v + b.v + c.v}))(...Array.from(R)).s === 6"),
    ("a proxy apply trap", "const p = new Proxy(function () {}, {apply(t, th, a) { const o = {n: a.length}; return {s: a[0].v + a[1].v + a[2].v + o.n} }}); return p(R[0], R[1], R[2]).s === 9"),
    ("a proxy construct trap", "const p = new Proxy(function () {}, {construct(t, a) { const o = {}; o.s = a[0].v + a[1].v + a[2].v; return o }}); return new p(R[0], R[1], R[2]).s === 6"),
    ("a proxy ownKeys and get", "const p = new Proxy({}, {ownKeys() { return ['a', 'b'] }, getOwnPropertyDescriptor() { return {value: {}, enumerable: true, configurable: true} }, get(t, k) { return {k} }}); const o = Object.entries(p); return o.length === 2 && o[1][1].k === 'b'"),
    ("a getter on a prototype", "const proto = {get g() { return {v: R[1].v} }}; const o = Object.create(proto); return o.g.v === 2"),
    ("a setter", "let seen; const o = {set s(x) { seen = {v: x.v} }}; o.s = R[2]; return seen.v === 3"),
    ("Symbol.toPrimitive", "const o = {[Symbol.toPrimitive]() { return String(R[0].v) + ({}).constructor.name }}; return `${o}` === '1Object'"),
    ("valueOf in arithmetic", "const o = {valueOf() { return R[1].v + R[2].v }}; return o * 2 === 10"),
    ("Symbol.iterator", "const it = {[Symbol.iterator]() { let i = 0; return {next() { return i < 3 ? {value: {v: R[i++].v}, done: false} : {done: true} }} }}; let s = 0; for (const x of it) s += x.v; return s === 6"),
    ("a generator", "function* g() { for (let i = 0; i < 3; i++) yield {v: R[i].v} } let s = 0; for (const x of g()) s += x.v; return s === 6"),
    ("Promise.prototype.then", "let s = 0; Promise.resolve(R[0]).then(x => ({v: x.v + R[1].v})).then(x => { s = x.v }); return true"),
    ("a class field initializer", "class C { f = {v: R[2].v}; g = [{}, {}] } return new C().f.v === 3"),
    ("a tagged template", "const tag = (s, ...v) => ({n: s.length, v: v[0].v}); return tag`a${R[0]}b`.v === 1"),
    ("instanceof with Symbol.hasInstance", "const C = {[Symbol.hasInstance](x) { const t = {r: x.v === 1}; return t.r }}; return R[0] instanceof C"),
];

/// Rows whose callbacks run as promise jobs; each calls `$DONE()` once on success.
const ASYNC_ROWS: &[(&str, &str)] = &[
    ("await of a fresh value", "(async () => { const a = await R[0]; const b = await {w: [R[1].v]}; return a.v + b.w[0] })().then(s => $DONE(s === 3 ? undefined : s), $DONE)"),
    ("await of a thenable", "(async () => (await {then(r) { r({w: [R[2].v]}) }}).w[0])().then(s => $DONE(s === 3 ? undefined : s), $DONE)"),
    ("await of a promise subclass", "class P extends Promise {} (async () => (await new P(r => r({w: R[0].v}))).w)().then(s => $DONE(s === 1 ? undefined : s), $DONE)"),
    ("an async generator's yield and return", "async function* g() { yield {w: R[0].v}; return {w: R[1].v + [R[2].v].join()} } const it = g(); it.next().then(a => it.next().then(b => $DONE(a.value.w === 1 && b.value.w === '23' ? undefined : b)), $DONE)"),
    ("an async generator returning a promise", "async function* g() { return new Promise(r => r({w: R[2].v})) } g().next().then(a => $DONE(a.value.w === 3 ? undefined : a), $DONE)"),
    ("recursive await", "async function f(n) { return n ? (await f(n - 1)) + R[n - 1].v : 0 } f(3).then(s => $DONE(s === 6 ? undefined : s), $DONE)"),
    ("Promise.all", "Promise.all(Array.from(R, x => Promise.resolve({w: x.v}))).then(a => $DONE(a[2].w === 3 ? undefined : a), $DONE)"),
    ("Promise.prototype.finally", "Promise.resolve(R[1]).finally(() => ({})).then(x => $DONE(x.v === 2 ? undefined : x), $DONE)"),
];

#[test]
fn every_callback_keeps_its_values_across_collection() {
    let mut failures = Vec::new();
    let mut run = 0;
    for &(name, body) in ROWS {
        for receiver in RECEIVERS {
            let program = format!("{} {body}", receiver.prelude());
            let case = Case {
                body: &program,
                expect: Expect::Truth,
            };
            run += 1;
            if let Err(error) = case.run() {
                failures.push(format!("{name} over {receiver:?}: {error}"));
            }
        }
    }
    for &(name, body) in ASYNC_ROWS {
        for receiver in RECEIVERS {
            let program = format!("{} {body}", receiver.prelude());
            let case = Case {
                body: &program,
                expect: Expect::Async,
            };
            run += 1;
            if let Err(error) = case.run() {
                failures.push(format!("{name} over {receiver:?}: {error}"));
            }
        }
    }
    println!("ran {run} programs");
    assert!(
        failures.is_empty(),
        "{} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert_eq!(run, (ROWS.len() + ASYNC_ROWS.len()) * RECEIVERS.len());
}

#[test]
fn seeded_a_lost_value_is_refused() {
    // The same comparison refuses a program whose callback sees a wrong value.
    let program = format!(
        "{} return Array.prototype.reduce.call(R, (a, x) => ({{v: a.v + x.v + 1}}), {{v: 0}}).v === 6",
        Receiver::Proxy.prelude()
    );
    let case = Case {
        body: &program,
        expect: Expect::Truth,
    };
    assert!(case.run().is_err());
}
