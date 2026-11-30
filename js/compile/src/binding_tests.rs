//! A generated family of functions that use a `let`, `const` or class
//! binding before, after and across its declaration: in closures, loops,
//! `switch` cases, `try`/`catch`/`finally`, labelled blocks, destructuring
//! defaults, class bodies and generators. Each is compiled as the compiler
//! does now and with every seed that restores a general form (every binding
//! checked, every operand copied, every update through temporaries), and both
//! must give the same answer, or throw the same error after the same trace of
//! effects. Evaluation order with side effects on the operands is in the
//! same family.
use super::operands::Seeds;
use super::temporaries_tests::{realm, Quiet};
use exact_js_vm_api::*;

/// `D` declares `x`, `U` uses it, `P` is 0 or 1.
const TEMPLATES: &[&str] = &[
    "U; D; return 0",
    "D; return U",
    "D; { log += 'b'; return U }",
    "{ log += 'b'; U } D; return 0",
    "const g = () => U; g(); D; return 0",
    "D; const g = () => U; return g()",
    "const g = () => U; D; return g()",
    "function g() { return U } log += g.length; D; return g()",
    "function g() { return U } if (P) g(); D; return g()",
    "for (let k = 0; k < 2; k++) { if (k == P) U; D } return 2",
    "for (let k = 0; k < 2; k++) { D; U } return 3",
    "let n = 0; while (n++ < 2) { if (n == 2 - P) U; D } return n",
    "let i = 0; do { if (i == P) U; D } while (i++ < 1); return i",
    "switch (P) { case 0: D; case 1: return U; } return 4",
    "switch (P) { case 0: D; break; case 1: return U; } return 5",
    "switch (P) { case 0: return U; case 1: D; return U; } return 6",
    "switch (P) { case 0: { D; return U } case 1: log += 'c'; } return 7",
    "switch (P) { case 1: log += 'one'; default: D; } return 8",
    "try { U; D } catch (e) { log += 'c' } return 9",
    "try { D; throw U } catch (e) { return e }",
    "try { if (P) throw 1; D; return U } catch (e) { log += 'c' } finally { log += 'f' } return 10",
    "try { return 11 } finally { { if (P) U; D; log += U } }",
    "try { if (P) return 12 } finally { { U; D } }",
    "for (let k = 0; k < 2; k++) { try { if (k == P) continue; } finally { { if (k) U; D } } } return 13",
    "try { log += 'a' } finally { D; log += U } return 14",
    "label: { D; if (P) break label; log += U } return 15",
    "label: { if (P) break label; D; log += U } return 16",
    "function* g() { D; yield 1; return U } const it = g(); it.next(); return it.next().value",
    "function* g() { yield 1; U; D } const it = g(); it.next(); return it.next().value",
    "function* g() { yield U; D } const it = g(); return it.next().value",
    "function* g() { D; for (let k = 0; k < 2; k++) yield U } const it = g(); it.next(); return it.next().value",
    "function* g() { if (P) yield 0; try { yield 1 } finally { { U; D } } } const it = g(); it.next(); return it.return(17).value",
    "let r = 0; for (const k of [1, 2]) { if (k == 2 && P) r = U; D } return r",
    "x = 2; D; return U",
    "D; x = 3; return U",
    "D; x += 4; return U",
    "D; x++; return x",
    "if (P) x++; D; return 18",
    "D; return x--",
    "D; return ++x",
    "const o = {get p() { return U }}; log += 'o'; if (P) o.p; D; return o.p",
    "D; let y = x + U; return y",
    "let [a = U] = []; D; return a",
    "D; let {q = U} = {}; return q",
    "class K { m() { return U } } if (P) new K().m(); D; return new K().m()",
    "try { throw 1 } catch (e) { D; return U + e }",
    "for (let k = U; k < 1; k++) {} D; return 19",
    "D; for (let k = U; k < 1; k++) { log += k } return 20",
    "D; for (let k = x; k < 3; k++) { log += k + U } return 21",
    "async function g() { D; await 0; return U } g(); return 22",
    "D; return x + (x = 2) + x",
    "for (const x of [P, U]) { log += x } return 23",
    "for (let x in {a: U}) { log += x } return 24",
    "for (const x of [P]) { log += U } return 25",
];

const KINDS: &[(&str, &str, &str)] = &[
    ("let", "let x = (log += 'd', 1);", "(log += 'u', typeof x)"),
    ("const", "const x = (log += 'd', 1);", "(log += 'u', x)"),
    (
        "class",
        "class x { static v = (log += 'd', 1) }",
        "(log += 'u', x.v)",
    ),
];

