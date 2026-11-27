#![forbid(unsafe_code)]
//! Language and built-in semantics, one row per defect found in the object
//! model, functions, classes, generators, async functions and the compiler.
//! Each row states the ECMA-262 behaviour and is checked against it.
use exact_js_conformance::{Case, Expect};
use Expect::{Async, Runtime, Truth};

const ROWS: &[(&str, Expect<'static>, &str)] = &[
    // Array exotic [[DefineOwnProperty]]: an index defined by defineProperty is an element like any other.
    ("define-array-index", Truth, "const a = [1, 2, 3]; Object.defineProperty(a, 1, {value: 20}); return a.join() === '1,20,3' && [...a][1] === 20 && a.indexOf(20) === 1"),
    ("species-result-elements", Truth, "class X extends Array {} const m = new X(1, 2, 3).map(x => x); return [...m].join() === '1,2,3' && m.join() === '1,2,3'"),
    // §20.1.3.6: built-in tags.
    ("builtin-tags", Truth, "const t = x => Object.prototype.toString.call(x); return t((function () { return arguments })()) === '[object Arguments]' && t(new TypeError('x')) === '[object Error]' && t(Math) === '[object Math]' && t(JSON) === '[object JSON]'"),
    // §10.4.3: a String object's length and indices are not writable.
    ("string-object-length", Truth, "const s = new String('ab'); let threw = false; try { s.length = 5 } catch (e) { threw = e instanceof TypeError } return threw && s.length === 2"),
    ("map-size-accessor", Truth, "const m = new Map(); let threw = false; try { m.size = 3 } catch (e) { threw = e instanceof TypeError } return threw && m.size === 0"),
    // §20.1.2.1: Object.assign applies ToObject to its target.
    ("assign-undefined", Runtime("TypeError"), "Object.assign(undefined, {})"),
    ("assign-primitive", Truth, "const n = Object.assign(1, {a: 1}); return typeof n === 'object' && n.a === 1"),
    // §13.5.1.2: delete applies ToObject to its base.
    ("delete-null-member", Runtime("TypeError"), "const k = 'a'; delete null[k]"),
    ("delete-optional-continuation", Runtime("TypeError"), "const o = {a: null}; delete o?.a.b"),
    ("delete-optional-short-circuit", Truth, "const o = null; return delete o?.a"),
    // TypedArray [[DefineOwnProperty]]: a typed array's integer keys write the buffer.
    ("typed-define-index", Truth, "const u = new Uint8Array(2); Object.defineProperty(u, 0, {value: 5}); return u[0] === 5 && !Object.prototype.hasOwnProperty.call(Object.getPrototypeOf(u), '0')"),
    // §25.5.2.2: boxed primitives serialize as their primitive.
    ("stringify-boxes", Truth, "return JSON.stringify(new String('x')) === '\"x\"' && JSON.stringify({a: new Number(3), b: new Boolean(false)}) === '{\"a\":3,\"b\":false}'"),
    // §20.2.3.2: bind's length is 0 when the target has no own length.
    ("bind-length", Truth, "function f(a, b) {} delete f.length; Object.defineProperty(Function.prototype, 'length', {value: 9, configurable: true}); const n = f.bind(null).length; delete Function.prototype.length; return n === 0"),
    // §15.7.14: an explicit super() calls the class's current [[Prototype]].
    ("super-current-parent", Truth, "class A { constructor() { this.k = 'A' } } class B { constructor() { this.k = 'B' } } class C extends A { constructor() { super() } } Object.setPrototypeOf(C, B); return new C().k === 'B'"),
    // §15.7.10: anonymous field initializers are named by their field.
    ("field-names", Truth, "class A { f = () => {}; static K = class {} } return new A().f.name === 'f' && A.K.name === 'K'"),
    // §15.7.14 step 8: a heritage that is neither null nor a constructor throws.
    ("extends-undefined", Runtime("TypeError"), "class C extends undefined {}"),
    // §13.3.7.1: super()'s result must be an object.
    ("super-non-object", Runtime("TypeError"), "class B extends new Proxy(function () {}, {construct() { return 1 }}) { constructor() { super(); return {} } } new B()"),
    // §13.2.5.5: `__proto__: v` sets the prototype.
    ("proto-literal", Truth, "const d = {__proto__: null, a: 1}; const p = {q: 1}; const e = {__proto__: p}; return Object.getPrototypeOf(d) === null && Object.keys(d).join() === 'a' && e.q === 1 && !Object.prototype.hasOwnProperty.call(e, '__proto__')"),
    ("proto-literal-computed", Truth, "const o = {['__proto__']: 1}; return Object.getPrototypeOf(o) === Object.prototype && o.__proto__ === 1"),
    // §15.4.4: an object-literal method's home object is the literal.
    ("literal-method-home", Expect::Parse("s2.unsupported"), "class B { toString() { return 'B' } } class A extends B { m() { return ({ toString() { return super.toString() } }).toString() } }"),
    // §8.4: anonymous functions are named by assignment and by property.
    ("assignment-names", Truth, "let f; f = () => {}; let g; g ||= function () {}; const o = {C: class {}}; return f.name === 'f' && g.name === 'g' && o.C.name === 'C'"),
    // The verifier installs Date when a program can reach it by any key.
    ("date-by-key", Truth, "const {Date: D} = globalThis; return typeof D === 'function' && typeof globalThis['Date'] === 'function'"),
    // §14.7.5.6: an assignment pattern heads a for-in loop.
    ("for-in-pattern", Truth, "let a; const seen = []; for ({length: a} in {xy: 1, abc: 2}) seen.push(a); return seen.join() === '2,3'"),
    // §27.2.4.7: a promise subclass's then is called when it is resolved by another constructor.
    ("await-subclass-then", Async, "const log = []; class P extends Promise { then(ok, err) { log.push('then'); return super.then(ok, err) } } (async () => { await new P(r => r(1)) })().then(() => $DONE(log.length ? undefined : 'then not called'), $DONE)"),
    // §13.2.8.4: a template's strings object is one per site, however often
    // its finally block is emitted.
    ("template-in-finally", Truth, "const seen = new Set(); function f(t) { try { if (t) return } finally { seen.add((s => s)`x`) } } f(true); f(false); return seen.size === 1"),
    // §27.6.3.8: an async generator's return awaits its operand where it is.
    ("async-generator-return-await", Async, "async function* g() { try { return Promise.reject(new Error('x')) } catch { yield 'caught' } } g().next().then(r => $DONE(r.value === 'caught' && !r.done ? undefined : JSON.stringify(r)), e => $DONE('rejected ' + e))"),
];

#[test]
fn every_semantics_row_matches_the_specification() {
    let mut failures = Vec::new();
    for &(id, expect, body) in ROWS {
        let case = Case { body, expect };
        if let Err(e) = case.run() {
            failures.push(format!("{id}: {e}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn seeded_a_wrong_expectation_is_refused() {
    let case = Case {
        body: "const a = [1, 2, 3]; Object.defineProperty(a, 1, {value: 20}); return a.join() === '1,2,3'",
        expect: Truth,
    };
    assert!(case.run().is_err());
}

#[test]
fn large_literals_and_switches_compile_within_the_register_file() {
    // Each element and each case releases its temporaries.
    let elements = vec!["1"; 70_000].join(",");
    let literal = format!("export function main() {{ const t = [{elements}]; return t.length }}");
    exact_js_compile::compile_and_verify::<exact_js_vm::Realm>(
        &literal,
        exact_js_syntax::Mode::Module,
        &Default::default(),
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    let mut cases = String::new();
    for i in 0..4000 {
        cases += &format!("case {i}: r = [{i}, {i} + 1]; break;");
    }
    let body = format!("let r; const k = 3999; switch (k) {{ {cases} }} return r[1] === 4000");
    assert_eq!(
        Case {
            body: &body,
            expect: Truth
        }
        .run(),
        Ok(())
    );
}

#[test]
fn seeded_an_error_header_is_charged_by_its_length() {
    // The header copies the message after the fallible reads of `cause`; its
    // bytes are debited before the copy, so construction's fuel grows with
    // the message, and a throwing `cause` getter copies nothing.
    use exact_js_conformance::{module, LocalHost};
    use exact_js_syntax::Mode;
    use exact_js_vm_api::{CallOutcome, JsRealm, Limits, Shape, Value};
    let source = "const M = new Map();
    export function prepare(n) { M.set(n, 'x'.repeat(n)) }
    export function run(n, cause) {
        const m = M.get(n);
        const options = cause ? {get cause() { throw 0 }} : {};
        try { new Error(m, options) } catch (e) {}
    }";
    let mut realm = module(source, Mode::Module, Limits::default()).unwrap();
    let mut call = |name: &str, n: usize, cause: bool| {
        let before = realm.fuel_spent();
        let (args, shapes) = if name == "run" {
            (
                vec![Value::Number(n as f64), Value::Bool(cause)],
                vec![Shape::Number, Shape::Bool],
            )
        } else {
            (vec![Value::Number(n as f64)], vec![Shape::Number])
        };
        let outcome = realm.start_call(name, &args, &shapes, &Shape::Unit, &mut LocalHost);
        assert_eq!(outcome, CallOutcome::Settled(Ok(Value::Unit)));
        realm.fuel_spent() - before
    };
    let (small, large) = (8usize << 10, 64usize << 10);
    call("prepare", small, false);
    call("prepare", large, false);
    let built = [call("run", small, false), call("run", large, false)];
    let thrown = [call("run", small, true), call("run", large, true)];
    assert!(
        built[1] >= built[0] + (large - small) as u64,
        "built {built:?}"
    );
    assert!(
        thrown[1] < thrown[0] + 64,
        "a throwing cause getter copies nothing: {thrown:?}"
    );
}
