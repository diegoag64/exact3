use std::{cell::RefCell, path::Path, rc::Rc};

use exact_collection::Engine;
use exact_collection_api::Value;
use exact_store_api::{Refusal, StoreDirectory};
use exact_sync_api::{
    Availability, Dismissed, Edit, Edited, Handle, Installed, Poll, ViewRow, Write, Written,
};
use exact_sync_client::notes;
use exact_sync_reference::{Limits, Server};
use exact_sync_writer::{Held, Posted, Reply, Work, Writer};

use super::{
    native, partition, road::add, root, step, Call, LostCommit, Observed, BINDING, CATALOG,
    INCARNATION,
};

pub fn draft(value: &[u8]) -> Edit {
    Edit {
        key: b"draft".to_vec(),
        value: Some(value.to_vec()),
    }
}

pub fn stored_draft(engine: &Engine<'_, impl exact_store_api::Store>) -> Option<Vec<Value>> {
    engine
        .lookup(
            BINDING.drafts.collection,
            &[Value::Bytes(b"draft".to_vec())],
        )
        .unwrap()
        .map(|row| row.fields)
}

fn certify<D: StoreDirectory>(writer: &mut Writer<'_, D, usize>) {
    assert!(matches!(
        step(writer, 0, Work::Certify),
        Reply::Certified(Availability::Ready)
    ));
}

fn post<D: StoreDirectory>(writer: &mut Writer<'_, D, usize>, capability: usize, work: Work) {
    writer.post(Posted { capability, work });
}

fn write(title: &[u8], edits: Vec<Edit>) -> Work {
    Work::Write {
        intent: add(title),
        edits,
    }
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Write,
    Dismiss,
    Edit,
    Install,
}

struct Expected {
    held: Held,
    reply: Reply,
    window: Vec<ViewRow>,
    writes: Vec<Write>,
    draft: Option<Vec<u8>>,
    position: u64,
}

fn prepare<D: StoreDirectory>(
    writer: &mut Writer<'_, D, usize>,
    kind: Kind,
    applied: bool,
) -> (Work, Expected) {
    let handle = Handle {
        installation: [1; 16],
        number: 1,
    };
    let mut expected = Expected {
        held: Held::Edit,
        reply: Reply::Edited(Edited::Edited),
        window: vec![],
        writes: vec![],
        draft: None,
        position: 0,
    };
    let work = match kind {
        Kind::Write => {
            let (operation, key) =
                notes::encode_saved(&add(b"new"), handle.installation, 1).unwrap();
            expected.held = Held::Write {
                handle,
                key: key.clone(),
            };
            expected.reply = Reply::Written(if applied {
                expected.writes.push(Write {
                    handle,
                    refused: None,
                    operation,
                });
                expected.window.push(ViewRow {
                    key: key.clone().unwrap(),
                    row: notes::row(b"new", b""),
                    pending: true,
                });
                expected.draft = Some(b"new".to_vec());
                Written::Saved { handle, key }
            } else {
                Written::NotApplied
            });
            write(b"new", vec![draft(b"new")])
        }
        Kind::Dismiss => {
            let too_long = [b'x'; 65];
            assert!(
                matches!(step(writer, 1, write(&too_long, vec![draft(b"old")])), Reply::Written(Written::Saved { handle: saved, .. }) if saved == handle)
            );
            let mut server = Server::start(INCARNATION, Limits::V1, 0);
            server.register(handle.installation);
            let bytes = server.request(&writer.request().unwrap());
            assert!(matches!(
                step(writer, 2, Work::Install(bytes)),
                Reply::Installed(Installed::Installed)
            ));
            assert_eq!(writer.poll(handle), Some(Ok(Poll::Refused(1))));
            expected.position = 1;
            expected.held = Held::Dismiss;
            expected.reply = Reply::Dismissed(if applied {
                Dismissed::Dismissed
            } else {
                let (operation, _) =
                    notes::encode_saved(&add(&too_long), handle.installation, 1).unwrap();
                expected.writes.push(Write {
                    handle,
                    refused: Some(1),
                    operation,
                });
                Dismissed::NotApplied
            });
            expected.draft = Some(if applied { b"new" } else { b"old" }.to_vec());
            Work::Dismiss {
                handle,
                edits: vec![draft(b"new")],
            }
        }
        Kind::Edit => {
            expected.draft = Some(b"new".to_vec());
            Work::Edit(vec![draft(b"new")])
        }
        Kind::Install => {
            let mut server = Server::start(INCARNATION, Limits::V1, 0);
            server.register(handle.installation);
            server.other(&notes::operation(0, b"remote", Some(b"new")).unwrap());
            expected.held = Held::Install;
            expected.reply = Reply::Installed(Installed::Reopened);
            if applied {
                expected.window.push(ViewRow {
                    key: b"remote".to_vec(),
                    row: notes::row(b"new", b""),
                    pending: false,
                });
                expected.position = 1;
            }
            Work::Install(server.request(&writer.request().unwrap()))
        }
    };
    (work, expected)
}

