//! The comparison round's two commands. `check` is the author's only tool:
//! it compiles a candidate and prints the compiler's own diagnostics and
//! nothing of the task. `grade` is the hidden grader, run by the driver
//! after the author is done.
//!
//! ```sh
//! surface_compare check <contract|tsx> <file>
//! surface_compare grade <task_dir> <contract|tsx> <file>
//! ```
//!
//! Each prints one JSON object. `check` exits 1 when the candidate is
//! refused; `grade` exits 1 when the candidate fails; both exit 2 on a
//! usage or input error.

use contract::CompileError;
use contract_syntax::File;
use serde_json::{json, Value};
use std::path::Path;
use surface_compare::grade::{self, Task, COMPILES};
use surface_compare::{compile, compile_tsx, front_end, structure};

const USAGE: &str = "usage: surface_compare check <contract|tsx> <file>\n       surface_compare grade <task_dir> <contract|tsx> <file>";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        ["check", surface, file] => read(file).and_then(|text| check(surface, &text)),
        ["grade", task, surface, file] => read(file).and_then(|text| grade(task, surface, &text)),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok((ok, out)) => {
            println!("{out}");
            std::process::exit(if ok { 0 } else { 1 });
        }
        Err(e) => {
            eprintln!("surface_compare: {e}");
            std::process::exit(2);
        }
    }
}

fn read(file: &str) -> Result<String, String> {
    std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))
}

fn diagnostic(e: &CompileError) -> Value {
    json!({"id": e.id, "line": e.span.line, "col": e.span.col, "message": e.message})
}

/// Compile in the named surface; every refusal, in that surface's words.
fn check(surface: &str, text: &str) -> Result<(bool, Value), String> {
    let built = match surface {
        "contract" => compile::compile_contract(text),
        "tsx" => compile_tsx(text),
        other => return Err(format!("unknown surface `{other}`: write `contract` or `tsx`")),
    };
    let diagnostics: Vec<Value> = match &built {
        Ok(_) => Vec::new(),
        Err(all) => all.iter().map(diagnostic).collect(),
    };
    Ok((built.is_ok(), json!({"ok": built.is_ok(), "diagnostics": diagnostics})))
}

/// The syntax tree both surfaces lower to, or the reader's refusal.
fn tree(surface: &str, text: &str) -> Result<Result<File, CompileError>, String> {
    match surface {
        "contract" => Ok(contract_syntax::parse(text).map_err(CompileError::from)),
        "tsx" => Ok(front_end(text)),
        other => Err(format!("unknown surface `{other}`: write `contract` or `tsx`")),
    }
}

/// Grade a candidate against the task's hidden checks: whether it
/// compiles, whether its behaviour passes, whether its structure does.
fn grade(task_dir: &str, surface: &str, text: &str) -> Result<(bool, Value), String> {
    let task = Task::load(Path::new(task_dir))?;
    let file = match tree(surface, text)? {
        Ok(file) => file,
        Err(e) => {
            let error = vec![format!("{}: {}", e.id, e.message)];
            let out = json!({"compiled": false, "behaviour": false, "structure": false,
                "passed": false, "error": error});
            return Ok((false, out));
        }
    };
    let outcome = grade::grade_candidate(&file, &task)?;
    let compiled = !outcome.failures.iter().any(|f| f.test == COMPILES);
    let structured = !outcome.failures.iter().any(|f| f.test == structure::TEST);
    let behaved = compiled && outcome.failures.iter().all(|f| f.test == structure::TEST);
    let passed = outcome.failures.is_empty();
    let error: Vec<String> = (outcome.failures.iter())
        .map(|f| format!("{} (line {}): {}", f.test, f.line, f.reason))
        .collect();
    let out = json!({"compiled": compiled, "behaviour": behaved, "structure": structured,
        "passed": passed, "error": error});
    Ok((passed, out))
}
