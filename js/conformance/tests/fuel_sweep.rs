#![forbid(unsafe_code)]
//! Every built-in identity the registry names, and every operator the compiler
//! emits for two operands, run with each parameter kind (a long string, a long
//! array, a large dictionary, a Map and a Set with long string keys) at two sizes
//! eightfold apart. Fuel is the count asserted: an operation whose time grows
//! with the input while its fuel does not does work it has not charged
//! (LLP 1189 E5). Time is recorded beside the counts to find such work; the
//! assertion is on fuel.
use exact_js_compile::compile;
use exact_js_syntax::{parse, Mode};
use exact_js_typed_arrays::TypedArrays;
use exact_js_value::Shape;
use exact_js_vm::Realm;
use exact_js_vm_api::*;
use exact_plan::Value;
use std::time::{Duration, Instant};

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {}

    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        Err("no host".into())
    }
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    LongString,
    LongArray,
    LargeDictionary,
    MapLongKeys,
    SetLongKeys,
}

const KINDS: [Kind; Kind::SetLongKeys as usize + 1] = [
    Kind::LongString,
    Kind::LongArray,
    Kind::LargeDictionary,
    Kind::MapLongKeys,
    Kind::SetLongKeys,
];

impl Kind {
    /// The global holding this kind; `setup(n)` builds two of each, equal but distinct.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Kind::LongString => ("S", "S2"),
            Kind::LongArray => ("A", "A2"),
            Kind::LargeDictionary => ("D", "D2"),
            Kind::MapLongKeys => ("M", "M2"),
            Kind::SetLongKeys => ("T", "T2"),
        }
    }
}

const SETUP: &str = "
let S, S2, A, A2, D, D2, M, M2, T, T2;
export function setup(n) {
    S = 'k'.repeat(n); S2 = 'k'.repeat(n - 1) + 'k';
    A = []; A2 = [];
    for (let i = 0; i < n / 8; i++) { A.push(i); A2.push(i) }
    D = {}; D2 = {};
    for (let i = 0; i < n / 64; i++) { D['key' + i] = i; D2['key' + i] = i }
    M = new Map([[S + 'a', 1], [S + 'b', 2]]); M2 = new Map([[S2 + 'a', 1], [S2 + 'b', 2]]);
    T = new Set([S + 'a', S + 'b']); T2 = new Set([S2 + 'a', S2 + 'b']);
}
";

/// The object a registry group's members are installed on, or `None` for a
/// group whose unit this sweep does not link.
fn holder(group: &str) -> Option<&'static str> {
    Some(match group {
        "global" | "errors" | "Proxy" => "globalThis",
        "Object" => "Object",
        "object" => "Object.prototype",
        "Array" | "array-keyed" => "Array",
        "array" => "Array.prototype",
        "String" => "String",
        "string" | "string-keyed" => "String.prototype",
        "Number" => "Number",
        "number" => "Number.prototype",
        "Math" => "Math",
        "JSON" => "JSON",
        "map" => "Map.prototype",
        "set" => "Set.prototype",
        "weakMap" => "WeakMap.prototype",
        "weakSet" => "WeakSet.prototype",
        "Promise" => "Promise",
        "promise" => "Promise.prototype",
        "Symbol" => "Symbol",
        "symbol" | "symbol-keyed" => "Symbol.prototype",
        "iterator" => "Object.getPrototypeOf([].values())",
        "function" | "function-keyed" => "Function.prototype",
        "boolean" => "Boolean.prototype",
        "generator" => "Object.getPrototypeOf(function* () {}).prototype",
        "async-generator" => "Object.getPrototypeOf(async function* () {}).prototype",
        "regexp" => "RegExp.prototype",
        "Reflect" => "Reflect",
        "Date" => "Date",
        "date" | "date-keyed" => "Date.prototype",
        "typed-array" => "Object.getPrototypeOf(Uint8Array.prototype)",
        "BigInt" | "bigint" => return None,
        other => panic!("the sweep has no holder for registry group {other}"),
    })
}

/// An expression for the member `name` of `holder`.
fn member(holder: &str, name: &str) -> String {
    if let Some(symbol) = name
        .strip_prefix("get [Symbol.")
        .and_then(|s| s.strip_suffix(']'))
    {
        format!("Object.getOwnPropertyDescriptor({holder}, Symbol.{symbol}).get")
    } else if let Some(symbol) = name
        .strip_prefix("[Symbol.")
        .and_then(|s| s.strip_suffix(']'))
    {
        format!("{holder}[Symbol.{symbol}]")
    } else {
        format!("{holder}[{name:?}]")
    }
}

