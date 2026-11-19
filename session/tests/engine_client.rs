//! What crosses the transport as the engine's own records: a delivery names the capability
//! it answers, a published revision arrives whole, and a reopen hands an engine client the
//! work still outstanding.
mod support;

use exact_engine_api::{Engine, Verdict};
use exact_session::api::{Answer, Code, Op};
use exact_session::client::Client;
use support::{app, list, Scratch, Stub};

/// The notes app's engine under the session identity `id`.
fn notes(id: u64) -> Result<exact_engine_interim::Interim, String> {
    exact_engine_interim::Interim::new(&app().join("app.contract"), id)
}

#[test]
fn why_finds_a_mounted_test_id_before_a_generation_reference() {
    use exact_session::api::Why;

    let scratch = Scratch::new("why-generation-id");
    let path = scratch.0.join("app.contract");
    std::fs::write(
        &path,
        r#"
shape Item
  title: string

source load() as shape Item
  url "https://fixture.example/item"

component App
  resource item = load() as shape Item else empty()
  view
    column
      text item.title testId="1@1"
      text "Mounted" testId="list/1@2"
"#,
    )
    .unwrap();
    let dir = scratch.0.join("session");
    exact_session::start_for(
        None,
        &dir,
        move || exact_engine_interim::Interim::new(&path, 7),
        Default::default(),
    )
    .unwrap();
    let mut client = Client::connect(&dir).unwrap();
    assert!(matches!(client.call(Op::Url), Ok(Answer::Url(_))));
    let before_open = client.checkpoint();
    client.open("/").unwrap();
    let old = client.take_work().remove(0).capability;
    assert_eq!((old.ticket, old.generation), (1, 1));
    let mounted = |client: &mut Client, subject: &str| {
        let why = client.call(Op::Why(subject.into())).unwrap();
        assert!(
            matches!(&why, Answer::Why(Ok(why)) if matches!(why.as_ref(), Why::Node(node) if node.subject == subject)),
            "{subject}: {why:?}"
        );
    };
    mounted(&mut client, "list/1@2");
    mounted(&mut client, "1@1");
    assert!(matches!(
        client.call(Op::Reopen(before_open)),
        Ok(Answer::Url(_))
    ));
    client.open("/").unwrap();
    mounted(&mut client, "1@1");
    let why = client.call(Op::Why("session/1@1".into())).unwrap();
    assert!(
        matches!(&why, Answer::Why(Ok(why)) if matches!(why.as_ref(), Why::Request(request) if request.ticket == old.ticket)),
        "{why:?}"
    );
    let foreign = client.call(Op::Why("other/1@1".into())).unwrap();
    assert!(
        matches!(&foreign, Answer::Why(Err(message)) if message.contains("ask `why` in that session")),
        "{foreign:?}"
    );
}

#[test]
fn a_standalone_start_refuses_an_answer_held_across_a_restore() {
    let scratch = Scratch::new("standalone-restore");
    let mut client = scratch.session();
    assert!(matches!(client.call(Op::Url), Ok(Answer::Url(_))));
    let empty = client.checkpoint();
    client.open("/").unwrap();
    let old = client.take_work().remove(0).capability;
    assert!(matches!(client.call(Op::Reopen(empty)), Ok(Answer::Url(_))));
    client.open("/").unwrap();
    let current = client.take_work().remove(0).capability;
    assert_eq!(old.ticket, current.ticket);
    assert_eq!(client.deliver(&old, list()), Verdict::StaleGeneration);
    assert_eq!(client.deliver(&current, list()), Verdict::Accepted);
}

#[test]
fn interim_host_relaunch_and_typed_edit_keep_a_held_reply_usable() {
    use exact_session_host::{Answered, Applied, Host, Record};
    use exact_session_host_interim::Interim;

    let scratch = Scratch::new("host-replay-reply");
    for (name, edit) in [("relaunch", false), ("typed-edit", true)] {
        let mut host = Interim::launch(&app(), &scratch.0.join(name)).unwrap();
        let open = |host: &mut Interim| host.send(Record::Open("/".into())).result.unwrap();
        let requests = |host: &mut Interim| {
            let Answered::Requests(mut work) = host.send(Record::Requests).result.unwrap() else {
                panic!("interim host did not list requests");
            };
            assert_eq!(work.len(), 1);
            work.remove(0)
        };
        open(&mut host);
        let old = requests(&mut host);
        if edit {
            let edited = host.send(Record::SetStyle {
                test_id: "not-found".into(),
                property: "gap".into(),
                value: "9".into(),
            });
            assert!(matches!(
                edited.result,
                Ok(Answered::StyleSet(Applied::Replayed))
            ));
        } else {
            assert!(matches!(
                host.send(Record::Relaunch).result,
                Ok(Answered::Relaunched)
            ));
            open(&mut host);
        }
        assert_eq!(requests(&mut host), old, "{name} changed the held request");
        let answered = host.send(Record::Reply {
            capability: old.capability,
            reply: list(),
        });
        assert!(
            matches!(answered.result, Ok(Answered::Replied(Verdict::Accepted))),
            "{name}: {:?}",
            answered.result
        );
        host.send(Record::Close).result.unwrap();
    }
}

