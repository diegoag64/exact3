#[path = "store.rs"]
mod observed;
#[path = "served_catalog.rs"]
mod served_catalog;

use super::{
    Adapter, Answer, AppCollection, Door, Partition, Serve, Served, SlotKind, Stepped, Work,
};
use exact_collection_api::{Cut, Row, Value};
use exact_collection_door::{
    CollectionOp, CollectionReply, CollectionWork, Edit, OperationId, OriginHead, Write,
};
use exact_partition_writer::{ServedReport, ServedWork, Worker};
use exact_store_api::{Durability, Epoch, Refusal, StoreDirectory};
use exact_store_file_host::NativeDirectory;
use exact_sync_api::{Availability, Installed};
use exact_sync_reference::{Limits as ServerLimits, Server};
use observed::{Call, Observed};
use served_catalog::{APP, BINDING, CATALOG, ID, INCARNATION, LIMITS, NAME, SHAPE, VERSION};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

const KINDS: [SlotKind; 6] = [
    SlotKind::Open,
    SlotKind::Edit,
    SlotKind::Read,
    SlotKind::Install,
    SlotKind::Dismiss,
    SlotKind::Request,
];

fn post(adapter: &mut Adapter<'_, impl StoreDirectory, u32>, op: CollectionOp) {
    post_work(
        adapter,
        Work::Collection(CollectionWork { capability: 1, op }),
    );
}

fn post_work(adapter: &mut Adapter<'_, impl StoreDirectory, u32>, work: Work<u32>) {
    let kind = work.kind().unwrap();
    assert!(adapter.accepts(kind));
    assert!(adapter.post(work).is_none());
    assert!(
        adapter.door.queue.len() <= 1,
        "door queue length after post"
    );
    assert!(
        KINDS.into_iter().all(|kind| !adapter.accepts(kind)),
        "only one input per step can enter the door's queue"
    );
}

fn step(
    adapter: &mut Adapter<'_, impl StoreDirectory, u32>,
    store: &Observed,
) -> (Served<Answer<u32>>, Vec<Call>) {
    store.take_calls();
    let result = adapter.step();
    let calls = store.take_calls();
    assert!(
        adapter.door.queue.len() <= 1,
        "door queue length after step"
    );
    if matches!(result, Served::Ran | Served::Owed) {
        assert!(!calls.is_empty(), "{result:?} requires a store call");
    }
    (result, calls)
}

fn add(adapter: &Adapter<'_, impl StoreDirectory, u32>, counter: u64, key: &str) -> CollectionOp {
    add_at(adapter.epoch(), adapter.door.head(), counter, key)
}

fn add_at(epoch: Epoch, head: OriginHead, counter: u64, key: &str) -> CollectionOp {
    CollectionOp::Edit(Edit {
        collection: ID,
        op: OperationId { epoch, counter },
        expected_head: head,
        writes: vec![Write::Add(Row {
            shape: SHAPE,
            version: VERSION,
            fields: vec![Value::Text(key.into()), Value::Text("note".into())],
        })],
    })
}

fn adapter(
    store: &Rc<Observed>,
    path: &std::path::Path,
    rounds: u32,
) -> Adapter<'static, impl StoreDirectory, u32> {
    let door = Door::launch(
        store.directory(NativeDirectory::new(7, Default::default())),
        path,
        Partition {
            catalog: &CATALOG,
            notes_name: NAME,
            binding: BINDING,
            incarnation: INCARNATION,
            installation: [1; 16],
            limits: LIMITS,
        },
        AppCollection {
            app_id: APP,
            name: NAME,
            shape: SHAPE,
            version: VERSION,
        },
    )
    .unwrap();
    Adapter::new(door, NonZeroU32::new(rounds).unwrap())
}

#[test]
fn closing_the_adapter_counts_taken_work_and_closes_the_handle() {
    let root = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let store = Rc::new(Observed::default());
    let open = Work::Collection(CollectionWork {
        capability: 1,
        op: open_op(),
    });
    for (name, work) in [("open", open), ("request", Work::Request)] {
        let mut adapter = adapter(&store, &root.path().join(name), 4);
        post_work(&mut adapter, work);
        assert_eq!(adapter.unanswered(), 1);
        store.take_calls();
        assert_eq!(adapter.close(), Ok(()));
        assert_eq!(store.take_calls(), [Call::Close]);
    }
}

fn open_op() -> CollectionOp {
    CollectionOp::Open {
        app_id: APP.into(),
        name: NAME.into(),
    }
}