/// Operators, each over `x` and `y`.
const OPERATORS: &[&str] = &[
    "x === y",
    "x == y",
    "x !== y",
    "x < y",
    "x <= y",
    "x > y",
    "x >= y",
    "x + y",
    "`${x}${y}`",
    "+x",
    "-x",
    "x * y",
    "x - y",
    "x & y",
    "x in y",
    "y[x]",
    "x instanceof Object",
    "typeof x",
    "!x",
    "x ?? y",
    "[...x]",
    "({...x})",
    "String(x)",
    "x[0]",
    "x.length",
    "delete x.key0",
    "Object.keys(x)",
    "JSON.stringify(x)",
    "{ for (const k in x) {} }",
    "{ for (const k of x) {} }",
    "{ const {key0, ...r} = x }",
    "{ switch (x) { case y: break } }",
];

struct Row {
    name: String,
    kind: Kind,
    fuel: [u64; 2],
    time: [Duration; 2],
}

fn realm(source: &str, n: usize) -> Result<Realm, String> {
    let m = parse(source, Mode::Module, &Default::default()).map_err(|e| format!("{e:?}"))?;
    let (artifact, program) = compile::<Realm>(&m).map_err(|e| format!("{e:?}"))?;
    let limits = Limits {
        call_fuel: 1 << 40,
        task_fuel: 1 << 40,
        ..Limits::default()
    };
    let mut realm = Realm::with_builtins(limits, Default::default(), &TypedArrays);
    if artifact.required_units & BuiltinUnit::RegExpProperties as u32 != 0 {
        realm = realm.with_regexp(&exact_js_regexp::REGEXP_WITH_PROPERTIES);
    } else if artifact.required_units & BuiltinUnit::RegExp as u32 != 0 {
        realm = realm.with_regexp(&exact_js_regexp::RegExp);
    }
    realm.load(program).map_err(|e| format!("{e:?}"))?;
    let arg = [Value::Number(n as f64)];
    match realm.start_call("setup", &arg, &[Shape::Number], &Shape::Unit, &mut Local) {
        CallOutcome::Settled(Ok(_)) => Ok(realm),
        other => Err(format!("setup answered {other:?}")),
    }
}

const SIZES: [usize; 2] = [8 << 10, 64 << 10];

/// The rows of a sweep: a name and, per kind, the statement it runs.
type Plan = Vec<(String, Vec<String>)>;

/// Runs every row's statement for every kind at both sizes, each in a fork of
/// one realm set up once per size, so no row sees another's effects.
fn measure(plan: &Plan) -> (Vec<Row>, Vec<String>) {
    let mut source = String::from(SETUP);
    for (index, (_, bodies)) in plan.iter().enumerate() {
        for (kind, body) in bodies.iter().enumerate() {
            source += &format!(
                "export function r{index}_{kind}() {{ try {{ {body} }} catch (e) {{}} }}\n"
            );
        }
    }
    let mut readings = vec![Vec::new(); plan.len()];
    let mut errors = Vec::new();
    for n in SIZES {
        let live = match realm(&source, n) {
            Ok(realm) => realm,
            Err(e) => return (vec![], vec![e]),
        };
        let snapshot = live.snapshot().unwrap();
        for (index, (name, bodies)) in plan.iter().enumerate() {
            for kind in 0..bodies.len() {
                let mut realm = Realm::fork(&snapshot).unwrap();
                let before = realm.fuel_spent();
                let start = Instant::now();
                let export = format!("r{index}_{kind}");
                let outcome = realm.start_call(&export, &[], &[], &Shape::Unit, &mut Local);
                let time = start.elapsed();
                // A limit is a refusal the realm is right to make; the row is
                // still measured.
                if !matches!(
                    outcome,
                    CallOutcome::Settled(Ok(_)) | CallOutcome::Settled(Err(Failure::Limit(_)))
                ) {
                    errors.push(format!("{name} {:?} at {n}: {outcome:?}", KINDS[kind]));
                }
                readings[index].push((realm.fuel_spent() - before, time));
            }
        }
    }
    let mut rows = Vec::new();
    for (index, (name, _)) in plan.iter().enumerate() {
        let r = &readings[index];
        if r.len() != 2 * KINDS.len() {
            continue;
        }
        for kind in KINDS {
            let (small, large) = (r[kind as usize], r[KINDS.len() + kind as usize]);
            rows.push(Row {
                name: name.clone(),
                kind,
                fuel: [small.0, large.0],
                time: [small.1, large.1],
            });
        }
    }
    (rows, errors)
}

/// A row whose time grows at least fourfold, to at least 100 µs, while its
/// fuel grows less than twofold, has done uncharged work proportional to its input.
fn uncharged(row: &Row) -> bool {
    let [t1, t8] = row.time.map(|t| t.as_secs_f64());
    let [f1, f8] = row.fuel.map(|f| f as f64);
    t8 >= 1e-4 && t8 >= 4. * t1 && f8 < 2. * f1
}