#[test]
fn a_capability_delivered_through_another_session_is_refused() {
    let scratch = Scratch::new("identity");
    let a = Client::connect(&scratch.start_with("a", || notes(3)));
    let b = Client::connect(&scratch.start_with("b", || notes(5)));
    let (mut a, mut b) = (a.unwrap(), b.unwrap());
    assert_eq!((a.open("/"), b.open("/")), (Ok("/".into()), Ok("/".into())));
    let (of_a, of_b) = (
        a.take_work()[0].capability.clone(),
        b.take_work()[0].capability.clone(),
    );
    assert_eq!(of_a.ticket, of_b.ticket);
    assert_eq!(b.deliver(&of_a, list()), Verdict::WrongSession);
    assert_eq!(b.deliver(&of_b, list()), Verdict::Accepted);
}

#[test]
fn a_published_revision_reaches_an_engine_client_whole() {
    let scratch = Scratch::new("revision");
    let dir = scratch.start_with("s", || Stub::new(Some(support::revision())));
    let mut client = Client::connect(&dir).unwrap();
    let taken = client
        .take_revision()
        .expect("taken")
        .expect("one was published");
    assert_eq!(taken, support::revision());
    assert!(client.take_revision().expect("taken").is_none());
}

#[test]
fn after_a_reopen_an_engine_client_takes_the_work_still_outstanding() {
    let scratch = Scratch::new("retake");
    let mut client = scratch.session();
    client.open("/").unwrap();
    let released = client.take_work();
    let checkpoint = client.checkpoint();
    assert_eq!(
        client.deliver(&released[0].capability, list()),
        Verdict::Accepted
    );
    assert!(client.take_work().is_empty());
    let reopened = client.call(Op::Reopen(checkpoint));
    assert!(matches!(reopened, Ok(Answer::Url(_))), "{reopened:?}");
    assert_eq!(client.take_work(), released);
}

/// The app now asks another URL for the same list: the replay's turn records are the
/// journal's, and the work its first turn releases is not.
#[test]
fn a_reopen_whose_replay_releases_other_work_is_refused() {
    let scratch = Scratch::new("rework");
    let copy = scratch.0.join("app");
    support::copy_app(&copy);
    let served = copy.clone();
    let dir = scratch.start_with("s", move || exact_session::interim(&served));
    let mut client = Client::connect(&dir).unwrap();
    client.open("/").unwrap();
    let checkpoint = client.checkpoint();
    let contract = copy.join("app.contract");
    let text = std::fs::read_to_string(&contract).unwrap();
    let (was, now) = ("/notes\"", "/notes?all=1\"");
    assert_eq!(text.matches(was).count(), 1);
    std::fs::write(&contract, text.replace(was, now)).unwrap();
    let reopened = client.call(Op::Reopen(checkpoint.clone()));
    let (code, message) = reopened
        .map(drop)
        .map_err(|r| (r.code, r.message))
        .unwrap_err();
    assert_eq!(code, Code::NotReproduced);
    assert!(message.starts_with("request 1 replays as"), "{message}");
    assert_eq!(client.checkpoint(), checkpoint, "the engine was kept");
}