fn open(adapter: &mut Adapter<'_, impl StoreDirectory, u32>, store: &Observed) {
    post(adapter, open_op());
    assert!(matches!(
        step(adapter, store).0,
        Served::Answered(Answer::Door(Stepped::Collection {
            reply: CollectionReply::Opened(Ok(_)),
            ..
        }))
    ));
}

#[test]
fn each_first_open_retry_step_that_reports_progress_calls_the_store() {
    timed(|path, store| {
        let mut adapter = adapter(store, path, 4);
        store.refuse_commit.set(Some(Refusal::Busy));
        store.maintain_replies.replace([false].into());
        post(&mut adapter, open_op());
        let (first, calls) = step(&mut adapter, store);
        assert!(matches!(first, Served::Ran));
        assert!(calls.contains(&Call::Commit(Durability::Strict)));

        let (tending, calls) = step(&mut adapter, store);
        assert!(matches!(tending, Served::Ran));
        assert_eq!(calls, [Call::Maintain]);

        let (retry, calls) = step(&mut adapter, store);
        assert!(matches!(
            retry,
            Served::Answered(Answer::Door(Stepped::Collection {
                reply: CollectionReply::Opened(Ok(_)),
                ..
            }))
        ));
        assert!(calls.contains(&Call::Commit(Durability::Strict)));
    });
}

fn read() -> CollectionOp {
    CollectionOp::Read {
        from: Cut::Low,
        limit: 10,
    }
}

fn timed(test: impl FnOnce(&std::path::Path, &Rc<Observed>)) {
    let started = Instant::now();
    let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    test(&dir.path().join("notes"), &Rc::new(Observed::default()));
    drop(dir);
    println!("wall {:.3?}", started.elapsed());
}

// Pause outside the inbox lock, first with the edit taken and then after the
// worker reports it. At the second pause all younger work stays in the inbox.
struct PauseAroundEdit<S> {
    inner: S,
    reached: Sender<()>,
    resume: Receiver<()>,
    edit_taken: bool,
    edit_answered: bool,
}

impl<S: Serve<Work = Work<u32>>> Serve for PauseAroundEdit<S> {
    type Work = Work<u32>;

    fn epoch(&self) -> Epoch {
        self.inner.epoch()
    }

    fn accepts(&self, kind: SlotKind) -> bool {
        !self.edit_answered && self.inner.accepts(kind)
    }

    fn post(&mut self, work: Work<u32>) -> Option<Answer<u32>> {
        self.edit_taken = work.kind() == Ok(SlotKind::Edit);
        self.inner.post(work)
    }

    fn step(&mut self) -> Served<Answer<u32>> {
        if std::mem::take(&mut self.edit_answered) {
            let _ = self.reached.send(());
            let _ = self.resume.recv();
            return Served::Idle;
        }
        if std::mem::take(&mut self.edit_taken) {
            let _ = self.reached.send(());
            let _ = self.resume.recv();
            let answer = self.inner.step();
            assert!(matches!(answer, Served::Answered(_)));
            self.edit_answered = true;
            return answer;
        }
        self.inner.step()
    }

    fn unanswered(&self) -> usize {
        self.inner.unanswered()
    }

    fn close(self) -> Result<(), exact_partition_writer::Refused> {
        self.inner.close()
    }
}

