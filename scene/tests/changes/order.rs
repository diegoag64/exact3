//! A change names its base and its own revision: a consumer that fell behind catches up in
//! one change made against the revision it acknowledged.
use super::{notes, Seed};
use exact_scene::*;

/// Hold revision 10, publish 11 and 12 and replace each before it is taken, then take 13.
/// Seeded, 11 and 12 are taken and acknowledged though the consumer never applied them, so 13
/// is made against 12, and is labelled as made against 10.
fn catch_up(seeded: bool) -> Result<(), String> {
    let walks = notes(Seed::Unseeded).applied;
    assert!(walks.len() >= 13, "the slice publishes at least 13 revisions");
    let (mut producer, mut consumer) = (Producer::new(1, 1)?, Snapshot::default());
    for (i, walk) in walks.iter().enumerate().take(12) {
        if i >= 10 && !seeded {
            producer.offer(walk.clone())?;
            continue;
        }
        let r = producer.next(walk.clone())?.ok_or("each walk differs from the last")?;
        if i < 10 {
            consumer.apply(&r)?;
        }
        let revision = r.header.revision;
        producer.acknowledge(&Acknowledgement { session: 1, generation: 1, revision })?;
    }
    let mut change = producer.next(walks[12].clone())?.ok_or("the walk differs")?;
    assert_eq!(change.header.revision, 13);
    if seeded {
        assert_eq!(change.header.base, 12);
        change.header.base = 10;
    }
    assert_eq!((change.header.base, change.header.whole), (10, 0));
    consumer.apply(&change)?;
    match consumer.tables() == walks[12] {
        true => Ok(()),
        false => Err("revision 13 applied is not the fresh walk".into()),
    }
}

#[test]
fn a_consumer_that_fell_behind_catches_up_in_one_change() {
    assert_eq!(catch_up(false), Ok(()));
}

#[test]
fn seeded_a_change_made_against_a_revision_the_consumer_never_applied() {
    assert_eq!(catch_up(true), Err("revision 13 applied is not the fresh walk".into()));
}

#[test]
fn an_acknowledgement_names_a_published_revision() {
    let walks = notes(Seed::Unseeded).applied;
    let mut producer = Producer::new(1, 1).unwrap();
    let first = producer.next(walks[0].clone()).unwrap().unwrap();
    let ack = |revision| Acknowledgement { session: 1, generation: 1, revision };
    assert!(producer.acknowledge(&ack(5)).unwrap_err().contains("was not published"));
    let other = Acknowledgement { session: 2, ..ack(1) };
    assert!(producer.acknowledge(&other).unwrap_err().contains("another session"));
    producer.acknowledge(&ack(first.header.revision)).unwrap();
    producer.refused();
    let again = producer.next(walks[0].clone()).unwrap().expect("a refusal is answered whole");
    assert_eq!((again.header.whole, again.header.revision), (1, 2));
}
