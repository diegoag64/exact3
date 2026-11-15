use exact_op::{Outcome, Request, ENVELOPE_VERSION};
use serde_json::json;

pub fn run(_: &Request) -> Outcome {
    let verbs = crate::table::OPERATIONS.len();
    let diagnostics = exact_diag::ids::ALL.len();
    let result = json!({
        "tool": "exact",
        "version": crate::VERSION,
        "envelope": ENVELOPE_VERSION,
        "verbs": verbs,
        "diagnostics": diagnostics,
    });
    let text = format!(
        "exact {} (envelope {ENVELOPE_VERSION}; {verbs} verbs, {diagnostics} diagnostic ids)",
        crate::VERSION
    );
    Outcome::new(result, text)
}
