//! A generated differential for captures (LLP 1189 §12.5). Each generated
//! function runs compiled as the compiler emits it and with every captured
//! binding in a cell; the two must give the same log of observable steps,
//! answer and thrown value. A function that differs is reduced by deleting
//! nodes of its tree while it still differs. The short pass blocks; the
//! long one, which begins with it, is ignored and has its own hourly row.
#![cfg(debug_assertions)]
#[path = "capture_differential/grammar.rs"]
mod grammar;

use exact_js_compile::{compile_artifact_seeded, Seeds};
use exact_js_conformance::LocalHost;
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
use exact_js_vm_api::{CallOutcome, JsRealm, Limits, Shape};
use grammar::{Node, Unit};
use std::ops::Range;

/// The functions of one module.
const PACK: usize = 16;

fn parses(source: &str) -> bool {
    exact_js_syntax::parse(source, Mode::Module, &Default::default()).is_ok()
}

/// A line for each unit of `source` compiled with `seeds`, or why its
/// `main` gave none.
fn lines(source: &str, seeds: Seeds) -> Result<Vec<String>, String> {
    let module = exact_js_syntax::parse(source, Mode::Module, &Default::default())
        .map_err(|e| format!("parse: {e:?}"))?;
    let artifact =
        compile_artifact_seeded(&module, seeds).map_err(|e| format!("compile: {e:?}"))?;
    let code =
        Realm::verify_bytecode(&artifact.encode()).map_err(|e| format!("verify: {}", e.message))?;
    let limits = Limits {
        call_fuel: 4_000_000,
        ..Limits::default()
    };
    let mut realm = Realm::new(limits, Default::default());
    realm.load(code).map_err(|e| format!("load: {e:?}"))?;
    match realm.start_call("main", &[], &[], &Shape::String, &mut LocalHost) {
        CallOutcome::Settled(Ok(value)) => {
            let mut lines = value.text().lines().map(str::to_owned);
            if lines.next().as_deref() != Some("ok") {
                return Err(format!("main: {}", value.text()));
            }
            Ok(lines.collect())
        }
        other => Err(format!("main: {other:?}")),
    }
}

fn cells() -> Seeds {
    Seeds {
        cells: true,
        ..Seeds::default()
    }
}

/// What the unit gives in `form` and with cells, where they differ.
fn differs(unit: &Unit, form: Seeds) -> Option<(String, String)> {
    let source = grammar::module(&[unit.text(0)]);
    let (a, b) = (lines(&source, form), lines(&source, cells()));
    (a != b).then(|| (format!("{a:?}"), format!("{b:?}")))
}

/// Every list one deletion, or one construct replaced by its statements,
/// away from `nodes`.
fn edits(nodes: &[Node]) -> Vec<Vec<Node>> {
    let mut out = vec![];
    for (i, node) in nodes.iter().enumerate() {
        let with = |middle: Vec<Node>| [&nodes[..i], &middle[..], &nodes[i + 1..]].concat();
        out.push(with(vec![]));
        if let Node::Group(parts, close) = node {
            out.push(with(
                parts.iter().flat_map(|(_, body)| body.clone()).collect(),
            ));
            for (j, (_, body)) in parts.iter().enumerate() {
                for edited in edits(body) {
                    let mut parts = parts.clone();
                    parts[j].1 = edited;
                    out.push(with(vec![Node::Group(parts, close.clone())]));
                }
            }
        }
    }
    out
}

/// The unit with every node deleted that it differs without.
fn reduce(unit: &Unit, form: Seeds) -> Unit {
    let mut unit = unit.clone();
    'again: loop {
        for body in edits(&unit.body) {
            let smaller = Unit {
                body,
                ..unit.clone()
            };
            if differs(&smaller, form).is_some() {
                unit = smaller;
                continue 'again;
            }
        }
        return unit;
    }
}

/// A function the two forms differ on, reduced.
struct Found {
    seed: u64,
    text: String,
    readings: (String, String),
}

