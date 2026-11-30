//! Module wrapping and `hermesc` `.hbc` compilation with ES6 block scoping
//! (`-Xes6-block-scoping`) and runaway watchdog checks (`-emit-async-break-check`).

use exact_hermes_sys::HERMESC_PATH;
use exact_js_api::RuntimeFault;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Compile a JavaScript script into Hermes `.hbc` bytecode using the paired `hermesc`.
pub(crate) fn compile_script_to_hbc(name: &str, js: &str) -> Result<Vec<u8>, RuntimeFault> {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("exact-hermesc-{pid}-{seq}"));
    std::fs::create_dir_all(&dir).map_err(|e| RuntimeFault::InvalidBytecode {
        detail: format!("create temp dir for {name}: {e}"),
    })?;
    let in_path = dir.join("input.js");
    let out_path = dir.join("output.hbc");
    let write_res = std::fs::write(&in_path, js);
    if let Err(e) = write_res {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(RuntimeFault::InvalidBytecode {
            detail: format!("write {name} source: {e}"),
        });
    }
    let output = Command::new(HERMESC_PATH)
        .args([
            "-O",
            "-emit-binary",
            "-Xes6-block-scoping",
            "-emit-async-break-check",
            "-out",
        ])
        .arg(&out_path)
        .arg(&in_path)
        .output();
    let res = match output {
        Ok(out) if out.status.success() => {
            std::fs::read(&out_path).map_err(|e| RuntimeFault::InvalidBytecode {
                detail: format!("read compiled {name}.hbc: {e}"),
            })
        }
        Ok(out) => Err(RuntimeFault::InvalidBytecode {
            detail: format!(
                "hermesc failed for {name}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        }),
        Err(e) => Err(RuntimeFault::InvalidBytecode {
            detail: format!("spawn hermesc ({HERMESC_PATH}): {e}"),
        }),
    };
    let _ = std::fs::remove_dir_all(&dir);
    res
}

/// Lower standalone ES module `export` declarations into an IIFE publishing
/// `globalThis.__exact_exports`. Pre-bundled scripts that already assign
/// `globalThis.__exact_exports` pass through unchanged.
pub(crate) fn wrap_module_for_hermes(source: &str) -> String {
    if source.contains("__exact_exports") && !has_top_level_export(source) {
        return source.to_string();
    }
    let mut lowered = String::with_capacity(source.len() + 256);
    let mut exports: Vec<String> = Vec::new();
    lowered.push_str("(function() {\n\"use strict\";\n");

    for line in source.lines() {
        let trimmed = line.trim_start();
        let indent = &line[..line.len() - trimmed.len()];
        if let Some(rest) = trimmed.strip_prefix("export ") {
            let rest = rest.trim_start();
            if let Some(decl) = rest
                .strip_prefix("const ")
                .or_else(|| rest.strip_prefix("let "))
                .or_else(|| rest.strip_prefix("var "))
            {
                if let Some(ident) = first_ident(decl) {
                    exports.push(ident.to_string());
                }
                lowered.push_str(indent);
                lowered.push_str(rest);
                lowered.push('\n');
                continue;
            }
            if let Some(decl) = rest.strip_prefix("async function ") {
                if let Some(ident) = first_ident(decl) {
                    exports.push(ident.to_string());
                }
                lowered.push_str(indent);
                lowered.push_str(rest);
                lowered.push('\n');
                continue;
            }
            if let Some(decl) = rest
                .strip_prefix("function ")
                .or_else(|| rest.strip_prefix("class "))
            {
                if let Some(ident) = first_ident(decl) {
                    exports.push(ident.to_string());
                }
                lowered.push_str(indent);
                lowered.push_str(rest);
                lowered.push('\n');
                continue;
            }
            if let Some(braced) = rest.strip_prefix('{') {
                if let Some(end) = braced.find('}') {
                    for part in braced[..end].split(',') {
                        let p = part.trim();
                        if !p.is_empty() {
                            exports.push(p.to_string());
                        }
                    }
                    continue;
                }
            }
        }
        lowered.push_str(line);
        lowered.push('\n');
    }

    lowered.push_str("globalThis.__exact_exports = { ");
    for (idx, exp) in exports.iter().enumerate() {
        if idx > 0 {
            lowered.push_str(", ");
        }
        if let Some((local, alias)) = exp.split_once(" as ") {
            lowered.push_str(alias.trim());
            lowered.push_str(": ");
            lowered.push_str(local.trim());
        } else {
            lowered.push_str(exp);
            lowered.push_str(": ");
            lowered.push_str(exp);
        }
    }
    lowered.push_str(" };\n})();\n");
    lowered
}

fn has_top_level_export(source: &str) -> bool {
    source
        .lines()
        .any(|line| line.trim_start().starts_with("export "))
}

fn first_ident(s: &str) -> Option<&str> {
    let trimmed = s.trim_start();
    let end = trimmed
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
        .unwrap_or(trimmed.len());
    if end == 0 {
        None
    } else {
        Some(&trimmed[..end])
    }
}