#[test]
fn a_later_install_cannot_pass_work_waiting_when_an_edit_answers() {
    const WAIT: Duration = Duration::from_secs(10);
    let root = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let (wake, wakes) = mpsc::channel();
    let (reply, reports) = mpsc::channel();
    let (reached, pauses) = mpsc::channel();
    let (resume, resumes) = mpsc::channel();
    let worker: Worker<u32, Work<u32>> = Worker::start_serving(
        root.path().join("notes"),
        move |path, run| {
            run.serve(Ok(PauseAroundEdit {
                inner: adapter(&Rc::default(), path, 4),
                reached,
                resume: resumes,
                edit_taken: false,
                edit_answered: false,
            }));
        },
        move |report| reply.send(report).map_err(|error| error.0),
        move || wake.send(()).unwrap(),
    )
    .unwrap();
    // Drop the sender before the worker so an assertion can unwind at either pause.
    let resume = resume;
    let next = || loop {
        if let Ok(report) = reports.try_recv() {
            break report;
        }
        wakes
            .recv_timeout(WAIT)
            .expect("a report should wake the owner");
        worker.pumped();
    };
    let post = |capability, op| {
        worker
            .post(Work::Collection(CollectionWork { capability, op }))
            .unwrap()
    };
    let ServedReport::Launched(Ok(epoch)) = next() else {
        panic!("expected successful launch");
    };
    post(0, open_op());
    let ServedReport::Answered(Answer::Door(Stepped::Collection {
        reply: CollectionReply::Opened(Ok(head)),
        ..
    })) = next()
    else {
        panic!("expected a successful open");
    };
    post(1, add_at(epoch, head, 1, "local"));
    pauses.recv_timeout(WAIT).expect("the worker took the edit");
    post(2, read());
    worker.post(Work::Request).unwrap();
    post(3, read());
    resume.send(()).unwrap();
    pauses
        .recv_timeout(WAIT)
        .expect("the worker answered the edit");
    assert!(matches!(
        next(),
        ServedReport::Answered(Answer::Door(Stepped::Collection {
            capability: 2,
            reply: CollectionReply::Read(Err(_)),
        }))
    ));
    assert!(matches!(
        next(),
        ServedReport::Answered(Answer::Door(Stepped::Collection {
            capability: 1,
            reply: CollectionReply::Edited(_),
        }))
    ));
    worker.post(Work::Install(vec![])).unwrap();
    resume.send(()).unwrap();

    let request = next();
    assert!(
        matches!(request, ServedReport::Answered(Answer::Request(Some(_)))),
        "the waiting request must answer before the install, got {request:?}"
    );
    assert!(matches!(
        next(),
        ServedReport::Answered(Answer::Door(Stepped::Collection {
            capability: 3,
            reply: CollectionReply::Read(Ok(_)),
        }))
    ));
    assert!(matches!(
        next(),
        ServedReport::Answered(Answer::Door(Stepped::Installed(_)))
    ));
}

#[test]
fn each_ran_or_owed_step_calls_the_store_and_the_door_takes_one_post() {
    timed(|path, store| {
        let mut adapter = adapter(store, path, 4);
        open(&mut adapter, store);

        store.maintain_replies.replace([true, false].into());
        let (owed, calls) = step(&mut adapter, store);
        assert!(matches!(owed, Served::Owed));
        assert_eq!(calls, [Call::Maintain]);
        let (idle, calls) = step(&mut adapter, store);
        assert!(matches!(idle, Served::Idle));
        assert_eq!(calls, [Call::Maintain]);
        let (idle, calls) = step(&mut adapter, store);
        assert!(matches!(idle, Served::Idle));
        assert!(calls.is_empty());

        let edit = add(&adapter, 1, "busy");
        post(&mut adapter, edit);
        store.refuse_commit.set(Some(Refusal::Busy));
        assert!(matches!(step(&mut adapter, store).0, Served::Ran));
        post(
            &mut adapter,
            CollectionOp::Read {
                from: Cut::Low,
                limit: 10,
            },
        );
        assert!(matches!(step(&mut adapter, store).0, Served::Answered(_)));
        assert!(KINDS.into_iter().all(|kind| !adapter.accepts(kind)));
        store.maintain_replies.replace([false].into());
        let (ran, calls) = step(&mut adapter, store);
        assert!(matches!(ran, Served::Ran));
        assert_eq!(calls, [Call::Maintain]);
        assert!(matches!(step(&mut adapter, store).0, Served::Answered(_)));

        let edit = add(&adapter, 2, "held");
        post(&mut adapter, edit);
        store.lose_commit.set(Some(true));
        store.refuse_open.set(Some(Refusal::Busy));
        assert!(matches!(step(&mut adapter, store).0, Served::Ran));
        assert!(KINDS.into_iter().all(|kind| !adapter.accepts(kind)));
        store.refuse_open.set(Some(Refusal::Busy));
        let epoch = adapter.epoch();
        let (owed, calls) = step(&mut adapter, store);
        assert!(matches!(owed, Served::Owed));
        assert_eq!(calls, [Call::Open(epoch)]);
        assert!(matches!(step(&mut adapter, store).0, Served::Answered(_)));
    });
}

