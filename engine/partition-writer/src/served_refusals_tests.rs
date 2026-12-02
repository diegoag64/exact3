//! A served replace refused with its rows unstored says so: its failure is a fact of the
//! request and stands through a publication the view refuses, and until a publication that
//! stands shows it the close counts the reply unstored. A give-up's owed read is taken at
//! the next scroll, once. A replace confirmed at a head a read already showed settles. A
//! post given back as full leaves the count of the unit in its slot as it was.

use super::served_lost_tests::{answered, deliver, every_call};
use super::served_outcome_tests::{pending, run, stored, writer};
use super::served_settles_tests::{flag, post, reply_with, rows, showing_one, trapping};
use super::served_tests::*;
use crate::tests::*;
use crate::*;
use exact_collection_door::{CollectionOp, CollectionReply, CollectionWork, Collections};
use exact_engine_api::{Engine, Event, ScrollMotion, Verdict};

/// The source's reply of three rows, its replace refused busy at every attempt, answered
/// at the bound and delivered, and the window read it demands served: what the screen and
/// the close say at rest.
fn refused_at_rest(source: &str) -> (Option<String>, bool, usize, Vec<String>) {
    let (dir, (_root, path)) = (Dir::default(), directory());
    let mut served = showing_one(&dir, &path, source);
    reply_with(&mut served, 3);
    let [replace] = <[_; 1]>::try_from(served.engine.take_collection_work()).unwrap();
    every_call(&dir, Injected::Busy);
    assert!(served
        .writer
        .post(Posted::Origin(replace))
        .unwrap()
        .is_none());
    let refusal = answered(&mut served.writer, 1_000).expect("answered at the bound");
    dir.schedule(&[]);
    let Answer::Origin { reply, .. } = &refusal;
    assert!(
        matches!(reply, CollectionReply::Replaced(Err(_))),
        "{reply:?}"
    );
    deliver(&mut served, refusal);
    served.serve();
    assert!(
        served.engine.take_collection_work().is_empty(),
        "nothing at rest"
    );
    assert!(matches!(served.writer.step(), Step::Idle | Step::Owed));
    let said = (
        served.failure(),
        pending(&served),
        served.engine.unshown_refusals(),
        served.shown(),
    );
    drop(served);
    assert_eq!(stored(&dir, &path, PRODUCTS), ["Product 00001"]);
    said
}

/// The view traps in every turn in which the request is not pending, so each publication
/// after the refusal is refused: the failure stands with `pending` false, and the close
/// counts the reply.
#[test]
fn a_refused_replace_whose_publications_trap_keeps_its_failure_and_is_counted() {
    let (failure, pending, unshown, shown) = refused_at_rest(&trapping());
    let failure = failure.expect("the refusal's failure stands");
    assert!(failure.contains("collection-served"), "{failure}");
    assert!(!pending, "pending with nothing outstanding");
    assert_eq!(unshown, 1, "the close counts the reply unstored");
    assert_eq!(shown, ["Product 00001"]);
}

/// The same refusal with a view that shows it: a publication that stood showed the
/// failure, and the close counts nothing.
#[test]
fn a_refused_replace_whose_failure_was_shown_is_not_counted() {
    let (failure, pending, unshown, _) = refused_at_rest(PRODUCTS);
    let failure = failure.expect("the refusal's failure");
    assert!(failure.contains("collection-served"), "{failure}");
    assert!(!pending);
    assert_eq!(unshown, 0, "a shown failure is not counted");
}

/// The open's answer is held while the reply's replace commits and loses its answer; the
/// open's first read then runs before the replace is tried again and shows the replace's
/// head; the replace is then confirmed at that head. The confirmation is taken, and the
/// request settles.
#[test]
fn a_replace_confirmed_at_a_head_a_read_already_showed_settles() {
    let (dir, (_root, path)) = (Dir::default(), directory());
    let mut first = launch(&dir, &path, Door::Posts);
    first.answer(&reply(1));
    drop(first);
    let mut served = launch_held(&dir, &path, Door::Posts, PRODUCTS);
    let [open] = <[_; 1]>::try_from(served.engine.take_collection_work()).unwrap();
    assert!(served.writer.post(Posted::Origin(open)).unwrap().is_none());
    let opened = answered(&mut served.writer, 8).expect("opened");
    reply_with(&mut served, 3);
    let [replace] = <[_; 1]>::try_from(served.engine.take_collection_work()).unwrap();
    dir.arm(Fault::FailAfterCommit);
    assert!(served
        .writer
        .post(Posted::Origin(replace))
        .unwrap()
        .is_none());
    assert!(matches!(served.writer.step(), Step::Waiting));
    deliver(&mut served, opened);
    let [read] = <[_; 1]>::try_from(served.engine.take_collection_work()).unwrap();
    assert!(served.writer.post(Posted::Origin(read)).unwrap().is_none());
    let window = answered(&mut served.writer, 1).expect("the read runs first");
    let Answer::Origin { reply, .. } = &window;
    let CollectionReply::Read(Ok(read)) = reply else {
        panic!("the window: {reply:?}");
    };
    let read_at = read.head.seq;
    deliver(&mut served, window);
    let Answer::Origin { capability, reply } =
        answered(&mut served.writer, 8).expect("the replace is confirmed");
    let CollectionReply::Replaced(Ok(head)) = &reply else {
        panic!("the confirmation: {reply:?}");
    };
    assert_eq!(head.seq, read_at, "confirmed at the head the read showed");
    let verdict = served.engine.deliver_collection(&capability, reply);
    assert_eq!(verdict, Verdict::Accepted, "the confirmation is taken");
    present(&mut served.engine);
    served.serve();
    assert_eq!(served.shown().len(), 3);
    assert!(!pending(&served), "pending after the replace settled");
    assert!(flag(&served, "current"));
    assert_eq!(served.engine.unstored_replies(), 0);
}