fn image_after_close(path: &Path, epoch: u64, expected: Expected) {
    let mut reopened = Writer::launch(native(), path, partition(2)).unwrap();
    assert_eq!(reopened.window(), Some(expected.window));
    certify(&mut reopened);
    assert_eq!(reopened.writes(), Some(expected.writes));
    assert_eq!(reopened.epoch(), epoch + 1);
    drop(reopened);

    let store = native().open(path, epoch + 1).unwrap();
    let engine = Engine::new_with_local_collections(&CATALOG, store).unwrap();
    assert_eq!(
        stored_draft(&engine),
        expected
            .draft
            .map(|value| vec![Value::Bytes(b"draft".to_vec()), Value::Bytes(value)])
    );
    let tokens = engine.resume(BINDING.source).unwrap().tokens;
    let position = if tokens.is_empty() {
        0
    } else {
        u64::from_be_bytes(tokens.try_into().unwrap())
    };
    assert_eq!(position, expected.position);
}

#[test]
fn native_lost_calls_answer_once_from_the_store() {
    for kind in [Kind::Write, Kind::Dismiss, Kind::Edit, Kind::Install] {
        for applied in [false, true] {
            for defer in [false, true] {
                println!("{kind:?}, applied={applied}, defer={defer}");
                let root = root();
                let path = root.path().join("notes");
                let observed = Rc::new(Observed::default());
                let mut writer =
                    Writer::launch(observed.directory(native()), &path, partition(1)).unwrap();
                certify(&mut writer);
                let (work, expected) = prepare(&mut writer, kind, applied);
                observed.take_calls();
                observed.lose_commit.set(Some(LostCommit { applied }));
                observed.fail_open.set(defer);
                post(&mut writer, 3, work);
                let stepped = writer.step();
                let calls = observed.take_calls();
                let commits = calls
                    .iter()
                    .filter(|call| matches!(call, Call::Commit(_)))
                    .count();
                let wanted = if matches!(kind, Kind::Edit) && !defer {
                    2
                } else {
                    1
                };
                assert_eq!(commits, wanted, "only edits can replay, once");
                assert!(calls.contains(&Call::Open(writer.epoch())));
                let answer = if defer {
                    assert!(
                        stepped.is_none(),
                        "a call with unknown outcome keeps its capability"
                    );
                    assert_eq!(writer.held(), Some(expected.held.clone()));
                    assert_eq!(writer.availability(), Availability::Unsettled);
                    assert!(writer.failure().is_some());
                    assert!(writer.step().is_none());
                    assert_eq!(observed.take_calls(), []);
                    writer.recover()
                } else {
                    stepped
                }
                .expect("the successful round must answer");
                assert_eq!(answer.capability, 3);
                match (answer.reply, &expected.reply) {
                    (Reply::Written(answer), Reply::Written(expected)) => {
                        assert_eq!(&answer, expected)
                    }
                    (Reply::Dismissed(answer), Reply::Dismissed(expected)) => {
                        assert_eq!(&answer, expected)
                    }
                    (Reply::Edited(answer), Reply::Edited(expected)) => {
                        assert_eq!(&answer, expected)
                    }
                    (Reply::Installed(answer), Reply::Installed(expected)) => {
                        assert_eq!(&answer, expected)
                    }
                    (answer, expected) => panic!("expected {expected:?}, got {answer:?}"),
                }
                assert!(
                    writer.recover().is_none(),
                    "a capability is answered exactly once"
                );
                assert_eq!(writer.held(), None);
                assert_eq!(writer.availability(), Availability::Ready);
                assert_eq!(writer.window().as_ref(), Some(&expected.window));
                assert_eq!(
                    writer.writes().as_ref(),
                    Some(&expected.writes),
                    "recovery never posts the intent again"
                );
                assert!(writer.step().is_none());
                let epoch = writer.epoch();
                drop(writer);
                image_after_close(&path, epoch, expected);
            }
        }
    }
}