#[test]
fn resize_and_acknowledgement_round_trip_through_the_engine_client() {
    use exact_engine_api::{Acknowledgement, Viewport};
    let scratch = Scratch::new("hostseam");
    let mut client = scratch.session();
    client.open("/").unwrap();
    let r = client.take_revision().unwrap().unwrap();
    let ack = Acknowledgement::new(r.header.session, r.header.revision, r.header.generation);
    assert_eq!(
        client.resize(Viewport {
            width: 320.,
            height: 568.,
            font: 17.
        }),
        Verdict::Accepted
    );
    assert!(client.take_revision().unwrap().is_none());
    assert_eq!(client.acknowledge(ack), Verdict::Accepted);
    let resized = client.take_revision().unwrap().unwrap();
    assert_eq!(resized.header.base, r.header.revision);
    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&r).unwrap();
    snapshot.apply(&resized).unwrap();
    let tables = snapshot.tables();
    assert!(tables
        .roots
        .iter()
        .all(|n| snapshot.item(*n).unwrap().node.width == 320.));
    assert_eq!(client.acknowledge(ack), Verdict::Accepted);
    assert!(client.take_revision().unwrap().is_none());
    assert_eq!(
        client.resize(Viewport {
            width: 0.,
            height: 568.,
            font: 17.
        }),
        Verdict::AppRefused
    );
    assert!(client.refusals().is_empty());
}

#[test]
fn a_shown_input_replays_with_its_resize_and_presentation_context() {
    use exact_engine_api::{Acknowledgement, Answered, Event, Question, Viewport};
    let scratch = Scratch::new("shown-replay");
    let mut client = scratch.session();
    client.open("/").unwrap();
    let work = client.take_work();
    assert_eq!(
        client.deliver(&work[0].capability, list()),
        Verdict::Accepted
    );
    assert_eq!(
        client.resize(Viewport {
            width: 320.,
            height: 568.,
            font: 17.
        }),
        Verdict::Accepted
    );
    let r = client.take_revision().unwrap().unwrap();
    let Answered::Node(Some(node)) = client
        .sync(Question::Find {
            test_id: "row-1".into(),
        })
        .unwrap()
    else {
        panic!()
    };
    let generation = r.nodes.iter().find(|n| n.node == node).unwrap().generation;
    let shown = Event::Shown {
        revision: r.header.revision,
        generation,
        input: Box::new(Event::Press { node }),
    };
    assert_eq!(
        client.acknowledge(Acknowledgement::new(
            r.header.session,
            r.header.revision,
            r.header.generation
        )),
        Verdict::Accepted
    );
    client.post(shown);
    assert_eq!(client.run(), Verdict::Accepted);
    let checkpoint = client.checkpoint();
    assert!(matches!(
        client.call(Op::Reopen(checkpoint)),
        Ok(Answer::Url(_))
    ));
    let r = client.take_revision().unwrap().unwrap();
    assert_eq!(r.header.whole, 0);
    assert_eq!(r.header.base, 1);
    assert_eq!(
        r.nodes
            .iter()
            .find(|n| n.node == r.children[0])
            .unwrap()
            .width,
        320.
    );
}

#[test]
fn checkpoint_stops_before_later_resize_and_take() {
    use exact_engine_api::{Acknowledgement, Viewport};
    let scratch = Scratch::new("presentation-cursor");
    let mut client = scratch.session();
    client.open("/").unwrap();
    let checkpoint = client.checkpoint();
    client.resize(Viewport {
        width: 320.,
        height: 568.,
        font: 21.,
    });
    let resized = client.checkpoint();
    assert_ne!(resized, checkpoint);
    client.take_revision().unwrap().unwrap();
    assert_ne!(client.checkpoint(), resized);
    assert!(matches!(
        client.call(Op::Reopen(checkpoint.clone())),
        Ok(Answer::Url(_))
    ));
    assert_eq!(client.checkpoint(), checkpoint);
    let r = client
        .take_revision()
        .unwrap()
        .expect("nothing was in flight at capture");
    assert!(r.nodes.iter().any(|n| n.width == 390.));
    assert_eq!(
        client.acknowledge(Acknowledgement::new(
            r.header.session,
            r.header.revision,
            r.header.generation
        )),
        Verdict::Accepted
    );
}

#[test]
fn checkpoint_after_resize_excludes_a_later_take() {
    use exact_engine_api::Viewport;
    let scratch = Scratch::new("resize-cursor");
    let mut client = scratch.session();
    client.open("/").unwrap();
    client.resize(Viewport {
        width: 320.,
        height: 568.,
        font: 21.,
    });
    let checkpoint = client.checkpoint();
    client.take_revision().unwrap().unwrap();
    assert!(matches!(
        client.call(Op::Reopen(checkpoint)),
        Ok(Answer::Url(_))
    ));
    let r = client
        .take_revision()
        .unwrap()
        .expect("take occurred after capture");
    assert!(r.nodes.iter().any(|n| n.width == 320.));
}

