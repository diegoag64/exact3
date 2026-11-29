//! A function that names `arguments` makes the object at its first use, and
//! a function that reads only `arguments.length` never makes it; each answer
//! is the answer the eager form (the object made at entry) gives.
use super::Compiler;
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
use exact_js_vm_api::*;

struct Quiet;
impl Host for Quiet {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        unreachable!()
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> std::result::Result<HostValue, String> {
        unreachable!()
    }
}

fn realm(source: &str, eager: bool) -> Realm {
    let module = exact_js_syntax::parse(source, Mode::Module, &Default::default()).unwrap();
    let mut compiler = Compiler::new(&module);
    compiler.eager_arguments = eager;
    let artifact = compiler.module().unwrap();
    let limits = Limits {
        call_fuel: 1 << 32,
        ..Default::default()
    };
    let mut realm = Realm::new(limits, Default::default());
    realm
        .load(Realm::verify_bytecode(&artifact.encode()).unwrap())
        .unwrap();
    realm
}

const COUNT: &str = "const pair = function (a, b) {
    if (arguments.length >= 2) return a + b;
    return a;
};
export function main(n) {
    let s = 0;
    for (let i = 0; i < n; i++) s += pair(i, 1) + pair(1);
    return s;
}";

/// Records a warm call makes when its loop calls a function that reads only
/// `arguments.length`: none an iteration (bound 16 a call, at 64 and 512
/// iterations); the eager form makes at least three an iteration.
#[test]
fn seeded_a_function_reading_only_the_count_makes_no_arguments_object() {
    for eager in [false, true] {
        let mut realm = realm(COUNT, eager);
        for n in [64usize, 512] {
            let run = |r: &mut Realm| {
                r.start_call(
                    "main",
                    &[Value::Number(n as f64)],
                    &[Shape::Number],
                    &Shape::Number,
                    &mut Quiet,
                )
            };
            let expected =
                CallOutcome::Settled(Ok(Value::Number((n * (n - 1) / 2 + 2 * n) as f64)));
            assert_eq!(run(&mut realm), expected);
            realm.reset_counts();
            let start = std::time::Instant::now();
            assert_eq!(run(&mut realm), expected);
            let records: u64 = realm.counts().allocations.iter().map(|c| c.get()).sum();
            eprintln!(
                "eager={eager} {n}: {records} records in {:?}",
                start.elapsed()
            );
            if eager {
                assert!(
                    records >= 3 * n as u64,
                    "{n}: the eager form makes {records}"
                );
            } else {
                assert!(records <= 16, "{n}: {records} records");
            }
        }
    }
}

const USES: &str = "const name = k => typeof k === 'symbol' ? k.toString() : String(k);
function same() { const a = arguments; const b = arguments; return a === b; }
function reassigned(a) { a = 5; return arguments.length + ':' + arguments[0] + ':' + a; }
function callee() { const d = Object.getOwnPropertyDescriptor(arguments, 'callee'); return typeof d.get + ':' + d.enumerable + ':' + d.configurable; }
function spread() { return [...arguments].join('-'); }
function nested() { return (() => arguments.length + ':' + arguments[1])(); }
function kind() { return typeof arguments; }
function grow() { arguments.length = 3; return arguments.length + ':' + String(arguments[2]); }
function loop(x) {
    let s = 0;
    for (let i = 0; i < 3; i++) { if (i > 0) s += arguments[0]; }
    return s + ':' + arguments.length;
}
function escape() { return Reflect.ownKeys(arguments).map(name).join(','); }
function shifted() { Array.prototype.shift.call(arguments); return arguments.length + ':' + arguments[0]; }
function count() { return arguments.length; }
function* counted() { yield arguments.length; yield arguments[0]; }
function tag() { return Object.prototype.toString.call(arguments); }
function late(x) { if (x > 1) return arguments.length; const a = arguments; a[0] = 9; return arguments[0]; }
export function main() {
    return [same(1), reassigned(1, 2), callee(), spread(1, 2, 3), nested(4, 5), kind(),
        grow(1), loop(2, 3), escape(7, 8), shifted(1, 2), count(), count(1, 2, 3),
        [...counted(6, 7)].join('/'), tag(), late(1), late(2, 3)].join(' | ');
}";

/// Identity, reassigned parameters, `callee`, iteration, capture by an arrow,
/// growth, a first use inside a loop, own keys, mutation by a callee, a
/// generator and the class tag all answer as the eager form does.
#[test]
fn a_lazily_made_arguments_object_answers_as_an_eager_one() {
    let answer =
        |eager| match realm(USES, eager).start_call("main", &[], &[], &Shape::String, &mut Quiet) {
            CallOutcome::Settled(Ok(v)) => v.text().to_owned(),
            other => panic!("{other:?}"),
        };
    let lazy = answer(false);
    eprintln!("{lazy}");
    assert_eq!(lazy, answer(true));
    assert!(lazy.starts_with(
        "true | 2:1:5 | function:false:false | 1-2-3 | 2:5 | object | 3:undefined | 4:2 | "
    ));
}

/// The registers of `f` when its body reads `arguments.length` `sites`
/// times, as statements or as the terms of one sum.
fn count_registers(sites: usize, sum: bool) -> std::result::Result<u32, String> {
    let source = if sum {
        format!(
            "export function f() {{ return [{}0].length; }}",
            "arguments.length, ".repeat(sites)
        )
    } else {
        format!(
            "export function f() {{ {} return 1; }}",
            "arguments.length;".repeat(sites)
        )
    };
    let module = exact_js_syntax::parse(&source, Mode::Module, &Default::default())
        .map_err(|e| format!("{e:?}"))?;
    let artifact = Compiler::new(&module)
        .module()
        .map_err(|e| format!("{e:?}"))?;
    Realm::verify_bytecode(&artifact.encode()).map_err(|e| e.message)?;
    Ok(artifact
        .functions
        .iter()
        .find(|f| f.name == "f")
        .expect("f")
        .reg_count)
}

/// Each `arguments.length` read holds at most one register past its
/// expression, as a property read does: a body of 10,000 such statements
/// compiles in a few registers, and an array literal of 10,000 such elements
/// holds one register an element and compiles.
#[test]
fn an_argument_count_read_holds_one_register() {
    for sum in [false, true] {
        let few = count_registers(100, sum).unwrap();
        let many = count_registers(800, sum).unwrap();
        eprintln!("as elements {sum}: 100 reads {few} registers, 800 reads {many}");
        assert!(many - few <= 700, "{} registers for 700 reads", many - few);
        count_registers(10_000, sum).unwrap();
    }
}

/// The module of 10,000 `arguments.length` statements loads and answers.
#[test]
fn ten_thousand_argument_count_reads_compile_and_run() {
    let source =
        "export function f() {".to_owned() + &"arguments.length;".repeat(10000) + "return 1;}";
    let mut realm = realm(&source, false);
    assert_eq!(
        realm.start_call("f", &[], &[], &Shape::Number, &mut Quiet),
        CallOutcome::Settled(Ok(Value::Number(1.)))
    );
}
