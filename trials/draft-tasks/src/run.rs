//! One program under one arm: built as its author sees it, then run
//! against a task's acceptance script.

use crate::accept::{self, Verdict};
use crate::compile;
use crate::draft::{self, Seed};
use crate::tasks::{Arm, Task};
use std::path::Path;

/// What happened to one attempt.
#[derive(Debug, Clone)]
pub enum Attempt {
    /// The compiler refused it; its output, as the author is shown it.
    Refused(compile::Built),
    /// It compiled; the acceptance script's verdict, and any warnings.
    Ran(compile::Built, Verdict),
    /// Arm D's rewrite cannot express it.
    CannotRun(String),
}

/// Build and run `program` under `arm` in `dir`.
pub fn attempt(dir: &Path, arm: Arm, task: &Task, program: &str) -> Result<Attempt, String> {
    attempt_seeded(dir, arm, task, program, Seed::None)
}

/// [`attempt`], with a fault seeded in arm D's rewrite.
pub fn attempt_seeded(dir: &Path, arm: Arm, task: &Task, program: &str, seed: Seed) -> Result<Attempt, String> {
    match arm {
        Arm::S | Arm::E => {
            let built = if arm == Arm::E { compile::build_e(dir, program)? } else { compile::build(dir, program, None)? };
            if !built.ok {
                return Ok(Attempt::Refused(built));
            }
            let v = accept::run(program, &task.accept, &task.answers)?;
            Ok(Attempt::Ran(built, v))
        }
        Arm::D => {
            // Diagnostics come from the program with `old(` blanked, which
            // has the author's lines and columns.
            let plain = match draft::plain(program) {
                Ok(p) => p,
                // A parse error: the compiler says it as it says any.
                Err(_) => program.to_string(),
            };
            let built = compile::build(dir, &plain, Some(program))?;
            if !built.ok {
                return Ok(Attempt::Refused(built));
            }
            let rewritten = match draft::rewrite(program, seed) {
                Ok(r) => r,
                Err(why) => return Ok(Attempt::CannotRun(why)),
            };
            match accept::run(&rewritten, &task.accept, &task.answers) {
                Ok(v) => Ok(Attempt::Ran(built, v)),
                // The author's program compiled; its rewrite did not.
                Err(why) => Ok(Attempt::CannotRun(format!("the rewrite does not compile: {}", why.lines().next().unwrap_or(""))))
            }
        }
    }
}
