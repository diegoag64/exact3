//! `verify` as the resident session serves it (LLP 1172.025 A8): the walk on the session
//! process's own compiler and engine, from launch, over the app's source as it is when asked.
//! It is given the app's directory and the bound, nothing of the session's state, so it
//! cannot move the session's checkpoint. Each false claim is a `verify.false` finding.
use crate::{verify, Options, Refusal, BUDGET, DEPTH};
use exact_diag::{ids, Applicability, Diagnostic, Fix, Id};
use exact_session::api::OpenVerdict;
use serde_json::Value;
use std::path::Path;

fn explained(id: Id, message: impl Into<String>) -> Diagnostic {
    let title = format!("Read the rule for {}", id.name);
    let fix = Fix::command(title, Applicability::None, ["exact", "explain", id.name]);
    Diagnostic::new(id, message).fix(fix)
}

/// The [`exact_session::Verifier`] `exact-session` links.
/// Where a panic ends the process (a release build), the walk runs in a child
/// `exact-session`, so that a panic in it is a false claim and this session answers on.
pub fn served(app: &Path, depth: Option<u32>, states: Option<u64>) -> OpenVerdict {
    if cfg!(panic = "abort") && std::env::var_os(crate::child::JOURNAL).is_none() {
        return match crate::child::served(app, depth, states) {
            Ok(verdict) => verdict,
            Err(why) => receipt(Err(Refusal::Failed(why))),
        };
    }
    let options = Options {
        depth: depth.unwrap_or(DEPTH),
        budget: states.unwrap_or(BUDGET),
        seed: seeded(),
        ..Options::default()
    };
    receipt(verify(app, &options, exact_session::built_carrier(), None))
}

/// A named fault for the checks that must refuse it (LLP 1177.010 W1).
pub const SEED: &str = "EXACT_VERIFY_SEED";

fn seeded() -> Option<crate::Seed> {
    let named = std::env::var(SEED).ok()?;
    match named.as_str() {
        "restores-panic" => Some(crate::Seed::RestoresPanic),
        "request-skips-presentation" if cfg!(debug_assertions) => {
            Some(crate::Seed::RequestSkipsPresentation)
        }
        "call-skips-later-cancelled" if cfg!(debug_assertions) => {
            Some(crate::Seed::CallSkipsLaterCancelled)
        }
        "request-stops-at-first-failure" if cfg!(debug_assertions) => {
            Some(crate::Seed::RequestStopsAtFirstFailure)
        }
        "request-wrong-failure-word" if cfg!(debug_assertions) => {
            Some(crate::Seed::RequestWrongFailureWord)
        }
        "result-redirects-duplicate" if cfg!(debug_assertions) => {
            Some(crate::Seed::ResultRedirectsDuplicate)
        }
        "termination-omits-render" if cfg!(debug_assertions) => {
            Some(crate::Seed::TerminationOmitsRender)
        }
        "termination-drops-warning" if cfg!(debug_assertions) => {
            Some(crate::Seed::TerminationDropsWarning)
        }
        "scene-skips-unread" if cfg!(debug_assertions) => Some(crate::Seed::SceneSkipsUnread),
        "timer-skips-deadline" if cfg!(debug_assertions) => Some(crate::Seed::TimerSkipsDeadline),
        "url-uses-live" if cfg!(debug_assertions) => Some(crate::Seed::UrlUsesLive),
        _ => None,
    }
}

/// The verdict a handle keeps for a receipt, or for why there is none.
pub fn receipt(made: Result<crate::api::Receipt, Refusal>) -> OpenVerdict {
    let refused = |finding: Diagnostic| OpenVerdict {
        result: Value::Null,
        text: String::new(),
        findings: vec![finding.lost("Nothing ran.")],
    };
    let receipt = match made {
        Ok(receipt) => receipt,
        Err(Refusal::NoApp(why)) => return refused(explained(ids::SESSION_NO_APP, why)),
        Err(Refusal::Failed(why)) => {
            let argv = ["exact", "version", "--json"];
            let fix = Fix::command("Report this defect", Applicability::None, argv);
            let failed = Diagnostic::new(ids::CLI_INTERNAL, format!("verify failed: {why}"));
            return refused(failed.fix(fix));
        }
    };
    let result = serde_json::to_value(&receipt).unwrap_or(Value::Null);
    let claims = ["claims", "properties"]
        .into_iter()
        .flat_map(|k| result[k].as_array().into_iter().flatten());
    let findings = claims
        .filter(|c| c["verdict"] == "false")
        .map(|claim| {
            let (fact, detail) = (claim["fact"].as_str(), claim["detail"].as_str());
            let (fact, detail) = (fact.unwrap_or_default(), detail.unwrap_or_default());
            let c = &claim["counterexample"];
            let inputs: Vec<&str> =
                (c["inputs"].as_array().into_iter().flatten()).filter_map(Value::as_str).collect();
            let checkpoint = c["checkpoint"].as_str().unwrap_or_default();
            let at = format!("{} -> checkpoint {checkpoint}", inputs.join("; "));
            explained(ids::VERIFY_FALSE, format!("{fact} does not hold: {detail}"))
                .lost("The app is not verified, hostless.")
                .actual(at)
        })
        .collect();
    OpenVerdict { text: receipt.to_string(), result, findings }
}