/// Operands with side effects keep their order of evaluation.
const ORDER: &[&str] = &[
    "let a = 5; const f = (p, q) => p * 10 + q; a = f(a, a = 1); return a",
    "let x = 1; return x + (x = 2)",
    "let x = 1; return (x = 2) + x",
    "let x = 1; const y = x++ + x; return y * 10 + x",
    "let x = 1; const y = ++x + x; return y * 10 + x",
    "let x = 1; x += (x = 5); return x",
    "let x = 1; x = x + (x = 5) * x; return x",
    "let s = ''; const o = { v: 1, get p() { s += 'g' + this.v; return this.v }, set p(n) { s += 's' + n; this.v = n } }; o.p++; ++o.p; const z = o.p--; return s + z + o.v",
    "let s = ''; const o = { get p() { s += 'g'; return { valueOf() { s += 'v'; return 4 } } }, set p(n) { s += 's' + n } }; const old = o.p++; return s + old",
    "let i = 0; const a = [10, 20, 30]; a[i++] += i; return a.join() + i",
    "let k = 'a'; const o = {}; o[k] = (k = 'b'); return Object.keys(o).join() + k",
    "let o = {n: 1}; const p = o; o.n = (o = {n: 2}).n + 1; return p.n * 10 + o.n",
    "let f = () => 1; const r = f(f = () => 2); return r * 10 + f()",
    "let o = {m() { return this.n }, n: 3}; const r = o.m((o = {n: 4})); return r * 10 + o.n",
    "let x = 1; const r = [x, x = 2, x]; return r.join()",
    "let x = 1; const r = {a: x, b: (x = 2), c: x}; return r.a + r.b + r.c",
    "let x = 1; const r = `${x}${x = 2}${x}`; return r",
    "let x = 1; const r = x ? (x = 0, x) : 9; return r * 10 + x",
    "let x = 1; const r = (x = 3) && x; return r",
    "let x = 2; x **= x = 3; return x",
    "let x = 1, y = 2; [x, y] = [y, x]; return x * 10 + y",
    "let x = 'n'; const o = {n: 7}; const r = o[x] + (x = 'q', o[x] === undefined ? 1 : 0); return r",
];

fn run(source: &str, seeds: Seeds) -> String {
    let mut realm = realm(source, seeds);
    match realm.start_call("main", &[], &[], &Shape::String, &mut Quiet) {
        CallOutcome::Settled(Ok(value)) if value.as_str().is_some() => {
            value.as_str().unwrap().to_owned()
        }
        other => format!("{other:?}"),
    }
}

fn module(body: &str) -> String {
    format!(
        "let log = '';
function f() {{ {body} }}
export function main() {{
    log = '';
    let r;
    try {{ r = f(); }} catch (e) {{ return log + '|' + e.constructor.name + ':' + e.message; }}
    return log + '=' + String(r);
}}"
    )
}

/// The cases, those in a dead zone, and those whose answer under `seeds`
/// differs from the general forms'.
fn family(seeds: Seeds) -> (usize, usize, Vec<String>) {
    let general = Seeds {
        copy_operands: true,
        check_bindings: true,
        update_temporaries: true,
        ..Default::default()
    };
    let mut cases = 0;
    let mut thrown = 0;
    let mut differ = vec![];
    for template in TEMPLATES {
        for (kind, declare, use_) in KINDS {
            for p in ["0", "1"] {
                let body = template
                    .replace('D', declare)
                    .replace('U', use_)
                    .replace('P', p);
                let source = module(&body);
                let (now, before) = (run(&source, seeds), run(&source, general));
                cases += 1;
                thrown += usize::from(now.contains("|ReferenceError"));
                if now != before {
                    differ.push(format!("{kind} {template} P={p}: {now} against {before}"));
                }
            }
        }
    }
    for body in ORDER {
        let source = module(body);
        let (now, before) = (run(&source, seeds), run(&source, general));
        cases += 1;
        if now != before || now.contains('|') {
            differ.push(format!("{body}: {now} against {before}"));
        }
    }
    (cases, thrown, differ)
}

#[test]
fn seeded_dead_zones_and_operand_order_match_the_general_forms() {
    let (cases, thrown, differ) = family(Seeds::default());
    eprintln!(
        "{cases} cases, {thrown} in a dead zone, {} differ",
        differ.len()
    );
    assert!(differ.is_empty(), "{}", differ.join("\n"));
    // The family reaches dead zones and initialised bindings alike.
    assert!(
        thrown >= 100 && thrown + 100 <= cases,
        "{thrown} of {cases}"
    );
    // It refuses a proof kept past its scope and an operand held across a write.
    for (name, seeds) in [
        (
            "keep proofs",
            Seeds {
                keep_proofs: true,
                ..Default::default()
            },
        ),
        (
            "hold always",
            Seeds {
                hold_always: true,
                ..Default::default()
            },
        ),
    ] {
        let (_, _, differ) = family(seeds);
        eprintln!(
            "{name}: {} differ, first {:?}",
            differ.len(),
            differ.first()
        );
        assert!(!differ.is_empty(), "{name} passes");
    }
}

