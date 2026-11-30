#[path = "fixture.rs"]
mod fixture;

use crate::Writer;
use exact_sync_api::Availability;
use fixture::{native, partition, root};

#[test]
fn grant_reopen_replaces_its_identifier() {
    let root = root();
    let mut writer =
        Writer::<_, ()>::launch(native(), &root.path().join("notes"), partition(1)).unwrap();
    let mut seen = vec![writer.grant.lease().id];
    for _ in 0..2 {
        writer.grant.lease().engine = None;
        assert!(writer.recover().is_none());
        assert_eq!(writer.availability(), Availability::Ready);
        let id = writer.grant.lease().id;
        assert!(
            !seen.contains(&id),
            "a reopened grant must have a new identifier"
        );
        seen.push(id);
    }
    println!("grant identifiers {seen:?}");
}

#[path = "store.rs"]
mod store;

use std::rc::Rc;

use crate::{Posted, Reply, Work};
use exact_store_api::{Durability, Refusal};
use exact_sync_api::{CallError, Failure};
use exact_sync_device::Error;
use store::{Call, Observed};

#[test]
fn idle_steps_pay_busy_commit_debt_the_engine_does_not_owe() {
    let root = root();
    let observed = Rc::new(Observed::default());
    let mut writer = Writer::launch(
        observed.directory(native()),
        &root.path().join("notes"),
        partition(1),
    )
    .unwrap();
    // Clear the collection and handle marks before the certification attempts.
    let mut lease = writer.grant.lease();
    let engine = lease.engine.as_mut().unwrap();
    while engine.maintain().unwrap() {}
    drop(lease);
    assert!(!writer.owed());
    observed.take_calls();

    observed
        .refuse_commits
        .borrow_mut()
        .extend([Refusal::Busy, Refusal::Busy]);
    writer.post(Posted {
        capability: (),
        work: Work::Certify,
    });
    let answer = writer.step().expect("certification must answer");
    assert!(matches!(
        answer.reply,
        Reply::Certified(Availability::Failed(cause))
            if *cause == Failure::Certify(CallError::Store(Error::Collection(exact_collection_api::Refusal::Busy)))
    ));
    let calls: Vec<_> = observed
        .take_calls()
        .into_iter()
        .filter(|call| matches!(call, Call::Commit(_) | Call::Maintain | Call::Open(_)))
        .collect();
    let commit = Call::Commit(Durability::Strict);
    assert_eq!(calls, [commit, Call::Maintain, commit]);
    assert!(writer.owed());

    assert!(writer.step().is_none());
    assert_eq!(observed.take_calls(), [Call::Maintain]);
}

#[test]
fn a_busy_read_after_two_busy_commits_runs_no_slice_and_no_commit() {
    use exact_sync_api::{Batch, Commit, Edit, Port};

    let root = root();
    let observed = Rc::new(Observed::default());
    let writer = Writer::<_, ()>::launch(
        observed.directory(native()),
        &root.path().join("notes"),
        partition(1),
    )
    .unwrap();
    let mut port = writer.grant.port(partition(1));
    port.load().unwrap();
    observed.take_calls();
    observed
        .refuse_commits
        .borrow_mut()
        .extend([Refusal::Busy, Refusal::Busy]);
    let batch = Batch {
        strict: true,
        device_only: vec![Edit {
            key: b"draft".to_vec(),
            value: Some(b"value".to_vec()),
        }],
        ..Batch::default()
    };

    let busy = |answer| {
        matches!(
            answer,
            Commit::Failed(Error::Collection(exact_collection_api::Refusal::Busy))
        )
    };
    assert!(busy(port.commit(&batch)));
    let commit = Call::Commit(Durability::Strict);
    let calls = observed.take_calls();
    assert_eq!(calls.iter().filter(|call| **call == commit).count(), 2);
    assert!(calls.contains(&Call::Maintain));
    assert_eq!(calls.last(), Some(&commit));

    port.load().unwrap();
    observed.take_calls();
    observed.fail_get.set(Some(Refusal::Busy));
    let second = port.commit(&batch);
    let calls = observed.take_calls();
    assert!(
        !calls.contains(&Call::Maintain),
        "a refused preparation read must not run a slice"
    );
    assert!(
        !calls.contains(&commit),
        "a refused preparation read must not commit"
    );
    assert_eq!(calls, [Call::Get]);
    assert!(busy(second));
}

