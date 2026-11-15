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
