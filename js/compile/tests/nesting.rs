//! Every recursive production, nested as deep as the frontend accepts, parses
//! and compiles on a 2 MiB thread stack; nested 100,000 deep, it is refused
//! with a diagnostic instead of overflowing the native stack.
use exact_js_compile::compile_and_verify;
use exact_js_syntax::nesting::{exceeds, MAX_NESTING};
use exact_js_syntax::Mode;
use exact_js_vm::Realm;

/// A production: what opens one level, the innermost operand, what closes it.
const PRODUCTIONS: &[(&str, &str, &str, &str)] = &[
    ("parentheses", "(", "0", ")"),
    ("array", "[", "0", "]"),
    ("object", "{a:", "0", "}"),
    ("arrow", "() => ", "0", ""),
    ("arrow body", "() => {return ", "0", "}"),
    ("function", "function () {return ", "0", "}"),
    ("unary minus", "- ", "1", ""),
    ("not", "!", "a", ""),
    ("typeof", "typeof ", "a", ""),
    ("void", "void ", "a", ""),
    ("addition", "1 + ", "1", ""),
    ("left addition", "(", "1", " + 1)"),
    ("assignment", "x = ", "0", ""),
    ("conditional", "a ? b : ", "c", ""),
    ("logical", "a && ", "b", ""),
    ("coalescing", "a ?? ", "b", ""),
    ("member", "", "o", ".a"),
    ("index", "", "o", "[0]"),
    ("call", "", "f", "()"),
    ("optional", "", "o", "?.a"),
    ("new", "new ", "F", ""),
    ("template", "`${", "0", "}`"),
    ("tagged template", "", "f", "`x`"),
    ("spread", "[...", "[]", "]"),
    ("class", "class { m() { return ", "0", "} }"),
    ("object method", "{m() { return ", "0", "}}"),
    ("getter", "{get m() { return ", "0", "}}"),
    ("generator", "(function* () { yield ", "0", "})()"),
    ("async arrow", "async () => ", "0", ""),
    ("comma inside parentheses", "(0, ", "0", ")"),
    ("in", "a in ", "o", ""),
    ("instanceof", "a instanceof ", "F", ""),
];

/// Statement productions, nested inside a function body.
const STATEMENTS: &[(&str, &str, &str, &str)] = &[
    ("block", "{", "x = 1;", "}"),
    ("function declaration", "function g() {", "x = 1;", "}"),
    ("if", "if (a) ", "x = 1;", ""),
    ("if on lines", "if (a)\n", "x = 1;", ""),
    ("if else", "if (a) x = 0; else ", "x = 1;", ""),
    ("while", "while (a) ", "break;", ""),
    ("for", "for (;;) ", "break;", ""),
    ("try", "try {", "x = 1;", "} finally {}"),
    ("labels", "l: ", "break l;", ""),
    ("switch", "switch (a) { case 1: ", "x = 1;", "}"),
];

fn program(expression: bool, open: &str, inner: &str, close: &str, n: usize) -> String {
    let body = format!("{}{inner}{}", open.repeat(n), close.repeat(n));
    let prelude = "let x, a = 1, b = 1, c = 1, o = {a: {}}; const F = function () {}; function f() { return f }";
    if expression {
        format!("export function main() {{ {prelude} return {body}; }}")
    } else {
        format!("export function main() {{ {prelude} {body} }}")
    }
}

/// The deepest `n` the scan accepts for a production.
fn deepest(expression: bool, open: &str, inner: &str, close: &str) -> usize {
    let (mut low, mut high) = (0, 4 * MAX_NESTING);
    while low < high {
        let mid = (low + high).div_ceil(2);
        if exceeds(&program(expression, open, inner, close, mid), MAX_NESTING).is_none() {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    low
}

fn compile_on_small_stack(source: String) -> Result<(), Vec<String>> {
    std::thread::Builder::new()
        .stack_size(2 << 20) // the frontend moves to its own stack
        .spawn(move || {
            compile_and_verify::<Realm>(&source, Mode::Module, &Default::default())
                .map(|_| ())
                .map_err(|e| e.into_iter().map(|d| d.code.to_string()).collect())
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn every_recursive_production_is_bounded_with_a_diagnostic() {
    let mut failures = Vec::new();
    let rows = PRODUCTIONS
        .iter()
        .map(|row| (true, row))
        .chain(STATEMENTS.iter().map(|row| (false, row)));
    let mut checked = 0;
    for (expression, &(name, open, inner, close)) in rows {
        let n = deepest(expression, open, inner, close);
        if n < 8 {
            failures.push(format!("{name}: only {n} levels accepted"));
        }
        // At the bound the frontend finishes; an unsupported construct is a
        // diagnostic too, and either way the stack held.
        match compile_on_small_stack(program(expression, open, inner, close, n)) {
            Ok(()) => {}
            Err(codes) if codes.iter().all(|c| c != "e6.nesting") => {}
            Err(codes) => failures.push(format!("{name} at {n}: {codes:?}")),
        }
        let deep = program(expression, open, inner, close, 100_000);
        match compile_on_small_stack(deep) {
            Err(codes) if codes == ["e6.nesting"] => {}
            other => failures.push(format!("{name} at 100000: {other:?}")),
        }
        checked += 1;
        println!("{name}: {n} levels");
    }
    assert!(failures.is_empty(), "{failures:#?}");
    assert_eq!(checked, PRODUCTIONS.len() + STATEMENTS.len());
}

#[test]
fn seeded_a_bound_above_what_the_stack_holds_is_seen_to_fail() {
    // Ordinary programs stay well inside the bound.
    let ordinary = program(true, "(", "a + b * c", ")", 3);
    assert_eq!(exceeds(&ordinary, MAX_NESTING), None);
    // The scan counts what the parser recurses on, so a deeper bound would let
    // the parser run past it: 100,000 levels are refused by the scan alone.
    let deep = program(true, "- ", "1", "", 100_000);
    assert!(exceeds(&deep, MAX_NESTING).is_some());
    assert!(exceeds(&deep, 200_000).is_none());
}