#[test]
fn busy_commit_service_stops_at_its_bound_and_tends_the_rest_when_idle() {
    use super::BUSY_COMMIT_SLICE_LIMIT;

    let root = root();
    let observed = Rc::new(Observed::default());
    let mut writer = Writer::launch(
        observed.directory(native()),
        &root.path().join("notes"),
        partition(1),
    )
    .unwrap();
    observed.take_calls();
    observed
        .refuse_commits
        .borrow_mut()
        .push_back(Refusal::Busy);
    // Every slice reports further debt. The fixture fails if the step takes an extra slice.
    observed
        .maintain_replies
        .replace(Some([true; BUSY_COMMIT_SLICE_LIMIT].into()));
    writer.post(Posted {
        capability: (),
        work: Work::Certify,
    });
    let answer = writer.step().expect("bounded service must finish the step");
    let calls = observed.take_calls();
    assert_eq!(
        calls.iter().filter(|call| **call == Call::Maintain).count(),
        BUSY_COMMIT_SLICE_LIMIT
    );
    assert_eq!(
        calls
            .iter()
            .filter(|call| matches!(call, Call::Commit(_)))
            .count(),
        1
    );
    assert!(matches!(
        answer.reply,
        Reply::Certified(Availability::Failed(cause))
            if *cause == Failure::Certify(CallError::Store(Error::Collection(exact_collection_api::Refusal::Busy)))
    ));
    assert!(writer.owed());

    observed
        .maintain_replies
        .replace(Some([true, false].into()));
    assert!(writer.step().is_none());
    assert_eq!(observed.take_calls(), [Call::Maintain]);
    assert!(writer.owed());
    assert!(writer.step().is_none());
    assert_eq!(observed.take_calls(), [Call::Maintain]);
    assert!(!writer.owed());
}

#[test]
fn busy_commit_reapplies_when_the_last_allowed_slice_pays_the_debt() {
    use super::BUSY_COMMIT_SLICE_LIMIT;

    let root = root();
    let observed = Rc::new(Observed::default());
    let mut writer = Writer::launch(
        observed.directory(native()),
        &root.path().join("notes"),
        partition(1),
    )
    .unwrap();
    observed.take_calls();
    let mut replies = [true; BUSY_COMMIT_SLICE_LIMIT];
    replies[BUSY_COMMIT_SLICE_LIMIT - 1] = false;
    observed.maintain_replies.replace(Some(replies.into()));
    observed
        .refuse_commits
        .borrow_mut()
        .push_back(Refusal::Busy);
    writer.post(Posted {
        capability: (),
        work: Work::Certify,
    });
    let answer = writer
        .step()
        .expect("the step must return the retry's answer");
    let commit = Call::Commit(Durability::Strict);
    let calls: Vec<_> = observed
        .take_calls()
        .into_iter()
        .filter(|call| *call == Call::Maintain || matches!(call, Call::Commit(_)))
        .collect();
    let mut expected = vec![commit];
    expected.extend([Call::Maintain; BUSY_COMMIT_SLICE_LIMIT]);
    expected.push(commit);
    assert_eq!(calls, expected);
    assert!(matches!(
        answer.reply,
        Reply::Certified(Availability::Ready)
    ));
}

#[test]
fn a_later_open_refusal_cannot_clear_retirement() {
    use exact_collection_api::Refusal as CollectionRefusal;

    let root = root();
    let observed = Rc::new(Observed::default());
    let writer = Writer::<_, ()>::launch(
        observed.directory(native()),
        &root.path().join("notes"),
        partition(1),
    )
    .unwrap();
    let mut lease = writer.grant.lease();
    lease.engine = None;
    let epoch = writer.epoch();
    observed.refuse_open.set(Some(Refusal::Superseded {
        requested: epoch,
        recorded: epoch + 1,
    }));
    assert_eq!(lease.reopen(), Err(CollectionRefusal::LostAuthority));
    assert!(lease.retired);

    observed.refuse_open.set(Some(Refusal::Full));
    assert_eq!(lease.reopen(), Err(CollectionRefusal::Full));
    assert!(lease.retired);
}