#[derive(Default)]
struct Tally {
    /// Functions generated, those the profile admits, and those of them
    /// whose module settled in both forms.
    generated: usize,
    admitted: usize,
    settled: usize,
    /// Which of `REACHED` an admitted function holds.
    reached: Vec<bool>,
    found: Vec<Found>,
}

/// Runs the functions of `seeds` in `form` and with cells, on `threads`
/// threads, and reduces at most `reduced` of those that differ.
fn differential(seeds: Range<u64>, form: Seeds, threads: u64, reduced: usize) -> Tally {
    let span = (seeds.end - seeds.start).div_ceil(threads);
    let parts: Vec<Tally> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|t| {
                let from = seeds.start + t * span;
                let to = (from + span).min(seeds.end);
                scope.spawn(move || compare(from..to, form))
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).collect()
    });
    let mut tally = Tally {
        reached: vec![false; REACHED.len()],
        ..Tally::default()
    };
    for part in parts {
        tally.generated += part.generated;
        tally.admitted += part.admitted;
        tally.settled += part.settled;
        for (all, one) in tally.reached.iter_mut().zip(&part.reached) {
            *all |= one;
        }
        tally.found.extend(part.found);
    }
    for found in tally.found.iter_mut().take(reduced) {
        let unit = reduce(&grammar::unit(found.seed), form);
        found.readings = differs(&unit, form).unwrap();
        found.text = unit.text(0);
    }
    tally
}

fn compare(seeds: Range<u64>, form: Seeds) -> Tally {
    let mut tally = Tally {
        reached: vec![false; REACHED.len()],
        ..Tally::default()
    };
    let mut admitted = vec![];
    for seed in seeds {
        let unit = grammar::unit(seed);
        tally.generated += 1;
        if parses(&grammar::module(&[unit.text(0)])) {
            let text = unit.text(0);
            for (reached, needle) in tally.reached.iter_mut().zip(REACHED) {
                *reached = *reached || text.contains(needle);
            }
            admitted.push((seed, unit));
        }
    }
    tally.admitted = admitted.len();
    for pack in admitted.chunks(PACK) {
        let texts: Vec<String> = pack
            .iter()
            .enumerate()
            .map(|(i, (_, u))| u.text(i))
            .collect();
        let source = grammar::module(&texts);
        let (a, b) = (lines(&source, form), lines(&source, cells()));
        if a.is_ok() && a == b {
            tally.settled += pack.len();
            continue;
        }
        // One function differs, or stops the module: each runs alone.
        for (seed, unit) in pack {
            let source = grammar::module(&[unit.text(0)]);
            let (a, b) = (lines(&source, form), lines(&source, cells()));
            tally.settled += usize::from(a.is_ok() && b.is_ok());
            if a != b {
                tally.found.push(Found {
                    seed: *seed,
                    text: unit.text(0),
                    readings: (format!("{a:?}"), format!("{b:?}")),
                });
            }
        }
    }
    tally
}

fn report(name: &str, tally: &Tally) {
    eprintln!(
        "{name}: {} functions generated, {} admitted, {} settled, {} differ",
        tally.generated,
        tally.admitted,
        tally.settled,
        tally.found.len()
    );
    for found in &tally.found {
        eprintln!(
            "seed {}: by value {} against cells {}\n{}",
            found.seed, found.readings.0, found.readings.1, found.text
        );
    }
}

