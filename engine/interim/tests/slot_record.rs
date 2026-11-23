use exact_engine_api::*;
use exact_engine_interim::{Interim, Links};

const SOURCE: &str = r#"component App
  state count = 0
  state ready = true
  action add
    count = count + 1
  view
    column
      button press=add testId="add"
        text "Add"
      scroll height=160 width="100%" testId="list"
        text "Content" height=800
"#;

struct Fixed;
impl Platform for Fixed {
    fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: text.len() as f32 * size / 2.0,
            height: size,
            baseline: size,
        }
    }
}

fn trace() -> Vec<Turn> {
    let plan = contract::compile(SOURCE).unwrap();
    let mut engine = Interim::from_plan(
        &plan.encode(),
        83,
        Box::new(Fixed),
        Viewport {
            width: 320.,
            height: 240.,
            font: 16.,
        },
        Links::ALL,
    )
    .unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    let mut find = |id: &str| {
        let Answered::Node(Some(node)) =
            engine.sync(Question::Find { test_id: id.into() }).unwrap()
        else {
            panic!("missing node {id}");
        };
        node
    };
    let add = find("add");
    let list = find("list");
    let scroll = |node| Event::Scroll {
        node,
        motion: ScrollMotion::Offset(0.),
        position: None,
    };
    for (event, verdict) in [
        (Event::Press { node: add }, Verdict::Accepted),
        (scroll(list), Verdict::Accepted),
        (scroll(add), Verdict::AppRefused),
    ] {
        let quiet = matches!(event, Event::Scroll { node, .. } if node == list);
        if quiet {
            let revision = engine.take_revision().unwrap().unwrap();
            let h = revision.header;
            assert_eq!(
                engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
                Verdict::Accepted
            );
        }
        assert_eq!(engine.post(event), Verdict::Queued);
        assert_eq!(engine.run(), verdict);
        if quiet {
            assert!(
                engine.take_revision().unwrap().is_none(),
                "the scroll is quiet"
            );
        }
    }
    engine.turns(0)
}

#[test]
fn short_slot_trace_matches_the_recorded_bytes() {
    let mut turns = trace();
    let expected = include_str!("slot_record.json").strip_suffix('\n').unwrap();
    assert_eq!(serde_json::to_string(&turns).unwrap(), expected);
    turns[0].writes.reverse();
    assert_ne!(serde_json::to_string(&turns).unwrap(), expected);
}