/// `var`, parameter and lexical locals read before and after their
/// initialisers, one local initialised from another, and every kind of
/// instruction that makes a value stored into a local. Each function is
/// written as a declaration, an arrow and a method, with no, one and two
/// parameters, and called with none and with more arguments than it has
/// parameters, so an argument lands in each register entry code clears.
const LOCALS: &[&str] = &[
    "var y; let x = y; return y",
    "var y; var x; y = x; return x",
    "var y; let x = y; return x",
    "var y; var x = y; x = 5; return String(y) + x",
    "let y = 1; let x = y; x = 2; return y",
    "var x = y; var y = 3; return String(x) + y",
    "var y = y; return y",
    "var y; const x = y; return [y, x].join()",
    "var z = 1; var y; var x; x = y; return [x, y, z].join()",
    "let x; let y = x; return y",
    "switch (1) { case 1: let y; let x = y; return y }",
    "var y; for (let i = 0; i < 2; i++) { let x = y; y = i; } return y",
    "var t = this; var y; return [typeof t, String(y)].join()",
];

/// `Q` is an expression of each kind of instruction that makes a value.
const PRODUCED: &[&str] = &[
    "var y; let x = Q; return [String(y), typeof x].join()",
    "var y = Q; var x = y; y = 0; return [String(x), String(y)].join()",
    "var x; var y; y = Q; return [String(x), String(y)].join()",
    "let y = Q; let x = y; return x === y",
];

const PRODUCERS: &[&str] = &[
    "1",
    "'s'",
    "null",
    "true",
    "undefined",
    "g()",
    "o.p",
    "o['p']",
    "() => 1",
    "c ? 1 : 2",
    "[1]",
    "({v: 1})",
    "`t${c}`",
    "typeof z",
    "-c",
    "!c",
    "c + 1",
    "c++",
    "c === 1",
    "(c, 4)",
];

/// Bodies that read and write the parameter `a`.
const PARAMETERS: &[&str] = &[
    "a = a; return a",
    "var y = a; a = 3; return y",
    "let x = a; return [x, a].join()",
    "var y; a = y; return a",
    "var y; let x = y; return [String(y), String(a)].join()",
    "var y; return y",
    "a++; var y = a; return y",
];

fn locals_module(params: &str, body: &str, form: usize, args: &str) -> String {
    let (define, call) = match form {
        0 => (format!("function f({params}) {{ {body} }}"), "f"),
        1 => (format!("const f = ({params}) => {{ {body} }};"), "f"),
        _ => (format!("const m = {{ f({params}) {{ {body} }} }};"), "m.f"),
    };
    format!(
        "let c = 1; const o = {{p: 2}}; function g() {{ return 3; }}
{define}
export function main() {{
    let r;
    try {{ r = {call}({args}); }} catch (e) {{ return '|' + e.constructor.name + ':' + e.message; }}
    return '=' + String(r);
}}"
    )
}

/// The cases and those whose answer under `seeds` differs from the general
/// forms'.
fn locals_family(seeds: Seeds) -> (usize, Vec<String>) {
    let general = Seeds {
        copy_operands: true,
        check_bindings: true,
        update_temporaries: true,
        ..Default::default()
    };
    let mut bodies: Vec<(String, &[&str])> = vec![];
    for body in LOCALS {
        bodies.push((body.to_string(), &["", "a", "a, b"]));
    }
    for body in PRODUCED {
        for q in PRODUCERS {
            bodies.push((body.replace('Q', q), &[""]));
        }
    }
    for body in PARAMETERS {
        bodies.push((body.to_string(), &["a", "a, b"]));
    }
    let (mut cases, mut differ) = (0, vec![]);
    for (body, param_sets) in &bodies {
        for params in *param_sets {
            for form in 0..3 {
                for args in ["", "1", "1, 2, 3, 4"] {
                    if args == "1" && params.is_empty() {
                        continue;
                    }
                    let source = locals_module(params, body, form, args);
                    let (now, before) = (run(&source, seeds), run(&source, general));
                    cases += 1;
                    if now != before || now.contains("Settled") || !now.starts_with(['=', '|']) {
                        differ.push(format!(
                            "{form} ({params}) [{args}] {body}: {now} against {before}"
                        ));
                    }
                }
            }
        }
    }
    (cases, differ)
}

#[test]
fn locals_around_their_initialisers_match_the_general_forms() {
    let (cases, differ) = locals_family(Seeds::default());
    eprintln!("{cases} cases, {} differ", differ.len());
    assert!(cases >= 700, "{cases} cases");
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}

