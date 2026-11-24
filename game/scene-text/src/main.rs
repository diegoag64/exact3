//! `scene-check <description> <content dir> [--bake <bundle>]`: checks every
//! `.scene` file of a directory against an authoring description, prints every
//! refusal, and exits with 1 when there is one and 2 when it could not read its
//! inputs; with `--bake` and no refusal, writes the bundle and its digest, and
//! beside it `<bundle>.keys`, its key texts.

#![forbid(unsafe_code)]

use exact_game_core::data::{encode, Hasher};
use exact_game_scene_text::{bake, check, Desc, Diagnostic, PartKind, Pos};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (description, dir, out) = match &args[..] {
        [description, dir] => (description, dir, None),
        [description, dir, flag, out] if flag == "--bake" => (description, dir, Some(out)),
        _ => {
            eprintln!("usage: scene-check <description> <content dir> [--bake <bundle>]");
            return ExitCode::from(2);
        }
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
    let baked = out.filter(|_| verdict.diagnostics.is_empty());
    if let Some((out, bundle)) = baked.map(|out| (out, bake(&desc, &verdict))) {
        let bundle = match bundle {
            Ok(bundle) => bundle,
            Err(why) => {
                println!("{out}: {why}");
                return ExitCode::from(1);
            }
        };
        let (bytes, mut digest) = (encode(&bundle), Hasher::new());
        digest.bytes(&bytes);
        if let Err(e) = std::fs::write(out, &bytes) {
            eprintln!("{out}: {e}");
            return ExitCode::from(2);
        }
        println!("bundle {:#018x}, {} bytes", digest.finish(), bytes.len());
        // The key texts beside the bundle, out of its digest (LLP 1183.004 K17).
        let texts = verdict.parts.iter().flat_map(|p| match p.kind {
            PartKind::Table => p.rows.iter().map(|(k, _)| k.as_str()).collect(),
            PartKind::Scene => p.paths.iter().map(String::as_str).collect(),
            PartKind::Prefab => Vec::new(),
        });
        let keys = format!("{out}.keys");
        if let Err(e) = std::fs::write(&keys, exact_game_scene::key_texts(texts)) {
            eprintln!("{keys}: {e}");
            return ExitCode::from(2);
        }
    }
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
