use exact_engine_api::{Acknowledgement, Answered, Engine, Question, Reply, Verdict, Viewport};
use exact_engine_images::ImageScene;
use exact_engine_interim::Interim;
use exact_scene_images::{Chrome, Facts, PresentedStack, Side};

#[test]
fn the_paging_companion_keeps_its_late_nested_scroll_target() {
    let mut engine = Interim::new(
        &super::root().join("apple/tool/tests/nested_paging/app.contract"),
        7,
    )
    .unwrap();
    engine.open("/records").unwrap();
    assert_eq!(
        engine.resize(Viewport {
            width: 402.0,
            height: 874.0,
            font: 17.0
        }),
        Verdict::Accepted
    );
    let mut image = ImageScene::new(7).unwrap();
    let present = |engine: &mut Interim, image: &mut ImageScene| {
        let revision = image.take(engine).unwrap().unwrap();
        let h = revision.header;
        assert_eq!(
            image.acknowledge(Acknowledgement::new(7, h.revision, h.generation)),
            Verdict::Accepted
        );
        revision
    };
    present(&mut engine, &mut image);
    let mut seeded = image.producer.snapshot().clone();
    let [first] = engine.take_work().try_into().ok().unwrap();
    let reply = Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"{"records":[{"key":1,"title":"A"},{"key":2,"title":"B"}],"done":false}"#.to_vec(),
    };
    assert_eq!(engine.deliver(&first.capability, reply), Verdict::Accepted);
    let mut revision = present(&mut engine, &mut image);
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "records".into(),
    }) else {
        panic!("engine must keep the mounted list");
    };
    let shown = image.producer.snapshot();
    let entry = shown.entries().last().unwrap().0.node;
    let scroller = shown.item(node).unwrap().node;
    assert!(!shown.inert(node));
    let facts = engine.scene_facts();
    let live = engine
        .image_read(|kernel, _, _| {
            exact_scene_images::walk(
                kernel,
                &Facts {
                    visits: facts.visits,
                    routes: facts.routes,
                    presented: facts.presented.map(|s| PresentedStack {
                        route: s.route,
                        visits: s.visits,
                        roots: s.roots,
                    }),
                    ..Facts::default()
                },
            )
        })
        .unwrap()
        .unwrap();
    let retained = shown.row::<Chrome>(entry).unwrap().0.scroll;
    let rebuilt = Chrome::of(&live.sides)[&u64::from(entry)].0.scroll;
    eprintln!("revision={} entry={entry} list={node} generation={} flags={} retained={retained} rebuilt={rebuilt}",
        shown.header.revision,scroller.generation,scroller.flags);
    assert_eq!(
        rebuilt, node,
        "the named scroll target exists in a fresh scene"
    );
    let check = |retained| {
        if retained == rebuilt {
            Ok(())
        } else {
            Err(format!(
                "the delta left the route's chrome target stale: {retained} instead of {rebuilt}"
            ))
        }
    };
    check(retained).unwrap();
    assert_eq!(
        revision
            .chrome
            .iter()
            .filter(|row| row.node == entry)
            .count(),
        1
    );
    revision.chrome.retain(|row| row.node != entry);
    seeded.apply(&revision).unwrap();
    let refusal = check(seeded.row::<Chrome>(entry).unwrap().0.scroll).unwrap_err();
    assert_eq!(
        refusal,
        format!("the delta left the route's chrome target stale: 0 instead of {node}")
    );
    eprintln!("omitted chrome update refused: {refusal}");
}