/// What the grammar must reach in functions the profile admits.
const REACHED: &[&str] = &[
    "function h(x",
    "(x = ",
    "({ x }",
    "([x]",
    "...x",
    "var x = ",
    "var [x]",
    "var { x }",
    "for (var x of",
    "for (var x in",
    "for (var x = ",
    "function x()",
    "let x = ",
    "let x;",
    "const x = ",
    "class x ",
    "fs.push(() => x)][0]",
    "for (let x = ",
    "for (const x of",
    "for (let x in",
    "for (const [x] of",
    "f = fs.push(() => x), i",
    "catch (x)",
    "catch ({ x })",
    "catch ([x])",
    "x += 1;",
    "x++;",
    "[x] = [",
    "({ x } = ",
    "x ??= ",
    "ws.push(() => { x = ",
    "= ws.push(",
    "arguments[0] = ",
    "for (x of",
    "for (x in",
    "for ([x] of",
    "function () { return x; }",
    "(() => () => x)()",
    "fs.push(r",
    "get v() { return x; }",
    "static s = () => x;",
    "yield x;",
    "typeof x",
    "(a = () => x) => a",
    "switch (",
    "} finally {",
    "break L",
    "continue;",
    "(function () {",
    "[...(function* () {",
    "function* h(",
    "async function h(",
    "const h = async (",
    "await null;",
    "set h(",
    "get h()",
    "static {",
    "constructor(",
    "const h = (",
    "const o = { h(",
    "function outer() { let x = 1;",
    "static { fs.push(() => x); }",
    "fs.push(() => x)] = [];",
    "= fs.push(() => x), x = ",
    ": for (let x = ",
    "continue L",
    "for await (const x of",
    "[x = ",
    "({ x = ",
    "[...x] = [",
    "{ k: [x = ",
    "function x() { return show(x); }",
    "(function x() { return () => typeof x; })()",
    "function x() { try { x = 1; }",
    "while (n",
    "} while (++d",
    "async function* h(",
    "class K extends B {",
    "let t0",
    "fs.push(() => t0);",
    "\nt0 = ",
];

fn clean(name: &str, tally: &Tally) {
    report(name, tally);
    assert!(
        tally.found.is_empty(),
        "{} functions differ",
        tally.found.len()
    );
    // The profile admits most of what is generated, and nearly every
    // admitted function settles.
    assert!(2 * tally.admitted >= tally.generated, "{}", tally.admitted);
    assert!(
        100 * tally.settled >= 99 * tally.admitted,
        "{}",
        tally.settled
    );
    let missing: Vec<_> = REACHED
        .iter()
        .zip(&tally.reached)
        .filter(|(_, reached)| !**reached)
        .collect();
    assert!(missing.is_empty(), "never generated: {missing:?}");
}

fn threads() -> u64 {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(8) as u64)
}

/// The short pass, which blocks: the generated functions of the first
/// seeds give with captures by value what they give with cells.
#[test]
fn generated_captures_by_value_match_cells() {
    clean(
        "captures",
        &differential(0..SHORT, Seeds::default(), threads(), 8),
    );
}

/// The long pass, hourly.
#[test]
#[ignore = "the long pass has its own hourly row"]
fn generated_captures_by_value_match_cells_at_length() {
    clean(
        "captures at length",
        &differential(0..LONG, Seeds::default(), threads(), 8),
    );
}

/// The seed that holds by value a parameter its function's body declares
/// again is refused: the two forms differ on generated functions, and each
/// of those, reduced, declares `x` again. The plainest such program is
/// among what the seed breaks.
#[test]
fn seeded_a_redeclared_parameter_held_by_value_is_refused() {
    let redeclared = Seeds {
        redeclared_values: true,
        ..Seeds::default()
    };
    let tally = differential(0..SEEDED, redeclared, threads(), 8);
    report("a redeclared parameter by value", &tally);
    assert!(tally.found.len() >= 20, "{}", tally.found.len());
    for found in tally.found.iter().take(8) {
        let again = [
            "var x",
            "var [x]",
            "var { x }",
            "for (var x",
            "function x()",
        ];
        assert!(
            again.iter().any(|d| found.text.contains(d)),
            "{}",
            found.text
        );
    }
    let source = "function f(a) { const g = () => a; var a = 2; return g(); }
export async function main() { return 'ok\\n' + f(1); }";
    assert_eq!(lines(source, Seeds::default()), Ok(vec!["2".to_owned()]));
    assert_eq!(lines(source, cells()), Ok(vec!["2".to_owned()]));
    assert_eq!(lines(source, redeclared), Ok(vec!["1".to_owned()]));
}

/// The functions of the short pass, of the seeded pass and of the long one.
const SHORT: u64 = 400;
const SEEDED: u64 = 2_000;
const LONG: u64 = 200_000;