#[test]
fn refusal_recovery_replays_at_its_presentation_cursor() {
    use exact_engine_api::Acknowledgement;
    let scratch = Scratch::new("refusal-replay");
    let mut client = scratch.session();
    client.open("/").unwrap();
    let first = client.take_revision().unwrap().unwrap();
    let ack = Acknowledgement::new(
        first.header.session,
        first.header.revision,
        first.header.generation,
    );
    let before = client.checkpoint();
    assert_eq!(client.refuse(ack), Verdict::Accepted);
    let recovered = client.take_revision().unwrap().unwrap();
    assert_eq!(recovered.header.whole, 1);
    assert!(recovered.header.revision > first.header.revision);
    let after = client.checkpoint();
    assert!(matches!(client.call(Op::Reopen(after)), Ok(Answer::Url(_))));
    assert_eq!(client.refuse(ack), Verdict::OutOfOrder);
    assert!(matches!(
        client.call(Op::Reopen(before)),
        Ok(Answer::Url(_))
    ));
    assert_eq!(client.refuse(ack), Verdict::Accepted);
    assert_eq!(client.take_revision().unwrap().unwrap(), recovered);
}

/// The checkpoint precedes the press, so repeating the press releases different work.
#[test]
fn an_answer_cannot_cross_the_restore_that_abandoned_its_release() {
    let scratch = Scratch::new("abandoned-release");
    let app = scratch.0.join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.contract"),
        r#"
shape Item
  title: string

source load(id: string) as shape Item
  url "https://fixture.example/{id}"

component Results
  state key = ""
  state moved = 0
  resource item = load(key) when key != "" as shape Item else empty()
  action release
    key = "item"
  action move
    moved = moved + 1
  view
    column
      button press=release testId="release"
        text "Release"
      button press=move testId="move"
        text "Move"
      text "restore"
      text item.title testId="item"
      text `${moved}`
"#,
    )
    .unwrap();
    let dir = scratch.0.join("session");
    let make = exact_session::interim_for(&app, &dir);
    exact_session::start_for(Some(&app), &dir, make, Default::default()).unwrap();
    let mut client = Client::connect(&dir).unwrap();
    let press = |client: &mut Client, test_id: &str| {
        use exact_engine_api::{Answered, Event, Question};
        let Ok(Answered::Node(Some(node))) = client.sync(Question::Find {
            test_id: test_id.into(),
        }) else {
            panic!("missing button {test_id}");
        };
        assert!(matches!(
            client.call(Op::Input(Event::Press { node })),
            Ok(Answer::Verdict(Verdict::Accepted))
        ));
    };
    let reply = |title| exact_engine_api::Reply::Response {
        status: 200,
        headers: vec![],
        body: serde_json::to_vec(&serde_json::json!({"title": title})).unwrap(),
    };
    client.open("/").unwrap();
    let start = client.checkpoint();
    press(&mut client, "release");
    let old = client.take_work().remove(0).capability;
    press(&mut client, "move");
    assert!(matches!(
        client.call(Op::Reopen(start.clone())),
        Ok(Answer::Url(_))
    ));
    press(&mut client, "move");
    let second_restore = client.checkpoint();
    assert_ne!(start, second_restore);
    press(&mut client, "release");
    let new = client.take_work().remove(0).capability;
    assert_eq!(old.ticket, new.ticket);
    let checkpoint = client.checkpoint();
    let outstanding = client.outstanding();
    let before = client.call(Op::Screen).unwrap();
    assert!(format!("{before:?}").contains("restore"));
    let turns = client.turns(0);
    let first = client.deliver(&old, reply("Earlier reply"));
    let second = client.deliver(&old, reply("Earlier reply"));
    let after = client.call(Op::Screen).unwrap();
    let stayed = client.checkpoint() == checkpoint;
    let same_turns = client.turns(0) == turns;
    let same_work = client.outstanding() == outstanding;
    let effects = client.take_work();
    let cancelled = client.take_cancelled();
    assert!(matches!(
        client.call(Op::Reopen(checkpoint)),
        Ok(Answer::Url(_))
    ));
    assert_eq!(
        client.take_work(),
        outstanding,
        "the restore retains the release"
    );
    let current = client.deliver(&new, reply("Current reply"));
    let duplicate = client.deliver(&new, reply("Current reply"));
    eprintln!("old {first:?}, old again {second:?}, new {current:?}, new again {duplicate:?}");
    assert_eq!(
        (first, second),
        (Verdict::StaleGeneration, Verdict::StaleGeneration)
    );
    assert_eq!(format!("{before:?}"), format!("{after:?}"));
    assert!(stayed && same_turns && same_work && effects.is_empty() && cancelled.is_empty());
    assert_eq!((current, duplicate), (Verdict::Accepted, Verdict::Consumed));
    assert!(format!("{:?}", client.call(Op::Screen).unwrap()).contains("Current reply"));

    let spent = client.checkpoint();
    assert!(matches!(
        client.call(Op::Reopen(spent.clone())),
        Ok(Answer::Url(_))
    ));
    assert_eq!(client.deliver(&new, reply("Duplicate")), Verdict::Consumed);

    let before_refusal = client.checkpoint();
    let source = app.join("app.contract");
    let original = std::fs::read(&source).unwrap();
    std::fs::write(&source, "invalid source").unwrap();
    let refused = client.call(Op::Reopen(second_restore.clone())).unwrap_err();
    std::fs::write(&source, original).unwrap();
    assert_eq!(refused.code, Code::NotReproduced);
    assert_eq!(client.checkpoint(), before_refusal);
    let subject = format!("{}@{}", new.ticket, new.generation);
    assert!(matches!(
        client.call(Op::Why(subject)),
        Ok(Answer::Why(Err(_)))
    ));
    assert_eq!(client.deliver(&new, reply("Duplicate")), Verdict::Consumed);

    assert!(matches!(
        client.call(Op::Reopen(second_restore.clone())),
        Ok(Answer::Url(_))
    ));
    assert_eq!(
        client.deliver(&new, reply("Abandoned")),
        Verdict::StaleGeneration
    );
    press(&mut client, "release");
    let newest = client.take_work().remove(0).capability;
    assert_eq!(newest.ticket, old.ticket);
    for (held, at) in [(&old, start), (&new, second_restore.clone())] {
        assert_eq!(
            client.deliver(held, reply("Abandoned")),
            Verdict::StaleGeneration
        );
        let subject = format!("{}@{}", held.ticket, held.generation);
        let Ok(Answer::Why(Ok(why))) = client.call(Op::Why(subject)) else {
            panic!("missing the abandoned release's explanation");
        };
        let text = why.to_string();
        assert!(
            text.contains(&format!(
                "restore to {at} abandoned generation {}",
                held.generation
            )),
            "{text}"
        );
    }
    let Ok(Answer::Why(Ok(why))) = client.call(Op::Why(old.ticket.to_string())) else {
        panic!("missing the latest abandoned release's explanation");
    };
    assert!(why.to_string().contains(&second_restore));
    assert_eq!(client.deliver(&newest, reply("Newest")), Verdict::Accepted);
}

