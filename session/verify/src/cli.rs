//! `exact verify`: the receipt for the app in the current directory, hostless. Each false
//! claim is a finding, with its counterexample's inputs as the commands that replay it.
use crate::{verify, Options, Refusal, BUDGET, DEPTH};
use exact_diag::{ids, Applicability, Diagnostic, Fix, Id};
use exact_op::{Next, Outcome, Request};
use serde_json::Value;

fn explained(id: Id, message: impl Into<String>) -> Diagnostic {
    let title = format!("Read the rule for {}", id.name);
    let fix = Fix::command(title, Applicability::None, ["exact", "explain", id.name]);
    Diagnostic::new(id, message).fix(fix)
}

pub fn run(request: &Request) -> Outcome {
    let app = request.cwd.clone();
    if !app.join("app.contract").is_file() {
        let message = "no app.contract in the current directory";
        let missing = explained(ids::SESSION_NO_APP, message).expected("an app directory");
        return Outcome::refused(vec![missing.lost("Nothing ran.")]);
    }
    let options = Options {
        depth: request.integer("depth").map_or(DEPTH, |d| d as u32),
        budget: request.integer("states").map_or(BUDGET, |n| n as u64),
        ..Options::default()
    };
    let receipt = match verify(&app, &options, exact_session::built_carrier(), None) {
        Ok(receipt) => receipt,
        Err(Refusal::NoApp(why)) => {
            let refused = explained(ids::SESSION_NO_APP, why).lost("Nothing ran.");
            return Outcome::refused(vec![refused]);
        }
        Err(Refusal::Failed(why)) => {
            let argv = ["exact", "version", "--json"];
            let fix = Fix::command("Report this defect", Applicability::None, argv);
            let failed = Diagnostic::new(ids::CLI_INTERNAL, format!("verify failed: {why}"));
            return Outcome::refused(vec![failed.fix(fix)]);
        }
    };
    let result = serde_json::to_value(&receipt).unwrap_or(Value::Null);
    let mut outcome = Outcome::new(result.clone(), receipt.to_string());
    let claims = result["claims"].as_array().cloned().unwrap_or_default();
    for claim in claims.iter().filter(|c| c["verdict"] == "false") {
        let (fact, detail) = (claim["fact"].as_str(), claim["detail"].as_str());
        let message =
            format!("{} does not hold: {}", fact.unwrap_or_default(), detail.unwrap_or_default());
        let c = &claim["counterexample"];
        let inputs: Vec<&str> =
            (c["inputs"].as_array().into_iter().flatten()).filter_map(Value::as_str).collect();
        let at = format!(
            "{} -> checkpoint {}",
            inputs.join("; "),
            c["checkpoint"].as_str().unwrap_or_default()
        );
        let finding = explained(ids::VERIFY_FALSE, message)
            .lost("The app is not verified, hostless.")
            .actual(at);
        outcome.findings.push(finding);
        // Each input the record names by test id is a command; one by node is not.
        let commands: Option<Vec<Vec<String>>> = (inputs.iter())
            .map(|i| match i.split_whitespace().collect::<Vec<_>>()[..] {
                ["open", url] => Some(vec!["exact".into(), "open".into(), url.into()]),
                ["press", "node", _] => None,
                ["press", id] => Some(vec!["exact".into(), "press".into(), id.into()]),
                ["back"] => Some(vec!["exact".into(), "back".into()]),
                _ => None,
            })
            .collect();
        for argv in commands.into_iter().flatten() {
            let why = format!(
                "replays the {} counterexample from launch, in a session with no other journal",
                fact.unwrap_or_default()
            );
            outcome.next.push(Next { argv, why, applicability: Applicability::None });
        }
    }
    outcome
}
