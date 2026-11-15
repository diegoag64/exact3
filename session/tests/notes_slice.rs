//! Acceptance A: the notes slice over a client of a session on a Unix socket holds exactly
//! as it does over the interim engine directly. The seeds of the transport live here too.
mod support;

use exact_engine_slice::Report;
use support::{app, interim, Scratch};

/// Each step's name, whether it holds, and the observations that failed.
fn outcomes(report: &Report) -> Vec<(String, bool, Vec<String>)> {
    let names = |o: &exact_engine_slice::Outcome| o.failed.iter().map(|f| f.0.clone()).collect();
    report
        .0
        .iter()
        .map(|o| (o.name.clone(), o.holds, names(o)))
        .collect()
}

#[test]
fn notes_slice() {
    let direct = exact_engine_slice::run(&mut interim(), &app()).expect("slice.toml reads");
    let scratch = Scratch::new("slice");
    let mut client = scratch.session();
    let report = exact_engine_slice::run(&mut client, &app()).expect("slice.toml reads");
    support::print(&report);
    let failures = report.failures();
    assert!(failures.is_empty(), "{failures:#?}");
    assert_eq!(outcomes(&report), outcomes(&direct));
    assert_eq!(client.refusals(), []);
    let holding = report.0.iter().filter(|o| o.failed.is_empty()).count();
    assert_eq!((holding, report.0.len() - holding), (28, 2));
}

/// The carrier delivers a post after the request behind it: the session refuses the
/// request that arrives early, and the step that posted both fails where it posts.
#[test]
fn seeded_the_transport_delivers_two_requests_out_of_order() {
    let scratch = Scratch::new("reorder");
    let mut client = scratch.through(support::Seed::Reorders);
    let report = exact_engine_slice::run(&mut client, &app()).expect("slice.toml reads");
    let wrong: Vec<_> = report.0.iter().filter(|o| o.wrong().is_some()).collect();
    assert_eq!(
        wrong
            .first()
            .map(|o| (o.name.as_str(), o.failed[0].0.as_str())),
        Some(("type and save, posted together, run in order", "do"))
    );
    let codes: Vec<_> = client.refusals().iter().map(|r| r.code).collect();
    assert!(
        codes.contains(&exact_session_api::Code::OutOfOrder),
        "{codes:?}"
    );
}