#[test]
fn source_and_design_edit_replay_keep_the_capability_of_a_retained_release() {
    use exact_engine_api::Question;

    let scratch = Scratch::new("release-edit");
    let app = scratch.0.join("app");
    support::copy_app(&app);
    let dir = scratch.0.join("session");
    let make = exact_session::interim_for(&app, &dir);
    exact_session::start_for(Some(&app), &dir, make, Default::default()).unwrap();
    let mut client = Client::connect(&dir).unwrap();
    assert!(matches!(client.call(Op::Url), Ok(Answer::Url(_))));
    let empty = client.checkpoint();
    client.open("/").unwrap();
    assert_eq!(client.take_work().len(), 1);
    assert!(matches!(client.call(Op::Reopen(empty)), Ok(Answer::Url(_))));
    client.open("/").unwrap();
    let opened = client.checkpoint();
    let work = client.take_work();
    let edit = client.call(Op::SetStyle {
        test_id: "not-found".into(),
        property: "gap".into(),
        value: "9".into(),
    });
    assert!(matches!(edit, Ok(Answer::StyleSet(Ok(_)))), "{edit:?}");
    assert_eq!(client.outstanding(), work);
    let token = client.sync(Question::SetToken {
        name: "note.ink".into(),
        value: "#b91c1c".into(),
    });
    assert!(token.is_ok(), "{token:?}");
    let edited = client.checkpoint();
    assert_ne!(opened, edited);
    assert!(matches!(
        client.call(Op::Reopen(edited)),
        Ok(Answer::Url(_))
    ));
    assert_eq!(client.outstanding(), work);
    assert!(matches!(
        client.call(Op::Reopen(opened)),
        Ok(Answer::Url(_))
    ));
    assert_eq!(client.take_work(), work);
    assert_eq!(
        client.deliver(&work[0].capability, list()),
        Verdict::Accepted
    );
}