fn sweep(filter: impl Fn(&str) -> bool) -> (Vec<Row>, Vec<String>) {
    let mut plan: Plan = Vec::new();
    for group in 0u16..=255 {
        if exact_js_builtins_core::method(group << 8).is_none() {
            continue;
        }
        for slot in 0u16..=255 {
            let Some((group_name, name)) = exact_js_builtins_core::method(group << 8 | slot) else {
                break;
            };
            let Some(holder) = holder(group_name) else {
                continue;
            };
            let label = format!("{group_name}.{name}");
            // Internal helpers the compiler emits have no name a program can
            // reach; the BigInt constructor belongs to a unit this sweep does
            // not link.
            if name.starts_with('\0') || name == "BigInt" || !filter(&label) {
                continue;
            }
            let f = member(holder, name);
            // The receiver and first argument of one kind, then the receiver of
            // one kind with a long string first among the arguments.
            for (suffix, form) in [("", "{x}, {y}, {x}"), (" (S)", "{x}, S2, {y}")] {
                let bodies = KINDS
                    .iter()
                    .map(|kind| {
                        let (x, y) = kind.names();
                        let args = form.replace("{x}", x).replace("{y}", y);
                        format!("const f = {f}; if (typeof f === 'function') f.call({args})")
                    })
                    .collect();
                plan.push((format!("{label}{suffix}"), bodies));
            }
        }
    }
    for op in OPERATORS {
        if !filter(op) {
            continue;
        }
        let bodies = KINDS
            .iter()
            .map(|kind| {
                let (x, y) = kind.names();
                format!("const x = {x}, y = {y}; {op}")
            })
            .collect();
        plan.push((op.to_string(), bodies));
    }
    // A module of a few rows keeps each fork small.
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    for chunk in plan.chunks(16) {
        let (r, e) = measure(&chunk.to_vec());
        rows.extend(r);
        errors.extend(e);
    }
    (rows, errors)
}

#[test]
#[ignore = "hourly: runs every registry identity at two sizes"]
fn every_operation_charges_work_that_grows_with_its_input() {
    let (rows, errors) = sweep(|_| true);
    let mut flagged = Vec::new();
    for row in &rows {
        let line = format!(
            "{} {:?} fuel={}/{} time={:?}/{:?}",
            row.name, row.kind, row.fuel[0], row.fuel[1], row.time[0], row.time[1]
        );
        println!("{line}");
        if uncharged(row) {
            flagged.push(line);
        }
    }
    println!(
        "{} rows, {} errors, {} flagged",
        rows.len(),
        errors.len(),
        flagged.len()
    );
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(rows.len() >= 3000, "only {} rows ran", rows.len());
    assert!(
        flagged.is_empty(),
        "uncharged work:\n{}",
        flagged.join("\n")
    );
}

#[test]
#[ignore = "run with SWEEP_FILTER=<prefix> to sweep one family"]
fn one_family_charges_work_that_grows_with_its_input() {
    let prefix = std::env::var("SWEEP_FILTER").unwrap_or_default();
    let (rows, errors) = sweep(|label| label.starts_with(&prefix));
    for row in &rows {
        println!(
            "{} {:?} fuel={}/{} time={:?}/{:?} flagged={}",
            row.name,
            row.kind,
            row.fuel[0],
            row.fuel[1],
            row.time[0],
            row.time[1],
            uncharged(row)
        );
    }
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
fn seeded_uncharged_string_work_is_flagged() {
    // A row whose time grows with its input and whose fuel stays flat is refused.
    let row = Row {
        name: "seed".into(),
        kind: Kind::LongString,
        fuel: [10, 10],
        time: [Duration::from_micros(40), Duration::from_micros(320)],
    };
    assert!(uncharged(&row));
    // A real operation whose work grows with its receiver: `charAt` copies
    // the receiver's code units, and its fuel grows with them.
    let fuel = |n: usize| {
        let source =
            format!("const S = 'k'.repeat({n}); export function run() {{ return S.charAt(0) }}");
        let mut realm = realm(&format!("{source} export function setup(n) {{}}"), n).unwrap();
        let before = realm.fuel_spent();
        let outcome = realm.start_call("run", &[], &[], &Shape::String, &mut Local);
        assert!(
            matches!(outcome, CallOutcome::Settled(Ok(_))),
            "{outcome:?}"
        );
        realm.fuel_spent() - before
    };
    let (small, large) = (fuel(SIZES[0]), fuel(SIZES[1]));
    assert!(large >= 4 * small, "charAt fuel {small} then {large}");
}
