use exact_engine_api::*;
use exact_engine_interim::{Capability, Interim, DEFAULT_VIEWPORT};
#[derive(Clone, Copy, PartialEq)]
enum Seed {
    LostLayoutWork,
    UncheckedShown,
}
struct Seeded {
    inner: Interim,
    seed: Option<Seed>,
    resized: bool,
}
impl Engine for Seeded {
    type Capability = Capability;
    fn info(c: &Capability) -> CapabilityInfo {
        Interim::info(c)
    }
    fn post(&mut self, e: Event) -> Verdict {
        let e = match e {
            Event::Shown { input, .. } if self.seed == Some(Seed::UncheckedShown) => *input,
            e => e,
        };
        self.inner.post(e)
    }
    fn run(&mut self) -> Verdict {
        self.inner.run()
    }
    fn sync(&mut self, q: Question) -> Result<Answered, Verdict> {
        self.inner.sync(q)
    }
    fn deliver(&mut self, c: &Capability, r: Reply) -> Verdict {
        self.inner.deliver(c, r)
    }
    fn take_work(&mut self) -> Vec<Work<Capability>> {
        let work = self.inner.take_work();
        if self.resized && self.seed == Some(Seed::LostLayoutWork) {
            vec![]
        } else {
            work
        }
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        self.inner.take_cancelled()
    }
    fn resize(&mut self, v: Viewport) -> Verdict {
        self.resized = true;
        self.inner.resize(v)
    }
    fn refuse(&mut self, shown: exact_engine_api::Acknowledgement) -> Verdict {
        self.inner.refuse(shown)
    }
    fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        self.inner.acknowledge(a)
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        self.inner.take_revision()
    }
    fn open(&mut self, u: &str) -> Result<String, Refusal> {
        self.inner.open(u)
    }
    fn url(&self) -> String {
        self.inner.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.inner.turns(from)
    }
}

struct Words;
impl Platform for Words {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        let word = text.split_whitespace().map(str::len).max().unwrap_or(0) as f32 * size;
        let full = text.len() as f32 * size;
        let width = width.max(word).min(full);
        Metrics {
            width,
            height: (full / width.max(1.)).ceil() * size,
            baseline: size,
        }
    }
}
fn engine(source: &str, seed: Option<Seed>) -> Seeded {
    let plan = contract::compile(source).unwrap();
    Seeded {
        inner: Interim::from_plan(
            &plan.encode(),
            7,
            Box::new(Words),
            DEFAULT_VIEWPORT,
            exact_engine_interim::Links::ALL,
        )
        .unwrap(),
        seed,
        resized: false,
    }
}
fn find(e: &mut Seeded, id: &str) -> u32 {
    match e.sync(Question::Find { test_id: id.into() }).unwrap() {
        Answered::Node(Some(n)) => n,
        other => panic!("{other:?}"),
    }
}
fn shown(e: &mut Seeded, r: &Revision, id: &str) {
    let node = find(e, id);
    let generation = r.nodes.iter().find(|n| n.node == node).unwrap().generation;
    e.post(Event::Shown {
        revision: r.header.revision,
        generation,
        input: Box::new(Event::Press { node }),
    });
}
fn resize_releases_viewport_requests_without_another_turn(seed: Option<Seed>) {
    let mut e = engine("shape Viewport\n  width: number\nshape Result\n  value: string\nsource read(size: string) as shape Result\n  url \"https://notes.example/{size}\"\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  derive size = viewport.width < 400 ? \"small\" : \"large\"\n  resource value = read(size) as shape Result else empty()\n  view\n    text value.value\n", seed);
    e.open("/").unwrap();
    let old = e.take_work();
    assert_eq!(old.len(), 1);
    assert!(old[0].url.ends_with("/small"));
    assert_eq!(
        e.resize(Viewport {
            width: 800.,
            ..DEFAULT_VIEWPORT
        }),
        Verdict::Accepted
    );
    let work = e.take_work();
    assert_eq!(work.len(), 1);
    assert!(work[0].url.ends_with("/large"));
    assert_eq!(
        e.take_cancelled(),
        vec![Interim::info(&old[0].capability).ticket]
    );
    assert_eq!(e.run(), Verdict::Idle);
}
fn queued_shown_input_drops_a_removed_target_and_keeps_the_control(seed: Option<Seed>) {
    for remove in [false, true] {
        let mut e = engine("component App\n  state visible = true\n  state count = 0\n  action hide\n    visible = false\n  action add\n    count = count + 1\n  view\n    column\n      button press=hide testId=\"hide\"\n        text \"Hide\"\n      if visible\n        button press=add testId=\"add\"\n          text \"Add\"\n      text `${count}` testId=\"count\"\n", seed);
        e.open("/").unwrap();
        let r = e.take_revision().unwrap().unwrap();
        let count = find(&mut e, "count");
        let add = find(&mut e, "add");
        let generation = r.nodes.iter().find(|n| n.node == add).unwrap().generation;
        if remove {
            shown(&mut e, &r, "hide");
        }
        e.post(Event::Shown {
            revision: r.header.revision,
            generation,
            input: Box::new(Event::Press { node: add }),
        });
        if remove {
            assert_eq!(e.run(), Verdict::Accepted);
        }
        assert_eq!(
            e.run(),
            if remove {
                Verdict::Dropped
            } else {
                Verdict::Accepted
            }
        );
        assert_eq!(
            e.sync(Question::Text { node: count }),
            Ok(Answered::Texts(vec![if remove { "0" } else { "1" }.into()]))
        );
    }
}
fn existing_plain_text_and_disabled_handler_take_no_input(seed: Option<Seed>, targets: &[&str]) {
    let mut e = engine("component App\n  state count = 0\n  action add\n    count = count + 1\n  view\n    column\n      text \"Plain\" testId=\"plain\"\n      button disabled=true press=add testId=\"disabled\"\n        text \"Disabled\"\n      text `${count}` testId=\"count\"\n", seed);
    e.open("/").unwrap();
    let r = e.take_revision().unwrap().unwrap();
    for id in targets {
        shown(&mut e, &r, id);
        let before = e.turns(0);
        assert_eq!(e.run(), Verdict::Dropped);
        assert_eq!(e.turns(0), before);
    }
    let count = find(&mut e, "count");
    assert_eq!(
        e.sync(Question::Text { node: count }),
        Ok(Answered::Texts(vec!["0".into()]))
    );
}

