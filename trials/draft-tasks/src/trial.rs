//! One trial: an author command is given the guide and a brief, its program
//! is built and run against the hidden acceptance script, and on failure it
//! is shown what a person would see, up to three repairs.

use crate::accept::{self, Verdict};
use crate::draft::{self, Seed};
use crate::run::{attempt, Attempt};
use crate::tasks::{guide_for, Arm, Guide, Task};
use serde_json::{json, Value};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

/// Where trials' directories go: `DRAFT_TASKS_SCRATCH`, else the system's temporary directory.
pub fn scratch_base() -> PathBuf {
    std::env::var_os("DRAFT_TASKS_SCRATCH")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("draft-tasks"))
}
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Repairs after the first attempt.
pub const REPAIRS: usize = 3;

const ASK: &str = "Reply with the complete program, the whole of `app.contract`, in one ```contract block, and nothing else.";

/// The first prompt.
pub fn first_prompt(arm: Arm, task: &Task) -> Result<String, String> {
    first_prompt_for(arm, Guide::Full, task)
}

pub fn first_prompt_for(arm: Arm, condition: Guide, task: &Task) -> Result<String, String> {
    Ok(format!("{}\n\n---\n\n# Your task\n\n{}\n{ASK}\n", guide_for(arm, condition)?, task.brief))
}

/// A repair's prompt: the same, the last program, and what happened to it.
pub fn repair_prompt(arm: Arm, task: &Task, program: &str, happened: &str) -> Result<String, String> {
    repair_prompt_for(arm, Guide::Full, task, program, happened)
}

pub fn repair_prompt_for(arm: Arm, condition: Guide, task: &Task, program: &str, happened: &str) -> Result<String, String> {
    Ok(format!(
        "{}\n\n---\n\n# Your task\n\n{}\n---\n\n# Your program\n\n```contract\n{}```\n\n# What happened\n\n{}\nCorrect the program. {ASK}\n",
        guide_for(arm, condition)?,
        task.brief,
        program,
        happened
    ))
}

/// The program in an author's reply: its first fenced block, else all of it.
pub fn program_of(reply: &str) -> String {
    let mut lines = reply.lines();
    let mut out = String::new();
    while let Some(l) = lines.next() {
        if l.trim_start().starts_with("```") {
            for b in lines.by_ref() {
                if b.trim_start().starts_with("```") {
                    return out;
                }
                out.push_str(b);
                out.push('\n');
            }
            return out;
        }
    }
    let mut all = reply.to_string();
    if !all.ends_with('\n') {
        all.push('\n');
    }
    all
}

/// The reply to `prompt`; record the PID before any outcome, including refusal.
fn author(command: &str, prompt: &str, cwd: &Path, seed: &str, n: usize, pids: &mut Vec<u32>) -> Result<String, String> {
    use std::os::unix::process::CommandExt as _;
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(cwd)
        .env("DRAFT_TASKS_SEED", seed)
        .env("DRAFT_TASKS_ATTEMPT", n.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("cannot start the author command: {e}"))?;
    let pid = child.id();
    pids.push(pid);
    eprintln!("draft-tasks: attempt {n}: author pid {pid}");
    let read = |mut pipe: Box<dyn std::io::Read + Send>| std::thread::spawn(move || { let mut out = Vec::new(); pipe.read_to_end(&mut out).map(|_| out) });
    let stdout = read(Box::new(child.stdout.take().expect("piped")));
    let stderr = read(Box::new(child.stderr.take().expect("piped")));
    let mut stdin = child.stdin.take().expect("piped");
    let text = prompt.to_string();
    let writer = std::thread::spawn(move || stdin.write_all(text.as_bytes()));
    let limit = std::env::var("DRAFT_TASKS_TIMEOUT_S")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(900u64);
    let start = Instant::now();
    let status = loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break child.wait().map_err(|e| e.to_string())?;
        }
        if start.elapsed() > Duration::from_secs(limit) {
            // The author's process group, which this harness started.
            let _ = Command::new("kill").args(["-TERM", &format!("-{pid}")]).status();
            let _ = child.wait();
            return Err(format!("the author command ran past {limit} s (pid {pid}); stopped"));
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let _ = writer.join();
    let output = stdout.join().map_err(|_| "author stdout reader failed")?.map_err(|e| e.to_string())?;
    let errors = stderr.join().map_err(|_| "author stderr reader failed")?.map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!(
            "the author command failed ({}): {}",
            status,
            String::from_utf8_lossy(&errors).lines().last().unwrap_or("")
        ));
    }
    let reply = String::from_utf8_lossy(&output).into_owned();
    if reply.trim().is_empty() {
        return Err("the author command wrote nothing".into());
    }
    Ok(reply)
}

/// A fresh directory for one trial.
fn scratch(base: &Path, arm: Arm, task: &Task, seed: &str) -> Result<PathBuf, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = base.join(format!("{}-{}-{seed}-{}-{stamp}", arm.name(), task.id, std::process::id()));
    for sub in ["author", "build"] {
        std::fs::create_dir_all(dir.join(sub)).map_err(|e| e.to_string())?;
    }
    Ok(dir)
}