/// A replace whose commit landed and lost its answer, answered recovery required at the
/// bound: nothing is read at rest; after two viewports and a scroll, one read has been
/// taken, and its window shows what the store holds.
#[test]
fn a_scroll_takes_the_read_a_give_up_left_owed_once() {
    let (dir, (_root, path)) = (Dir::default(), directory());
    let mut served = showing_one(&dir, &path, PRODUCTS);
    reply_with(&mut served, 3);
    let [replace] = <[_; 1]>::try_from(served.engine.take_collection_work()).unwrap();
    dir.arm(Fault::FailAfterCommit);
    assert!(served
        .writer
        .post(Posted::Origin(replace))
        .unwrap()
        .is_none());
    assert!(matches!(served.writer.step(), Step::Waiting));
    every_call(&dir, Injected::Lost);
    let recovery = answered(&mut served.writer, 1_000).expect("answered at the bound");
    dir.schedule(&[]);
    deliver(&mut served, recovery);
    assert!(
        served.engine.take_collection_work().is_empty(),
        "nothing is read at rest"
    );
    let reads = served.engine.counts().reads;
    let list = node(&mut served.engine, "items").expect("the list");
    let scroll = Event::Scroll {
        node: list,
        motion: ScrollMotion::By(48.0),
        position: None,
    };
    let posted = served.engine.post(scroll);
    assert!(
        matches!(posted, Verdict::Queued | Verdict::Accepted),
        "{posted:?}"
    );
    assert_eq!(served.engine.run(), Verdict::Accepted);
    present(&mut served.engine);
    assert_eq!(served.engine.counts().reads - reads, 1, "the scroll reads");
    served.serve();
    assert_eq!(served.shown().len(), 3, "the store's rows");
    assert!(flag(&served, "current"));
    // Later demands read nothing more: the owed read was taken.
    let taller = exact_engine_api::Viewport {
        height: VIEWPORT.height + 48.,
        ..VIEWPORT
    };
    served.engine.resize(taller);
    let scroll = Event::Scroll {
        node: list,
        motion: ScrollMotion::By(-48.0),
        position: None,
    };
    served.engine.post(scroll);
    served.engine.run();
    present(&mut served.engine);
    assert_eq!(served.engine.counts().reads - reads, 1, "taken once");
}

/// A replace refused for now ten times, and a second replace posted while it waits: the
/// second is given back full, and the first is answered at its own
/// [`served::PASSES`]-th refusal.
fn full_keeps_the_count(seed: Seed) -> Result<(), String> {
    let (dir, (_root, path)) = (Dir::default(), directory());
    let mut w = writer(&dir, &path, seed);
    let opened = run(&mut w, open_as_items());
    assert!(
        matches!(opened, CollectionReply::Opened(Ok(_))),
        "{opened:?}"
    );
    every_call(&dir, Injected::Busy);
    post(&mut w, 2, CollectionOp::Replace { rows: rows(2) });
    for _ in 0..10 {
        assert!(matches!(w.step(), Step::Waiting));
    }
    let second = Posted::Origin(CollectionWork {
        capability: 3,
        op: CollectionOp::Replace { rows: rows(3) },
    });
    let given = w.post(second);
    assert!(
        matches!(
            &given,
            Err(NotPosted {
                why: Refused::Full,
                ..
            })
        ),
        "the second is given back"
    );
    let mut attempts = 10;
    loop {
        attempts += 1;
        match w.step() {
            Step::Answered(Answer::Origin { capability: 2, .. }) => break,
            Step::Answered(Answer::Origin { capability, reply }) => {
                return Err(format!("answered {capability}: {reply:?}"))
            }
            _ if attempts == 1_000 => return Err("never answered".into()),
            _ => {}
        }
    }
    match attempts == served::PASSES as usize {
        true => Ok(()),
        false => Err(format!("answered at attempt {attempts}")),
    }
}

fn open_as_items() -> CollectionOp {
    super::served_outcome_tests::open_as("items")
}

#[test]
fn a_post_given_back_full_keeps_the_count_of_the_unit_in_its_slot() {
    full_keeps_the_count(Seed::None).unwrap();
}

/// Seed: the post given back starts its slot's count again.
#[test]
fn seeded_a_count_reset_by_a_post_given_back_fails_the_check() {
    let refused = full_keeps_the_count(Seed::CountedBeforeFull).unwrap_err();
    assert_eq!(
        refused,
        format!("answered at attempt {}", served::PASSES + 10)
    );
}
