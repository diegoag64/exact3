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
    let sent = support::revision();
    assert_eq!(
        (taken.header, taken.nodes, taken.utf8),
        (sent.header, sent.nodes, sent.utf8)
    );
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