#[test]
fn three_posts_wait_behind_the_held_capability() {
    let root = root();
    let observed = Rc::new(Observed::default());
    let mut writer = Writer::launch(
        observed.directory(native()),
        &root.path().join("notes"),
        partition(1),
    )
    .unwrap();
    certify(&mut writer);
    observed.lose_commit.set(Some(LostCommit { applied: true }));
    observed.fail_load_on_open.set(Some(Refusal::Full));
    post(&mut writer, 1, write(b"held", vec![]));
    assert!(writer.step().is_none());
    assert!(matches!(writer.held(), Some(Held::Write { .. })));
    assert!(matches!(
        writer.failure(),
        Some(exact_sync_api::Failure::Load(_))
    ));
    assert!(!writer.owed());
    observed.take_calls();
    assert!(writer.step().is_none());
    assert_eq!(
        observed.take_calls(),
        [],
        "an empty step leaves maintenance waiting too"
    );
    for capability in [2, 3, 4] {
        post(&mut writer, capability, write(b"queued", vec![]));
    }
    for _ in 0..3 {
        assert!(
            writer.step().is_none(),
            "queued work must wait for recovery"
        );
        assert_eq!(observed.take_calls(), []);
    }
    let recovered = writer.recover().unwrap();
    assert_eq!(
        recovered.capability, 1,
        "deliver to the site that lost its answer"
    );
    assert!(
        matches!(recovered.reply, Reply::Written(Written::Saved { handle, .. }) if handle.number == 1)
    );
    for capability in [2, 3, 4] {
        let answer = writer.step().unwrap();
        assert_eq!(answer.capability, capability);
        assert!(
            matches!(answer.reply, Reply::Written(Written::Saved { handle, .. }) if handle.number == capability as u64)
        );
    }
    assert_eq!(writer.waiting(), Some(4));
    assert!(writer.step().is_none());
}

#[test]
fn recovery_releases_its_window_and_answers_no_unheld_call() {
    let root = root();
    let observed = Rc::new(Observed::default());
    let mut writer = Writer::launch(
        observed.directory(native()),
        &root.path().join("notes"),
        partition(1),
    )
    .unwrap();
    certify(&mut writer);
    let (work, _) = prepare(&mut writer, Kind::Install, true);
    assert!(matches!(
        step(&mut writer, 1, work),
        Reply::Installed(Installed::Installed)
    ));
    let rows = writer.window();
    assert_eq!(rows.as_ref().unwrap().len(), 1);
    for _ in 0..2 {
        observed.take_calls();
        assert!(writer.recover().is_none());
        assert_eq!(writer.availability(), Availability::Ready);
        assert_eq!(writer.window(), rows);
        assert!(
            observed.take_calls().contains(&Call::Range),
            "recovery loaded its stored position"
        );
    }
}

#[test]
fn dropping_the_writer_drops_held_and_posted_capabilities() {
    struct Capability(usize, Rc<RefCell<Vec<usize>>>);
    impl Drop for Capability {
        fn drop(&mut self) {
            self.1.borrow_mut().push(self.0);
        }
    }
    let root = root();
    let path = root.path().join("notes");
    let observed = Rc::new(Observed::default());
    let drops = Rc::new(RefCell::new(Vec::new()));
    let mut writer = Writer::launch(observed.directory(native()), &path, partition(1)).unwrap();
    writer.post(Posted {
        capability: Capability(0, Rc::clone(&drops)),
        work: Work::Certify,
    });
    assert!(matches!(
        writer.step().unwrap().reply,
        Reply::Certified(Availability::Ready)
    ));
    observed.lose_commit.set(Some(LostCommit { applied: true }));
    observed.fail_open.set(true);
    writer.post(Posted {
        capability: Capability(1, Rc::clone(&drops)),
        work: write(b"held", vec![]),
    });
    assert!(writer.step().is_none());
    writer.post(Posted {
        capability: Capability(2, Rc::clone(&drops)),
        work: write(b"queued", vec![]),
    });
    assert_eq!(*drops.borrow(), [0]);
    observed.take_calls();
    drop(writer);
    drops.borrow_mut().sort_unstable();
    assert_eq!(*drops.borrow(), [0, 1, 2]);
    assert!(observed.take_calls().is_empty());
    let mut reopened = Writer::launch(native(), &path, partition(2)).unwrap();
    certify(&mut reopened);
    assert_eq!(reopened.waiting(), Some(1));
    assert_eq!(
        notes::row_parts(&reopened.window().unwrap()[0].row)
            .unwrap()
            .0,
        b"held"
    );
}