/// A dead-zone error thrown by a local read in place reports the name's
/// source range, not its statement's.
#[test]
fn a_local_read_in_place_reports_the_name_range() {
    let source = "function f() { return 1 + x; let x; }\nexport function main() { return f(); }";
    let graph =
        exact_js_syntax::modules::link("m.mjs", source, &Default::default(), |_, _| None).unwrap();
    let (artifact, provenance) = crate::compile_graph_with_provenance(&graph, &[]).unwrap();
    let mut realm =
        exact_js_vm::Realm::new(Default::default(), Default::default()).with_throw_sites();
    realm
        .load(exact_js_vm::Realm::verify_bytecode(&artifact.encode()).unwrap())
        .unwrap();
    let outcome = realm.start_call(
        "main",
        &[],
        &[],
        &Shape::String,
        &mut super::temporaries_tests::Quiet,
    );
    let CallOutcome::Settled(Err(Failure::Thrown(error))) = outcome else {
        panic!("{outcome:?}")
    };
    let (function, pc) = realm
        .throw_site(error.handle.as_ref().unwrap())
        .unwrap()
        .unwrap();
    let (_, span) = provenance.position(function as usize, pc as usize).unwrap();
    assert_eq!(&source[span.start as usize..span.end as usize], "x");
}

/// A run of class fields is one instruction (LLP 1189 §12.5); an error it
/// throws reports the range of the run.
#[test]
fn a_run_of_fields_that_throws_reports_the_run() {
    let source = "class Base { constructor() { return Object.freeze({}); } }
class Sub extends Base { a = 1; b = 2; c = this; }
export function main() { return new Sub(); }";
    let graph =
        exact_js_syntax::modules::link("m.mjs", source, &Default::default(), |_, _| None).unwrap();
    let (artifact, provenance) = crate::compile_graph_with_provenance(&graph, &[]).unwrap();
    let mut realm =
        exact_js_vm::Realm::new(Default::default(), Default::default()).with_throw_sites();
    realm
        .load(exact_js_vm::Realm::verify_bytecode(&artifact.encode()).unwrap())
        .unwrap();
    let outcome = realm.start_call(
        "main",
        &[],
        &[],
        &Shape::String,
        &mut super::temporaries_tests::Quiet,
    );
    let CallOutcome::Settled(Err(Failure::Thrown(error))) = outcome else {
        panic!("{outcome:?}")
    };
    let (function, pc) = realm
        .throw_site(error.handle.as_ref().unwrap())
        .unwrap()
        .unwrap();
    let (_, span) = provenance.position(function as usize, pc as usize).unwrap();
    assert_eq!(
        &source[span.start as usize..span.end as usize],
        "a = 1; b = 2;"
    );
}

/// The artifact made through the helpers holds no instruction newer than an
/// earlier schedule: it verifies as a program of schedule 8 and answers there
/// as the forms do now. A `for`-`of` over an array, a `Map`, a string and a
/// generator, class fields, spreads and closures made in a loop.
#[test]
fn helpers_verify_and_answer_under_an_earlier_schedule() {
    for source in [
        "export function main() {
            let s = '';
            for (const x of [1, , 3]) s += x;
            for (const [k, v] of new Map([[1, 2]])) s += k + v;
            for (const c of 'ab') s += c;
            function* g() { yield 7 }
            for (const y of g()) s += y;
            return s;
        }",
        "class A { a = 1; b = 'b'; static c = 3 }
        export function main() {
            const o = { ...new A(), d: 4, ...[5] };
            const fs = [];
            for (let i = 0; i < 3; i++) fs.push(() => i);
            return JSON.stringify(o) + fs.map((f) => f()).join() + A.c;
        }",
    ] {
        let module =
            exact_js_syntax::parse(source, exact_js_syntax::Mode::Module, &Default::default())
                .unwrap();
        let mut bytes = crate::compile_artifact_with_helpers(&module)
            .unwrap()
            .encode();
        bytes[8..12].copy_from_slice(&8u32.to_le_bytes());
        let code = exact_js_vm::Realm::verify_bytecode(&bytes)
            .unwrap_or_else(|e| panic!("{source}: {}", e.message));
        let mut earlier = exact_js_vm::Realm::new(Default::default(), Default::default());
        earlier.load(code).unwrap();
        let answer = match earlier.start_call("main", &[], &[], &Shape::String, &mut Quiet) {
            CallOutcome::Settled(Ok(value)) => value.as_str().map(str::to_owned),
            other => panic!("{source}: {other:?}"),
        };
        assert_eq!(answer.as_deref(), Some(&*run(source, Seeds::default())));
    }
}
