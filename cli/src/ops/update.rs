use exact_diag::{ids, Applicability, Diagnostic, Fix};
use exact_op::{Outcome, Request};
use std::path::PathBuf;

pub fn run(request: &Request) -> Outcome {
    let result = std::env::var_os("EXACT_TOOLCHAIN_ORIGIN")
        .map(PathBuf::from)
        .ok_or_else(|| exact_toolchain::Refusal {
            code: "toolchain.offline",
            reason: "set EXACT_TOOLCHAIN_ORIGIN to a directory origin".into(),
        })
        .and_then(|origin| exact_toolchain::update(&request.cwd, &origin, request.flag("check")));
    match result {
        Ok(update) => Outcome::new(serde_json::json!(update), update.text()),
        Err(error) => Outcome::refused(vec![Diagnostic::new(ids::CLI_INTERNAL, error.to_string())
            .lost("The toolchain pin is unchanged.")
            .fix(Fix::command(
                "Check the origin after repairing the reported input",
                Applicability::None,
                ["exact", "update", "--check"],
            ))]),
    }
}
