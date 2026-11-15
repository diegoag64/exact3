use super::*;
use exact_engine_api::{Acknowledgement, Viewport};

fn make() -> Result<exact_engine_interim::Interim, String> {
    exact_engine_interim::Interim::new(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notes/app.contract"),
        7,
    )
}
fn captured_presentation(seed: bool) {
    let mut state = State::new(make().unwrap(), Box::new(make));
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
        let mut state = State::new(make().unwrap(), Box::new(make));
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