fn two_shown_presses_drop_the_row_covered_by_the_first(seed: Option<Seed>) {
    use std::path::Path;
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes");
    let mut e = Seeded {
        inner: Interim::new(&app.join("app.contract"), 7).unwrap(),
        seed,
        resized: false,
    };
    e.open("/").unwrap();
    let work = e.take_work();
    assert_eq!(
        e.deliver(
            &work[0].capability,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: std::fs::read(app.join("data/notes.json")).unwrap()
            }
        ),
        Verdict::Accepted
    );
    let first = find(&mut e, "row-1");
    let second = find(&mut e, "row-2");
    let r = e.take_revision().unwrap().unwrap();
    for node in [first, second] {
        e.post(Event::Shown {
            revision: r.header.revision,
            generation: r.nodes.iter().find(|n| n.node == node).unwrap().generation,
            input: Box::new(Event::Press { node }),
        });
    }
    assert_eq!(e.run(), Verdict::Accepted);
    let before = e.turns(0);
    assert_eq!(e.run(), Verdict::Dropped);
    assert_eq!(e.url(), "/notes/1");
    assert_eq!(e.turns(0), before);
}

#[test]
fn host_regressions() {
    resize_releases_viewport_requests_without_another_turn(None);
    queued_shown_input_drops_a_removed_target_and_keeps_the_control(None);
    existing_plain_text_and_disabled_handler_take_no_input(None, &["plain", "disabled"]);
    two_shown_presses_drop_the_row_covered_by_the_first(None);
}
#[test]
fn seeded_layout_work_is_withheld() {
    assert!(
        std::panic::catch_unwind(
            || resize_releases_viewport_requests_without_another_turn(Some(Seed::LostLayoutWork))
        )
        .is_err()
    );
}
#[test]
fn seeded_removed_target_reaches_dispatch() {
    assert!(std::panic::catch_unwind(|| {
        queued_shown_input_drops_a_removed_target_and_keeps_the_control(Some(Seed::UncheckedShown))
    })
    .is_err());
}
#[test]
fn seeded_noninput_targets_reach_dispatch() {
    for id in ["plain", "disabled"] {
        assert!(
            std::panic::catch_unwind(|| existing_plain_text_and_disabled_handler_take_no_input(
                Some(Seed::UncheckedShown),
                &[id]
            ))
            .is_err(),
            "{id}"
        );
    }
}

#[test]
fn seeded_covered_row_reaches_dispatch() {
    assert!(
        std::panic::catch_unwind(|| two_shown_presses_drop_the_row_covered_by_the_first(Some(
            Seed::UncheckedShown
        )))
        .is_err()
    );
}
