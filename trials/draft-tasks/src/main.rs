use draft_tasks::tasks::{load, Arm, Guide};
use std::io::Read as _;

const USAGE: &str = "use:
  DRAFT_TASKS_AUTHOR='<command: prompt on stdin, program on stdout>' draft-tasks trial <S|D|E> <task> <seed>
  draft-tasks table [<trials.jsonl> …]   (standard input when no file is named)";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["trial", arm, task, seed] => trial(arm, task, seed),
        ["table", files @ ..] => table(files),
        _ => Err(USAGE.into()),
    };
    if let Err(e) = result {
        eprintln!("draft-tasks: {e}");
        std::process::exit(2);
    }
}

fn trial(arm: &str, task: &str, seed: &str) -> Result<(), String> {
    let command = std::env::var("DRAFT_TASKS_AUTHOR")
        .map_err(|_| format!("DRAFT_TASKS_AUTHOR is not set: it is the author command\n{USAGE}"))?;
    let condition = Guide::parse(&std::env::var("DRAFT_TASKS_GUIDE").unwrap_or_else(|_| "full".into()))?;
    let label = std::env::var("DRAFT_TASKS_AUTHOR_LABEL").ok();
    draft_tasks::compile::binary()?;
    let line = draft_tasks::trial::run_with_guide(Arm::parse(arm)?, condition, &load(task)?, seed, &command, label.as_deref(), &draft_tasks::trial::scratch_base())?;
    println!("{line}");
    Ok(())
}

fn table(files: &[&str]) -> Result<(), String> {
    let mut text = String::new();
    if files.is_empty() {
        std::io::stdin().read_to_string(&mut text).map_err(|e| e.to_string())?;
    }
    for f in files {
        text += &std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?;
    }
    let lines = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).map_err(|e| format!("a line that is not JSON: {e}")))
        .collect::<Result<Vec<serde_json::Value>, String>>()?;
    print!("{}", draft_tasks::table::table(&lines));
    Ok(())
}
