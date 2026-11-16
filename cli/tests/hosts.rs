//! A session verb's host is optional (LLP 1172.025 A2a): with none it acts on the session's
//! own engine, a host its row lists is read as one, and any other is refused by name.
use exact_cli::parse::{parse, Grammar};
use exact_cli::spec::{Cancellation, OpSpec, Progress, TargetSpec};
use exact_diag::Applicability;
use exact_op::{Outcome, Request};
use std::path::Path;

fn nothing(_: &Request) -> Outcome {
    Outcome::default()
}

/// A session verb that takes a test id, aimed at `hosts` or at the engine.
fn session(verb: &'static str, hosts: &'static [&'static str]) -> OpSpec {
    let target = TargetSpec {
        name: "test-id",
        required: true,
        help: "h",
    };
    OpSpec {
        verb,
        summary: "s",
        description: "d",
        handler: nothing,
        hosts,
        engine: true,
        target: Some(target),
        flags: &[],
        args: &[],
        side_effects: &[],
        progress: Progress::None,
        cancellation: Cancellation::Instant,
        refusals: &[],
        output: "{}",
        refused: None,
    }
}

fn line(words: &str) -> Result<Request, Vec<exact_diag::Diagnostic>> {
    let ops: &'static [OpSpec] = Box::leak(Box::new([
        OpSpec {
            engine: false,
            target: None,
            ..session("help", &[])
        },
        session("show", &["web"]),
        session("press", &[]),
    ]));
    let grammar = Grammar {
        ops,
        hosts: &["web", "ios"],
        global_flags: &[],
    };
    let args: Vec<String> = words.split_whitespace().map(String::from).collect();
    parse(&grammar, &args, Path::new(".")).map(|(_, r)| r)
}

#[test]
fn a_session_verb_with_no_host_acts_on_the_engine_and_takes_a_host_its_row_names() {
    let r = line("show list").unwrap();
    assert_eq!((r.host, r.target.as_deref()), (None, Some("list")));
    let r = line("show web list").unwrap();
    assert_eq!((r.host, r.target.as_deref()), (Some("web"), Some("list")));
    assert_eq!(line("press row-1").unwrap().host, None);
}

#[test]
fn a_host_the_session_cannot_hold_is_refused_by_name() {
    let errors = line("press ios row-1").unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].id, "cli.host-unsupported");
    let message = "`press` acts on the session's engine, and the session holds no `ios`";
    assert_eq!(errors[0].message, message);
    assert_eq!(errors[0].host_fact.as_ref().unwrap().host, "ios");
    assert_eq!(
        errors[0].fixes[0].applicability,
        Applicability::PossiblyWrong
    );
    let errors = line("show ios list").unwrap_err();
    assert_eq!(errors[0].message, "`show` does not run on `ios`");
}

/// The table's session rows: `exact open web /` is refused by name before any session.
#[test]
fn every_session_row_refuses_a_host_by_name_until_the_session_holds_one() {
    let session_rows = exact_cli::table::OPERATIONS.iter().filter(|o| o.engine);
    let verbs: Vec<&str> = session_rows.map(|o| o.verb).collect();
    assert_eq!(verbs.len(), 11, "{verbs:?}");
    let envelope = exact_cli::run(&["open".into(), "web".into(), "/".into()], Path::new("."));
    let finding = &envelope.findings[0];
    assert_eq!(finding.id, "cli.host-unsupported");
    assert_eq!(finding.host_fact.as_ref().unwrap().host, "web");
}
