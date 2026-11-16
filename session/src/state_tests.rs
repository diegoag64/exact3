use super::*;
use exact_engine_api::{Acknowledgement, Viewport};

fn make() -> Result<exact_engine_interim::Interim, String> {
    exact_engine_interim::Interim::new(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notes/app.contract"),
        7,
    )
}
fn captured_presentation(seed: bool) {
    let mut state = State::new(make().unwrap(), Box::new(make), None, String::new());
    state.ignore_cursor = seed;
    state.handle(Op::Open("/".into())).unwrap();
    let checkpoint = state.checkpoint();
    state
        .handle(Op::Resize(Viewport {
            width: 320.,
            height: 568.,
            font: 21.,
        }))
        .unwrap();
    state.handle(Op::TakeRevision).unwrap();
    state.handle(Op::Reopen(checkpoint.clone())).unwrap();
    assert_eq!(state.checkpoint(), checkpoint);
    let Answer::Revision(Ok(Some(r))) = state.handle(Op::TakeRevision).unwrap() else {
        panic!("a later take made a revision in flight at capture");
    };
    assert!(
        r.nodes.iter().any(|n| n.width == 390.),
        "a later resize changed the captured viewport"
    );
    assert!(matches!(
        state.handle(Op::Acknowledge(Acknowledgement::new(
            r.header.session,
            r.header.revision,
            r.header.generation
        ))),
        Ok(Answer::Verdict(Verdict::Accepted))
    ));
}
#[test]
fn capture_restores_only_its_presentation_prefix() {
    captured_presentation(false);
}
#[test]
fn seeded_replay_ignores_the_presentation_cursor() {
    assert!(std::panic::catch_unwind(|| captured_presentation(true)).is_err());
}

#[test]
fn failure_kinds_survive_record_text_and_checkpoint_replay() {
    use exact_engine_api::FailureKind;
    let mut checkpoints = std::collections::BTreeSet::new();
    for kind in [
        FailureKind::Network,
        FailureKind::Timeout,
        FailureKind::Refused,
        FailureKind::Status,
        FailureKind::Decode,
    ] {
        let mut state = State::new(make().unwrap(), Box::new(make), None, String::new());
        state.handle(Op::Open("/".into())).unwrap();
        let Answer::Work(work) = state.handle(Op::TakeWork).unwrap() else {
            panic!("work");
        };
        let reply = Reply::Failed {
            kind,
            message: "fixture failure".into(),
        };
        let op = Op::Answer {
            capability: work[0].capability.clone(),
            reply,
        };
        let mut text = vec![];
        api::send(&mut text, &op).unwrap();
        assert!(String::from_utf8(text.clone())
            .unwrap()
            .contains(&format!("\"kind\":\"{kind:?}\"")));
        let op: Op = api::receive(&mut std::io::Cursor::new(text))
            .unwrap()
            .unwrap();
        assert!(matches!(
            state.handle(op),
            Ok(Answer::Verdict(Verdict::Accepted))
        ));
        assert!(format!("{:?}", state.journal.last().unwrap()).contains(&format!("kind: {kind:?}")));
        let checkpoint = state.checkpoint();
        assert!(checkpoints.insert(checkpoint.clone()));
        assert!(matches!(
            state.handle(Op::Reopen(checkpoint)),
            Ok(Answer::Url(_))
        ));
    }
}

/// A copy of the notes app's sources in `/tmp`, so an edit leaves the tree alone.
fn copied(name: &str) -> std::path::PathBuf {
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notes");
    let app = std::path::PathBuf::from(format!("/tmp/exs-state-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&app).unwrap();
    for file in ["app.contract", "app.forma"] {
        std::fs::copy(from.join(file), app.join(file)).unwrap();
    }
    app
}

/// Open the copy, edit its token, and reopen the checkpoint before the edit.
fn reopened_before_an_edit(
    name: &str,
    acts_for_app: bool,
    outside: bool,
) -> Result<Answer, Refused> {
    let app = copied(name);
    let made = app.join("app.contract");
    let make = move || exact_engine_interim::Interim::new(&made, 7);
    let mut state = State::new(
        make().unwrap(),
        Box::new(make),
        acts_for_app.then_some(&*app),
        String::new(),
    );
    state.handle(Op::Open("/".into())).unwrap();
    let before = state.checkpoint();
    let (name, value) = ("note.ink".to_string(), "#b91c1c".to_string());
    let edited = state
        .handle(Op::Sync(Question::SetToken { name, value }))
        .unwrap();
    assert!(matches!(edited, Answer::Answered(_)) && state.checkpoint() != before);
    if outside {
        std::fs::write(app.join("app.forma"), "forma notes\n").unwrap();
    }
    let reopened = state.handle(Op::Reopen(before));
    let _ = std::fs::remove_dir_all(&app);
    reopened
}

#[test]
fn a_reopen_across_an_edit_is_refused_when_the_session_keeps_no_copy_of_the_app() {
    let reopened = reopened_before_an_edit("none", false, false);
    assert!(
        matches!(reopened, Err(r) if r.code == Code::NotReproduced && r.message.contains("no copy"))
    );
}

#[test]
fn a_reopen_is_refused_when_the_design_file_changed_outside_the_session() {
    let reopened = reopened_before_an_edit("outside", true, true);
    assert!(
        matches!(reopened, Err(r) if r.code == Code::NotReproduced && r.message.contains("outside"))
    );
    assert!(matches!(
        reopened_before_an_edit("kept", true, false),
        Ok(Answer::Url(_))
    ));
}

/// A refused input moves nothing (LLP 1172.005 E12): the session stands at the checkpoint
/// before it, shows the same scene, and takes the next input. The routed fixture's `refused`
/// pushes a URL with a query parameter no route declares.
#[test]
fn a_refused_input_leaves_the_session_at_its_checkpoint() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/routes");
    let made = app.join("app.contract");
    let make = move || exact_engine_interim::Interim::new(&made, 7);
    let mut state = State::new(make().unwrap(), Box::new(make), None, String::new());
    state.handle(Op::Open("/items/1".into())).unwrap();
    let press = |state: &mut State<_>, id: &str| {
        let Ok(Answer::Answered(Answered::Node(Some(node)))) =
            state.handle(Op::Sync(Question::Find { test_id: id.into() }))
        else {
            panic!("no node `{id}`");
        };
        match state.handle(Op::Input(Event::Press { node })) {
            Ok(Answer::Verdict(v)) => v,
            other => panic!("{other:?}"),
        }
    };
    let (before, scene) = (state.checkpoint(), state.engine.walk().unwrap());
    assert_eq!(press(&mut state, "refused"), Verdict::CommitRefused);
    assert_eq!(state.checkpoint(), before);
    assert!(
        state.engine.walk().unwrap() == scene,
        "the refused turn changed the scene"
    );
    assert_eq!(press(&mut state, "increment"), Verdict::Accepted);
    assert_ne!(state.checkpoint(), before);
    assert!(matches!(
        state.handle(Op::Reopen(before.clone())),
        Ok(Answer::Url(_))
    ));
    assert_eq!(state.checkpoint(), before);
}
