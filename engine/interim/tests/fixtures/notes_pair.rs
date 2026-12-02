// The Notes pair's shared host (`tests/linking/kept.rs`): one platform, one set of links (a
// router and requests, no list, as Notes' registry selects), and one drive. Each product
// lands the `allNotes` reply, presses the first row as shown and prints the URL it reached.
// Given an image, a product's first revision must show the saved row before any reply lands,
// and the list must still be asked: a host that ignores its image fails here.
use exact_engine_api::*;
use exact_engine_interim::{Links, DEFAULT_VIEWPORT};
use exact_scene::Snapshot;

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

fn platform() -> Box<dyn Platform> {
    Box::new(Fixed)
}

fn viewport() -> Viewport {
    DEFAULT_VIEWPORT
}

/// The file argument `n` names, or nothing.
#[inline(never)]
fn input(n: usize) -> Vec<u8> {
    std::env::args_os()
        .nth(n)
        .map_or_else(Vec::new, |path| std::fs::read(path).unwrap_or_default())
}

fn links() -> Links {
    Links {
        router: Links::ALL.router,
        requests: Links::ALL.requests,
        runner: exact_runner::RunnerLinks {
            requests: exact_runner::RunnerLinks::ALL.requests,
            ..exact_runner::RunnerLinks::CORE
        },
    }
}

fn present(engine: &mut impl Engine, shown: &mut Snapshot) {
    while let Some(revision) = engine.take_revision().unwrap() {
        shown.apply(&revision).unwrap();
        let h = revision.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    }
}

/// Land the list reply, then press the first row as shown. A launch given an image shows the
/// saved row in its first revision, before any reply, and asks for the list all the same.
fn drive<E: ShownInputs>(engine: &mut E, shown: &mut Snapshot) {
    present(engine, shown);
    if !input(2).is_empty() {
        let saved = match engine.sync(Question::Find {
            test_id: "title-1".into(),
        }) {
            Ok(Answered::Node(Some(node))) => engine.sync(Question::Text { node }),
            other => other,
        };
        let first = Ok(Answered::Texts(vec!["One".into()]));
        assert!(saved == first, "the first revision shows the saved row");
    }
    let work = engine.take_work();
    let list = work.iter().find(|w| w.url == "https://notes.example/notes");
    let w = list.expect("the list is asked");
    let body = br#"[{"id":1,"title":"One"},{"id":2,"title":"Two"}]"#.to_vec();
    let reply = Reply::Response {
        status: 200,
        headers: vec![("content-type".into(), "application/json".into())],
        body,
    };
    assert_eq!(engine.deliver(&w.capability, reply), Verdict::Accepted);
    present(engine, shown);
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "row-1".into(),
    }) else {
        panic!("row-1 is shown");
    };
    let generation = shown.item(node).unwrap().node.generation;
    let owner = engine.shown_identity();
    let posted = engine.post_shown(
        owner,
        shown.header.revision,
        generation,
        Event::Press { node },
    );
    assert_eq!(posted, Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    present(engine, shown);
    println!("{}", engine.url());
}
