//! What a device host does with an origin app, through public entries alone: it holds the
//! envelope its build baked (the session's Notes fixture compiled by
//! `contract::compile_path_ported`, as a device build compiles it), launches the partition's
//! writer over a store directory with the catalog the envelope declares, opens a
//! `Collecting` on the envelope through `Collecting::new` (no source map, no compiler), and
//! pumps. Commit 0 shows the screen with an empty window and releases the collection's
//! open; a row added through the screen is in the window in place and after both relaunch.
//! The seeds: a relaunch over another directory, whose window is empty, and an engine
//! opened on the envelope's plan alone, refused by name.

#![cfg(unix)]

use exact_collection_door::{CollectionKind, Collections};
use exact_engine_api::{
    Acknowledgement, Answered, Engine, Event, Metrics, Node, Platform, Question, Verdict,
};
use exact_engine_interim::{Links, DEFAULT_VIEWPORT};
use exact_engine_origin::{Collecting, CollectionCapability, Origin};
use exact_partition_writer::{Answer, Posted, Report, Start, Worker};
use exact_plan::collection::{Admission, CollectionPlan};
use exact_plan::Value;
use exact_runner::runner::Draws;
use exact_store_file_host::{collection_partition, NativeDirectory};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// How long the test waits for a report before it fails.
const BOUND: Duration = Duration::from_secs(120);

/// The envelope a device build bakes for the fixture.
fn baked() -> Vec<u8> {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../session/tests/fixtures/origin-notes/app.contract");
    match contract::compile_path_ported(&fixture).unwrap() {
        contract::PortCompiled::Collection(app) => app.envelope,
        contract::PortCompiled::Ordinary(..) => panic!("the fixture declares a collection"),
    }
}

/// The host's measure.
struct Fixed;

impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}

/// The owner's wake: a count, and a condition variable the pump waits on.
#[derive(Default)]
struct Signal {
    wakes: Mutex<u64>,
    changed: Condvar,
}

impl Signal {
    fn wake(&self) {
        *self.wakes.lock().unwrap() += 1;
        self.changed.notify_all();
    }

    /// Wait until the count passes `seen`; the count.
    fn after(&self, seen: u64) -> u64 {
        let wakes = self.wakes.lock().unwrap();
        let (wakes, _) = (self.changed)
            .wait_timeout_while(wakes, BOUND, |wakes| *wakes == seen)
            .unwrap();
        *wakes
    }
}

/// One launch of a device host: the writer over `path`, then the engine at its epoch.
struct Host {
    engine: Collecting,
    worker: Worker<CollectionCapability>,
    reports: Receiver<Report<CollectionCapability>>,
    signal: Arc<Signal>,
    seen: u64,
    outstanding: usize,
}

/// How a host opens its engine: the envelope's bytes, the session, the origin.
type Open = fn(&[u8], u64, Origin) -> Result<Collecting, String>;

/// The device host's entry: the envelope alone.
fn on_envelope(envelope: &[u8], session: u64, origin: Origin) -> Result<Collecting, String> {
    let host = Box::new(Fixed);
    Collecting::new(
        envelope,
        session,
        host,
        DEFAULT_VIEWPORT,
        Links::ALL,
        origin,
    )
}

impl Host {
    fn launch(envelope: &[u8], path: &Path, open: Open, draws: Draws) -> Result<Self, String> {
        let opened = CollectionPlan::decode(envelope, Admission::Open).unwrap();
        let app_id = opened.plan().app_id.clone();
        let name = opened.declaration().name.clone();
        let partition = collection_partition(&app_id, &name);
        let start = Start {
            directory: move || NativeDirectory::new(partition, Default::default()),
            path: path.to_owned(),
            schema: exact_engine_origin::descriptor(&opened, &app_id)?,
            app_id: app_id.clone(),
            name,
        };
        let (send, reports) = mpsc::channel();
        let signal = Arc::new(Signal::default());
        let waker = signal.clone();
        let reply = move |report| drop(send.send(report));
        let worker = Worker::start(start, reply, move || waker.wake()).unwrap();
        let seen = signal.after(0);
        worker.pumped();
        let epoch = match reports.try_recv() {
            Ok(Report::Launched(Ok(epoch))) => epoch,
            other => panic!("the first report is the launch: {other:?}"),
        };
        let origin = Origin {
            app_id,
            epoch,
            draws,
        };
        let engine = open(envelope, 7, origin)?;
        Ok(Self {
            engine,
            worker,
            reports,
            signal,
            seen,
            outstanding: 0,
        })
    }

    /// Take and acknowledge every revision; how many there were.
    fn present(&mut self) -> usize {
        let mut presented = 0;
        while let Some(revision) = self.engine.take_revision().unwrap() {
            let h = revision.header;
            let shown = Acknowledgement::new(h.session, h.revision, h.generation);
            assert_eq!(self.engine.acknowledge(shown), Verdict::Accepted);
            presented += 1;
        }
        presented
    }

