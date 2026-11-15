//! The slice runner's verdict on one step, against what the slice records for it.
use exact_engine_slice::Outcome;

fn outcome(holds: bool, fails: &str, failed: &[&str]) -> Outcome {
    Outcome {
        name: "step".into(),
        awaits: "a.rs:1".into(),
        holds,
        fails: fails.into(),
        failed: failed
            .iter()
            .map(|o| (o.to_string(), "seen".into()))
            .collect(),
    }
}

#[test]
fn a_holding_step_that_holds_is_right() {
    assert_eq!(outcome(true, "", &[]).wrong(), None);
}

#[test]
fn a_holding_step_that_fails_is_wrong() {
    assert!(outcome(true, "", &["url"]).wrong().is_some());
}

#[test]
fn an_awaiting_step_that_fails_where_recorded_is_right() {
    assert_eq!(outcome(false, "writes", &["writes"]).wrong(), None);
}

#[test]
fn an_awaiting_step_that_passes_says_to_flip_it() {
    let wrong = outcome(false, "writes", &[]).wrong().unwrap();
    assert!(
        wrong.contains("flip it to holds = true") && wrong.contains("a.rs:1"),
        "{wrong}"
    );
}

#[test]
fn an_awaiting_step_that_fails_elsewhere_is_wrong() {
    assert!(outcome(false, "writes", &["url"]).wrong().is_some());
    assert!(outcome(false, "writes", &["writes", "url"])
        .wrong()
        .is_some());
}