#[test]
fn a_read_stays_in_its_slot_until_the_busy_install_answers() {
    timed(|path, store| {
        let mut adapter = adapter(store, path, 4);
        open(&mut adapter, store);
        let edit = add(&adapter, 1, "local");
        post(&mut adapter, edit);
        assert!(matches!(step(&mut adapter, store).0, Served::Answered(_)));
        post_work(&mut adapter, Work::Request);
        let Served::Answered(Answer::Request(Some(bytes))) = step(&mut adapter, store).0 else {
            panic!("expected request bytes");
        };
        let mut server = Server::start(INCARNATION, ServerLimits::V1, 0);
        server.register([1; 16]);
        post_work(&mut adapter, Work::Install(server.request(&bytes)));
        store.refuse_commit.set(Some(Refusal::Busy));
        assert!(matches!(step(&mut adapter, store).0, Served::Ran));
        assert!(
            !adapter.accepts(SlotKind::Read),
            "the read must stay in the worker's slot during an install retry"
        );
        store.maintain_replies.replace([false].into());
        assert!(matches!(step(&mut adapter, store).0, Served::Ran));
        assert!(!adapter.accepts(SlotKind::Read));
        assert!(adapter.door.queue.is_empty());
        assert!(matches!(
            step(&mut adapter, store).0,
            Served::Answered(Answer::Door(Stepped::Installed(Installed::Installed)))
        ));
        post(&mut adapter, read());
        assert!(matches!(
            step(&mut adapter, store).0,
            Served::Answered(Answer::Door(Stepped::Collection {
                reply: CollectionReply::Read(Ok(_)),
                ..
            }))
        ));
        post_work(&mut adapter, Work::Request);
        assert!(matches!(
            step(&mut adapter, store).0,
            Served::Answered(Answer::Request(Some(_)))
        ));
    });
}

fn fence_idle(adapter: &mut Adapter<'_, impl StoreDirectory, u32>, store: &Observed) {
    store
        .refuse_maintain
        .set(Some(Refusal::HostFailure("lost lease".into())));
    store.refuse_open.set(Some(Refusal::Busy));
    assert!(matches!(step(adapter, store).0, Served::Ran));
    assert!(matches!(
        adapter.door.availability(),
        Availability::Failed(_)
    ));
    store.opened_durable.set(Some(false));
    store.refuse_commit.set(Some(Refusal::Busy));
}

#[test]
fn unheld_busy_certification_recovers_and_serves_a_read() {
    timed(|path, store| {
        let mut adapter = adapter(store, path, 4);
        open(&mut adapter, store);
        let edit = add(&adapter, 1, "saved");
        post(&mut adapter, edit);
        assert!(matches!(step(&mut adapter, store).0, Served::Answered(_)));
        fence_idle(&mut adapter, store);
        let (round, calls) = step(&mut adapter, store);
        assert_eq!(adapter.door.availability(), Availability::Opened);
        assert!(calls.iter().any(|call| matches!(call, Call::Commit(_))));
        assert!(
            matches!(round, Served::Owed),
            "paused certification still owes recovery, got {round:?}"
        );
        store.maintain_replies.replace([false].into());
        assert!(matches!(step(&mut adapter, store).0, Served::Owed));
        assert!(matches!(step(&mut adapter, store).0, Served::Ran));
        assert_eq!(adapter.door.availability(), Availability::Ready);
        assert_eq!(adapter.rounds_left, 4);
        post(&mut adapter, read());
        let Served::Answered(Answer::Door(Stepped::Collection {
            reply: CollectionReply::Read(Ok(window)),
            ..
        })) = step(&mut adapter, store).0
        else {
            panic!("expected a window after recovery");
        };
        assert_eq!(window.rows.len(), 1);
        assert_eq!(window.rows[0].row.fields[0], Value::Text("saved".into()));
    });
}

#[test]
fn unheld_busy_certification_retires_at_the_round_bound() {
    timed(|path, store| {
        let mut adapter = adapter(store, path, 3);
        open(&mut adapter, store);
        fence_idle(&mut adapter, store);
        let mut commits = 0;
        for _ in 0..3 {
            store.refuse_commit.set(Some(Refusal::Busy));
            store.maintain_replies.replace([false].into());
            let (_, calls) = step(&mut adapter, store);
            commits += calls
                .iter()
                .filter(|call| matches!(call, Call::Commit(_)))
                .count();
        }
        assert!(
            adapter.door.retired(),
            "continued busy certification must retire at the bound"
        );
        assert_eq!(
            commits, 2,
            "one reopen and one recertification refused busy"
        );
        assert_eq!(adapter.rounds_left, 0);
        assert!(matches!(step(&mut adapter, store), (Served::Idle, calls) if calls.is_empty()));
    });
}

#[test]
fn superseded_resume_leaves_no_storeless_recovery_steps() {
    timed(|path, store| {
        store.refuse_get_many.set(Some(Refusal::Superseded {
            requested: 1,
            recorded: 2,
        }));
        let mut adapter = adapter(store, path, 4);
        assert!(store.take_calls().contains(&Call::GetMany));
        for _ in 0..4 {
            assert!(matches!(step(&mut adapter, store), (Served::Idle, calls) if calls.is_empty()));
        }
        assert!(adapter.door.retired());
    });
}
