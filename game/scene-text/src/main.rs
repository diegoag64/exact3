//! `scene-check <description> <content dir>`: checks every `.scene` file of a
//! directory against an authoring description, prints every refusal, and exits
//! with 1 when there is one and 2 when it could not read its inputs.

#![forbid(unsafe_code)]

use exact_game_scene_text::{check, Desc, Diagnostic, Pos};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [description, dir] = &args[..] else {
        eprintln!("usage: scene-check <description> <content dir>");
        return ExitCode::from(2);
    };
    let bytes = match std::fs::read(description) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("{description}: {e}");
            return ExitCode::from(2);
        }
    };
    let desc = match Desc::read(&bytes) {
        Ok(desc) => desc,
        Err(fault) => {
            let file = description.clone();
            println!(
                "{}",
                Diagnostic {
                    file,
                    pos: Pos { line: 1, col: 1 },
                    fault
                }
            );
            return ExitCode::from(1);
        }
    };
    let mut files = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!("{dir}: {e}");
            return ExitCode::from(2);
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "scene") {
            match std::fs::read_to_string(&path) {
                Ok(text) => files.push((path.display().to_string(), text)),
                Err(e) => {
                    eprintln!("{}: {e}", path.display());
                    return ExitCode::from(2);
                }
            }
        }
    }
    let verdict = check(&desc, &files);
    if verdict.diagnostics.is_empty() {
        println!(
            "{} files checked against description {:#018x}: no refusal",
            files.len(),
            verdict.digest
        );
        return ExitCode::SUCCESS;
    }
    println!("{}", verdict.report());
    ExitCode::from(1)
}