    /// Post the door's released work and pump answers until nothing is outstanding; the
    /// kinds answered, in order.
    fn serve(&mut self) -> Vec<CollectionKind> {
        let mut kinds = Vec::new();
        loop {
            for work in self.engine.take_collection_work() {
                self.worker.post(Posted::Origin(work)).unwrap();
                self.outstanding += 1;
            }
            if self.outstanding == 0 {
                return kinds;
            }
            let wakes = self.signal.after(self.seen);
            assert!(wakes > self.seen, "no wake within {BOUND:?}");
            self.seen = wakes;
            self.worker.pumped();
            while let Ok(report) = self.reports.try_recv() {
                let Report::Answered(Answer::Origin { capability, reply }) = report else {
                    panic!("a second launch report: {report:?}");
                };
                self.outstanding -= 1;
                kinds.push(reply.kind());
                let verdict = self.engine.deliver_collection(&capability, reply);
                assert_eq!(verdict, Verdict::Accepted);
            }
            self.present();
        }
    }

    fn node(&mut self, test_id: &str) -> Option<Node> {
        let find = Question::Find {
            test_id: test_id.into(),
        };
        match self.engine.sync(find) {
            Ok(Answered::Node(node)) => node,
            other => panic!("find {test_id}: {other:?}"),
        }
    }

    fn dispatched(&mut self, event: Event) {
        assert_eq!(self.engine.post(event), Verdict::Queued);
        assert_eq!(self.engine.run(), Verdict::Accepted);
        self.present();
    }

    /// Type `title` into the draft and press add, as a person does.
    fn add(&mut self, title: &str) {
        let node = self.node("draft").expect("the draft field");
        let text = title.into();
        self.dispatched(Event::Text { node, text });
        let node = self.node("add").expect("the add button");
        self.dispatched(Event::Press { node });
    }

    /// The presented window's titles, in order.
    fn window(&self) -> Vec<String> {
        let runner = self.engine.runner().expect("open");
        let Some(Value::List(rows)) = runner.slot("notes") else {
            panic!("the window is a list");
        };
        (rows.iter())
            .map(|row| match row {
                Value::Record(fields) => fields[1].as_str().unwrap().to_owned(),
                other => panic!("a row, not {other:?}"),
            })
            .collect()
    }
}

/// A canonical temporary directory and the partition's directory inside it.
fn directory() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap().join("partition");
    (root, path)
}

fn draws(first: u8) -> Draws {
    let mut next = first;
    Draws::Live(Box::new(move || {
        next += 1;
        [next; 16]
    }))
}

/// A host adds a row over `path`, then relaunches over `again`: the window it relaunches to.
fn added_then_relaunched(path: &Path, again: &Path) -> Vec<String> {
    let envelope = baked();
    let mut host = Host::launch(&envelope, path, on_envelope, draws(0)).unwrap();
    host.engine.open("/").unwrap();
    // Commit 0: the screen, an empty window, the collection not yet current, and the
    // collection's open released to the door.
    assert_eq!(host.present(), 1, "commit 0 is one revision");
    assert!(host.window().is_empty());
    assert_eq!(
        host.node("ready"),
        None,
        "not current before the open's answer"
    );
    assert!(host.node("add").is_some(), "the screen is drawn");
    assert_eq!(host.serve(), [CollectionKind::Open, CollectionKind::Read]);
    assert!(
        host.node("ready").is_some(),
        "current once the window is read"
    );
    host.add("first");
    let kinds = host.serve();
    assert!(kinds.starts_with(&[CollectionKind::Edit]), "{kinds:?}");
    assert_eq!(host.window(), ["first"], "in place");
    let head = host.engine.head().map(|head| head.seq);
    assert_eq!(head, Some(1), "one committed edit");
    drop(host);
    let mut host = Host::launch(&envelope, again, on_envelope, draws(1)).unwrap();
    host.engine.open("/").unwrap();
    host.present();
    assert_eq!(host.serve(), [CollectionKind::Open, CollectionKind::Read]);
    host.window()
}

#[test]
fn a_device_host_opens_the_baked_envelope_and_keeps_a_row() {
    let (_root, path) = directory();
    assert_eq!(added_then_relaunched(&path, &path), ["first"]);
}

/// The seed: a host that relaunches over another directory shows no row.
#[test]
fn a_relaunch_over_another_directory_is_refused() {
    let ((_one, path), (_two, other)) = (directory(), directory());
    assert_eq!(added_then_relaunched(&path, &other), Vec::<String>::new());
}

/// The seed: a host that opens the engine on the envelope's plan, without its collection
/// declaration, is refused before any engine exists.
#[test]
fn an_engine_opened_on_the_plan_alone_is_refused() {
    let envelope = baked();
    let (_root, path) = directory();
    let plan_alone: Open = |envelope, session, origin| {
        let opened = CollectionPlan::decode(envelope, Admission::Open).unwrap();
        on_envelope(&opened.plan().encode(), session, origin)
    };
    let refused = Host::launch(&envelope, &path, plan_alone, draws(0)).err();
    assert_eq!(
        refused.as_deref(),
        Some("BadMagic"),
        "the plan is not an envelope"
    );
}
