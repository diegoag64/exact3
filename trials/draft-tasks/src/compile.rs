//! The compiler, run as an author runs it: `contract build app.contract`
//! in the trial's directory, its diagnostics as it prints them.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The diagnostic arm D suppresses: today it says a read sees the value
/// from before the action, which the draft rule makes false.
pub const READ_AFTER_ASSIGN: &str = "analyze-read-after-assign";

/// One build of a program.
#[derive(Debug, Clone)]
pub struct Built {
    /// The compiler accepted it.
    pub ok: bool,
    /// What it printed on standard error, as the author is shown it.
    pub output: String,
    /// The diagnostic ids it printed, in order.
    pub ids: Vec<String>,
}

/// The compiler binary: `DRAFT_TASKS_CONTRACT`, else the repository's
/// release build.
pub fn binary() -> Result<PathBuf, String> {
    let p = match std::env::var_os("DRAFT_TASKS_CONTRACT") {
        Some(p) => PathBuf::from(p),
        None => draft_reads::population::root().join("target/release/contract"),
    };
    if p.is_file() {
        Ok(p)
    } else {
        Err(format!(
            "no compiler at {}: run `cargo build --release -p contract --bin contract` at the repository root, or set DRAFT_TASKS_CONTRACT",
            p.display()
        ))
    }
}

/// Build `text` as `app.contract` in `dir`. With `shown`, the excerpt lines
/// quote `shown` instead of `text` (the two have the same lines and
/// columns), and the read-after-assign diagnostic is dropped.
pub fn build(dir: &Path, text: &str, shown: Option<&str>) -> Result<Built, String> {
    std::fs::write(dir.join("app.contract"), text).map_err(|e| e.to_string())?;
    // S and D are retained experimental paths, not the current language.
    let (result, warnings) = contract::testing::compile_snapshot(text);
    let mut raw = String::new();
    for mut e in result.as_ref().err().cloned().into_iter().chain(warnings) {
        e.file = Some(dir.join("app.contract").into_boxed_path());
        for r in e.related.iter_mut() { r.file = Some(dir.join("app.contract")); }
        raw += &format!("{e}{}\n", contract::excerpt(&e));
    }
    raw = raw.replace(&format!("{}/", dir.display()), "");
    let plan = dir.join("app.plan");
    if let Ok(p) = &result { std::fs::write(&plan, p.encode()).map_err(|e| e.to_string())?; }
    else if plan.exists() { std::fs::remove_file(plan).map_err(|e| e.to_string())?; }
    let output = match shown {
        Some(author) => quote_author(&drop_diagnostic(&raw, READ_AFTER_ASSIGN), author),
        None => raw,
    };
    let ids = output
        .lines()
        .filter(|l| l.starts_with("app.contract:"))
        .filter_map(|l| Some(l.split_once('[')?.1.split_once(']')?.0.to_string()))
        .collect();
    Ok(Built {
        ok: result.is_ok(),
        output,
        ids,
    })
}

/// The output without each diagnostic of `id`: its first line and the
/// indented lines (excerpt, related notes) that follow it.
pub fn drop_diagnostic(output: &str, id: &str) -> String {
    let mut out = Vec::new();
    let mut skipping = false;
    let tag = format!(" warning [{id}] ");
    for l in output.lines() {
        if l.starts_with(' ') && skipping {
            continue;
        }
        skipping = l.starts_with("app.contract:") && l.contains(&tag);
        if !skipping {
            out.push(l);
        }
    }
    let mut s = out.join("\n");
    if !s.is_empty() {
        s.push('\n');
    }
    s
}

/// Each excerpt line (` 6 |     text`) quoting `author`'s line instead.
fn quote_author(output: &str, author: &str) -> String {
    let lines: Vec<&str> = author.lines().collect();
    let mut out = String::new();
    for l in output.lines() {
        let quoted = l.split_once(" | ").and_then(|(n, rest)| {
            let k: usize = n.trim().parse().ok()?;
            let own = lines.get(k.checked_sub(1)?)?;
            // A trimmed excerpt (`…`) is left as printed.
            (!rest.starts_with('…') && !rest.ends_with('…')).then(|| format!("{n} | {}", own.trim_end()))
        });
        out.push_str(quoted.as_deref().unwrap_or(l));
        out.push('\n');
    }
    out
}

/// Arm E uses the language compiler, with no diagnostic promotion.
pub fn build_e(dir: &Path, text: &str) -> Result<Built, String> {
    std::fs::write(dir.join("app.contract"), text).map_err(|e| e.to_string())?;
    let plan = dir.join("app.plan");
    if plan.exists() { std::fs::remove_file(plan).map_err(|e| e.to_string())?; }
    let out = Command::new(binary()?).args(["build", "app.contract", "-o", "app.plan"]).current_dir(dir).output().map_err(|e| e.to_string())?;
    let output = String::from_utf8_lossy(&out.stderr).into_owned();
    let ids = output.lines().filter(|l| l.starts_with("app.contract:")).filter_map(|l| Some(l.split_once('[')?.1.split_once(']')?.0.to_string())).collect();
    Ok(Built { ok: out.status.success(), output, ids })
}
