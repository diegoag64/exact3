use exact_op::{Outcome, Request};
use serde_json::json;

pub fn run(request: &Request) -> Outcome {
    let Some(verb) = request.target.as_deref() else {
        return Outcome::new(
            json!({ "verb": null, "text": crate::help::top() }),
            crate::help::top(),
        );
    };
    match crate::operation(verb) {
        Some(op) => {
            let text = crate::help::verb(op);
            Outcome::new(json!({ "verb": op.verb, "text": text }), text)
        }
        None => {
            let (line, at) = super::target_at(request);
            Outcome::refused(vec![crate::parse::unknown_verb(
                &crate::grammar(),
                &line,
                at,
            )])
        }
    }
}
