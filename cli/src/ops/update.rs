use exact_diag::{catalog, ids, Applicability, Diagnostic, Fix};
use exact_op::{Outcome, Request};
use exact_toolchain::Refusal;
use std::path::PathBuf;

pub fn run(request: &Request) -> Outcome {
    let result = std::env::var_os("EXACT_TOOLCHAIN_ORIGIN")
        .map(PathBuf::from)
        .ok_or_else(|| Refusal {
            code: "toolchain.offline",
            reason: "set EXACT_TOOLCHAIN_ORIGIN to a directory origin".into(),
        })
        .and_then(|origin| exact_toolchain::update(&request.cwd, &origin, request.flag("check")));
    match result {
        Ok(update) => Outcome::new(serde_json::json!(update), update.text()),
        Err(error) => Outcome::refused(vec![finding(error)]),
    }
}

fn finding(error: Refusal) -> Diagnostic {
    let diagnostic = if let Some(entry) = catalog::find(error.code) {
        Diagnostic::new(entry.id, error.reason)
    } else {
        Diagnostic::new(ids::CLI_INTERNAL, error.to_string()).actual(error.code)
    };
    diagnostic
        .lost(if error.code == "toolchain.durability-uncertain" {
            "The new pin is visible. Its survival across a restart is uncertain."
        } else {
            "The toolchain pin is unchanged."
        })
        .fix(Fix::command(
            "Check the origin after repairing the reported input",
            Applicability::None,
            ["exact", "update", "--check"],
        ))
}