/// Why an acceptance failure happened, as far as a mechanism can say.
pub fn cause(arm: Arm, task: &Task, program: &str, failure: &accept::Failure) -> Value {
    // Under the other arm's rule, does the script pass?
    let other = match arm {
        Arm::S | Arm::E => draft::rewrite(program, Seed::None).ok(),
        Arm::D => draft::plain(program).ok(),
    };
    let counterfactual = other.map(|p| matches!(accept::run(&p, &task.accept, &task.answers), Ok(Verdict::Pass)));
    // In S: does the first half's scan flag an action the failing test reached?
    let scan = match arm {
        Arm::S | Arm::E => Some(scan_reached(program, failure)),
        Arm::D => None,
    };
    let rw = counterfactual == Some(true) || scan == Some(true);
    json!({
        "cause": if rw { "read-after-write" } else { "other" },
        "counterfactual_pass": counterfactual,
        "scan_flag": scan,
    })
}

/// Whether an action the scan flags with a read that could differ ran
/// before the failing step: a probe inserted first in it shows.
fn scan_reached(program: &str, failure: &accept::Failure) -> bool {
    let Ok(acts) = draft_reads::population::walk_text(program, draft_reads::analysis::Seed::None) else {
        return false;
    };
    let Ok(file) = contract_syntax::parse_source(program, 0) else {
        return false;
    };
    let script = failure_script(&failure.steps);
    acts.iter()
        .filter(|a| a.found.flags.iter().any(|f| f.could_differ()))
        .any(|a| {
            draft_reads::rewrite::probe(program, &file, &a.component, &a.name)
                .and_then(|probed| accept::observe(&probed, &script).ok())
                .is_some_and(|seen| seen.iter().any(|l| l.contains("dr4ft-probe")))
        })
}

/// The failing test's steps before its failing line, as a script of its own.
fn failure_script(steps: &str) -> String {
    let mut lines: Vec<&str> = steps.lines().collect();
    lines.pop();
    lines.join("\n") + "\n"
}

/// Run one trial and return its line.
/// `base` holds the trial's fresh directory.
pub fn run(arm: Arm, task: &Task, seed: &str, command: &str, label: Option<&str>, base: &Path) -> Result<Value, String> {
    run_with_guide(arm, Guide::Full, task, seed, command, label, base)
}

pub fn run_with_guide(arm: Arm, condition: Guide, task: &Task, seed: &str, command: &str, label: Option<&str>, base: &Path) -> Result<Value, String> {
    let dir = scratch(base, arm, task, seed)?;
    eprintln!("draft-tasks: scratch {}", dir.display());
    let started = Instant::now();
    let mut prompt = first_prompt_for(arm, condition, task)?;
    let (mut failures, mut pids) = (Vec::new(), Vec::new());
    let (mut outcome, mut cannot, mut attempts) = ("fail", Value::Null, 0);
    let mut author_error = Value::Null;
    for n in 1..=REPAIRS + 1 {
        std::fs::write(dir.join(format!("prompt-{n}.txt")), &prompt).map_err(|e| e.to_string())?;
        let reply = match author(command, &prompt, &dir.join("author"), seed, n, &mut pids) {
            Ok(r) => r,
            Err(why) => {
                outcome = "author-failed";
                author_error = json!(why);
                break;
            }
        };
        attempts = n;
        std::fs::write(dir.join(format!("reply-{n}.txt")), &reply).map_err(|e| e.to_string())?;
        let program = program_of(&reply);
        std::fs::write(dir.join(format!("program-{n}.contract")), &program).map_err(|e| e.to_string())?;
        let happened = match attempt(&dir.join("build"), arm, task, &program)? {
            Attempt::Ran(_, Verdict::Pass) => {
                outcome = "pass";
                break;
            }
            Attempt::CannotRun(why) => {
                outcome = "cannot-run";
                cannot = json!(why);
                break;
            }
            Attempt::Refused(built) => {
                let cause = if arm == Arm::E && built.ids.iter().any(|id| id == crate::compile::READ_AFTER_ASSIGN) { "read-after-write" } else { "other" };
                failures.push(json!({"attempt": n, "kind": "compile", "cause": cause, "ids": built.ids, "shown": built.output}));
                format!("The compiler refused the program:\n\n{}", built.output)
            }
            Attempt::Ran(built, Verdict::Fail(f)) => {
                let mut row = cause(arm, task, &program, &f);
                row["attempt"] = json!(n);
                row["kind"] = json!("accept");
                row["ids"] = json!(built.ids);
                row["shown"] = json!(f.shown());
                failures.push(row);
                let warned = if built.output.trim().is_empty() {
                    String::new()
                } else {
                    format!("The compiler printed:\n\n{}\n", built.output)
                };
                format!("{warned}{}", f.shown())
            }
        };
        std::fs::write(dir.join(format!("happened-{n}.txt")), &happened).map_err(|e| e.to_string())?;
        prompt = repair_prompt_for(arm, condition, task, &program, &happened)?;
    }
    Ok(json!({
        "condition": condition.name(),
        "arm": arm.name(),
        "task": task.id,
        "kind": task.kind.name(),
        "seed": seed,
        "author": label,
        "attempts": attempts,
        "pass_first": outcome == "pass" && attempts == 1,
        "pass": outcome == "pass",
        "outcome": outcome,
        "cannot_run": cannot,
        "author_error": author_error,
        "failures": failures,
        "author_pids": pids,
        "seconds": (started.elapsed().as_secs_f64() * 10.0).round() / 10.0,
    }))
}
