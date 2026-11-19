use super::*;
use exact_engine_api::{Acknowledgement, Viewport};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GenerationSeed {
    KeepStamp,
    LookupArchiveTwice,
}

pub(super) enum AuthorizationStep {
    Held,
    Compare,
    Archive,
    ArchivedGeneration,
}

fn reissue(state: &mut State<exact_engine_interim::Interim>) -> (Vec<Seen>, Vec<Seen>) {
    let checkpoint = state.checkpoint();
    let open = |state: &mut State<exact_engine_interim::Interim>| {
        assert!(matches!(
            state.handle(Op::Open("/".into())),
            Ok(Answer::Opened(Ok(_)))
        ));
        let Answer::Work(work) = state.handle(Op::TakeWork).unwrap() else {
            panic!("the session did not return its work");
        };
        work
    };
    let old = open(state);
    assert!(matches!(
        state.handle(Op::Reopen(checkpoint)),
        Ok(Answer::Url(_))
    ));
    (old, open(state))
}

fn answer(
    state: &mut State<exact_engine_interim::Interim>,
    capability: &CapabilityInfo,
) -> Verdict {
    let answer = Op::Answer {
        capability: capability.clone(),
        reply: Reply::Response {
            status: 200,
            headers: vec![],
            body: b"[]".to_vec(),
        },
    };
    let Answer::Verdict(verdict) = state.handle(answer).unwrap() else {
        panic!("Answer did not give a verdict");
    };
    verdict
}

fn abandoned_answer(seed: Option<GenerationSeed>) -> Result<(), Verdict> {
    let mut state = State::new(make().unwrap(), Box::new(make), None, String::new());
    state.generation_seed = seed;
    let (old, current) = reissue(&mut state);
    assert_eq!(old[0].capability.ticket, current[0].capability.ticket);
    let verdict = answer(&mut state, &old[0].capability);
    match verdict {
        Verdict::StaleGeneration => Ok(()),
        other => Err(other),
    }
}

#[test]
fn an_abandoned_generation_is_refused() {
    assert_eq!(abandoned_answer(None), Ok(()));
}

#[test]
fn seeded_restore_that_keeps_the_stamp_accepts_the_abandoned_reply() {
    let result = abandoned_answer(Some(GenerationSeed::KeepStamp));
    println!(
        "abandoned reply must be refused as StaleGeneration, but the seed returned {result:?}"
    );
    assert_eq!(result, Err(Verdict::Accepted));
}

fn requests(count: usize, seed: Option<GenerationSeed>) -> exact_engine_interim::Compiled {
    use std::fmt::Write;
    let mut source = r#"
shape Item
  title: string

source load(id: string) as shape Item[]
  url "https://fixture.example/{id}"

component App
"#
    .to_owned();
    for i in 0..count {
        writeln!(
            source,
            "  resource items{i} = load(\"{i}\") as shape Item[] else empty()"
        )
        .unwrap();
    }
    source.push_str("  view\n    column\n");
    for i in 0..count {
        writeln!(
            source,
            "      for item in items{i} key=item.title\n        text item.title"
        )
        .unwrap();
    }
    let dir = std::env::temp_dir().join(format!(
        "exs-generation-{count}-{seed:?}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let app = dir.join("app.contract");
    std::fs::write(&app, source).unwrap();
    let compiled = exact_engine_interim::Compiled::new(&app);
    std::fs::remove_dir_all(dir).unwrap();
    compiled.unwrap()
}

fn compare_answers(
    count: usize,
    seed: Option<GenerationSeed>,
) -> Result<(), (&'static str, [usize; 4])> {
    let app = requests(count, seed);
    let make = move || exact_engine_interim::Interim::compiled(&app, 7);
    let mut state = State::new(make().unwrap(), Box::new(make), None, String::new());
    state.generation_seed = seed;
    let (old, current) = reissue(&mut state);
    assert_eq!(
        (old.len(), current.len()),
        (count, count),
        "admitted releases"
    );
    assert_eq!(state.books.outstanding.len(), count);
    let (old, current) = (&old[0].capability, &current[0].capability);
    let foreign = CapabilityInfo {
        session: 8,
        ..current.clone()
    };
    let unknown = CapabilityInfo {
        ticket: current.ticket + count as u64,
        ..current.clone()
    };
    for (kind, capability, verdict, bound) in [
        ("abandoned", old, Verdict::StaleGeneration, [1, 1, 1, 1]),
        (
            "unknown",
            &unknown,
            Verdict::UnknownCapability,
            [1, 0, 1, 0],
        ),
        ("foreign", &foreign, Verdict::WrongSession, [1, 0, 1, 1]),
        ("current", current, Verdict::Accepted, [1, 1, 0, 0]),
        ("spent", current, Verdict::Consumed, [1, 1, 0, 0]),
    ] {
        state.authorization_counts.set([0; 4]);
        let turns = state.turns();
        let start = std::time::Instant::now();
        let observed = answer(&mut state, capability);
        let elapsed = start.elapsed();
        let observed_work = state.authorization_counts.get();
        let ran = state.turns() - turns;
        println!("{count} releases: {kind} {observed:?}, held/comparison/archive/archived generation {observed_work:?}, {ran} turns, {elapsed:?}");
        assert_eq!(observed, verdict);
        if verdict == Verdict::StaleGeneration {
            assert_eq!(ran, 0);
            assert!(state.work.is_empty() && state.cancelled.is_empty());
            assert_eq!(state.books.outstanding.len(), count);
        }
        if observed_work != bound {
            return Err((kind, observed_work));
        }
    }
    Ok(())
}

#[test]
fn answer_authorization_counts_held_and_archived_lookups() {
    for count in [8, 64] {
        assert_eq!(compare_answers(count, None), Ok(()));
    }
}

#[test]
fn seeded_repeated_archive_lookup_exceeds_the_answer_bound() {
    for count in [8, 64] {
        assert_eq!(
            compare_answers(count, Some(GenerationSeed::LookupArchiveTwice)),
            Err(("abandoned", [1, 1, 2, 1]))
        );
    }
}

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
