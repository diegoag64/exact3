use super::*;
use exact_engine_interim::{Linked, Publish, RECEIPTS, WALK};
use exact_scene::Entry as CoreEntry;
use exact_scene_images::Entry as ImageEntry;

// Project every Entry field and its URL into a shared arena. The original offsets
// address different revision buffers after a delta, so use the projected offsets.
macro_rules! entry_bytes {
    ($snapshot:expr, $entry:ident) => {{
        let mut offset = 0;
        $snapshot
            .entries()
            .into_iter()
            .map(|(entry, url)| {
                let $entry {
                    visit,
                    node,
                    outlet,
                    order,
                    presentation,
                    url_offset: _,
                    url_count: _,
                    route,
                    presented_stack,
                } = *entry;
                let mut bytes = visit.to_le_bytes().to_vec();
                let count = u32::try_from(url.len()).unwrap();
                for field in [
                    node,
                    outlet,
                    order,
                    presentation,
                    offset,
                    count,
                    route,
                    presented_stack,
                ] {
                    bytes.extend(field.to_le_bytes());
                }
                bytes.extend(url.as_bytes());
                offset += count;
                bytes
            })
            .collect::<Vec<_>>()
    }};
}

fn same_entries(expected: &[Vec<u8>], actual: &[Vec<u8>]) -> Result<(), &'static str> {
    if expected != actual {
        return Err("entry bytes or order differ");
    }
    Ok(())
}

#[test]
fn navigation_entry_bytes_agree_across_walk_receipts_and_images() {
    let plan = contract::compile(
        r#"routes nav
  tab first "/"
    detail "/detail"
  tab second "/second"
component App
  view
    main navigationKey=`${top(nav).id}` navigationBack="back"
      for t in nav.tabs key=t.name
        for e in t.stack key=e.id
          column navigationKey=`${e.id}`
            text e.name
"#,
    )
    .unwrap()
    .encode();
    let engine = |publish: Publish| {
        Interim::from_plan(
            &plan,
            83,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            Linked(Links::ALL, publish),
        )
        .unwrap()
    };
    let (mut walk, mut receipts) = (engine(WALK), engine(RECEIPTS));
    let mut images = Imaged::new(engine(RECEIPTS), 83).unwrap();
    let (mut walked, mut received) = (
        exact_scene::Snapshot::default(),
        exact_scene::Snapshot::default(),
    );
    let mut imaged = Snapshot::default();
    let mut failures = Vec::new();
    for (step, url) in ["/detail", "/second", "/", "/second", "/detail"]
        .into_iter()
        .enumerate()
    {
        for (engine, held) in [(&mut walk, &mut walked), (&mut receipts, &mut received)] {
            assert_eq!(engine.open(url).unwrap(), url);
            let r = engine
                .take_revision()
                .unwrap()
                .expect("accepted URL publishes the scene");
            held.apply(&r).unwrap();
            assert_eq!(
                engine.acknowledge(Acknowledgement::new(
                    r.header.session,
                    r.header.revision,
                    r.header.generation,
                )),
                Verdict::Accepted
            );
        }
        assert_eq!(images.open(url).unwrap(), url);
        take(&mut images, &mut imaged).expect("accepted URL publishes the image scene");
        let expected = entry_bytes!(walked, CoreEntry);
        for (name, rows) in [
            ("receipts", entry_bytes!(received, CoreEntry)),
            ("images", entry_bytes!(imaged, ImageEntry)),
        ] {
            if let Err(why) = same_entries(&expected, &rows) {
                failures.push(format!(
                    "step {step} {url}, {name}: {why}: {rows:?} != {expected:?}"
                ));
            }
        }
        if step == 1 {
            let inactive: Vec<_> = walked
                .entries()
                .into_iter()
                .enumerate()
                .filter_map(|(i, (entry, url))| {
                    entry.stack().is_none().then_some((i, url.as_str()))
                })
                .collect();
            let [(root, "/"), (detail, "/detail")] = inactive.as_slice() else {
                panic!("the first tab's retained stack is out of order: {inactive:?}");
            };
            let mut wrong_order = expected.clone();
            wrong_order.swap(*root, *detail);
            let mut wrong_bytes = expected.clone();
            *wrong_bytes[*detail].last_mut().unwrap() ^= 1;
            for (seed, rows) in [("inactive order", wrong_order), ("URL byte", wrong_bytes)] {
                assert_eq!(
                    same_entries(&expected, &rows),
                    Err("entry bytes or order differ")
                );
                eprintln!("{seed} seed refused: entry bytes or order differ");
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    eprintln!("navigation entry bytes: five states, three publishers");
}

#[cfg(debug_assertions)]
#[test]
#[ignore = "awaits keyed admission in routed image publications"]
fn a_routed_image_press_reads_only_its_target_path() {
    use exact_engine_images::ImageScene;
    use exact_engine_interim::CapturedInputs;
    let mut reads = Vec::new();
    for rows in [8, 64, 512] {
        let plan = contract::compile(&format!(
            r#"routes nav
  home "/"

component App
  state presses = 0
  action hit
    presses = presses + 1
  view
    column navigationBack="back"
      for visit in stack(nav) key=visit.id
        column navigationKey=`${{visit.id}}`
          button press=hit testId="target"
            text "Hit"
          for row in range({rows}) key=row
            text `${{row}}`
"#
        ))
        .unwrap();
        let mut engine = Interim::<CapturedInputs<false, true>>::from_captured_plan::<false>(
            &plan.encode(),
            83,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            Links::ALL,
        )
        .unwrap();
        engine.open("/").unwrap();
        let mut images = ImageScene::new(83).unwrap();
        let r = images.take(&mut engine).unwrap().unwrap();
        let Answered::Node(Some(node)) = engine
            .sync(Question::Find {
                test_id: "target".into(),
            })
            .unwrap()
        else {
            panic!("the pressed button is mounted")
        };
        let generation = images
            .producer
            .snapshot()
            .item(node)
            .unwrap()
            .node
            .generation;
        let target = exact_scene::Target::new(r.header.revision, node, generation);
        let identity = engine.shown_identity();
        images.work.set([0; 3]);
        let started = std::time::Instant::now();
        assert_eq!(
            images.dispatch_shown(&mut engine, identity, target, Event::Press { node }),
            Verdict::Accepted
        );
        assert_eq!(engine.state(&["presses".into()]).unwrap(), ["1"]);
        let records = images.work.get()[1];
        eprintln!(
            "{rows} rows: {records} publication records in {:?}",
            started.elapsed()
        );
        reads.push(records);
    }
    assert_eq!(reads, [0; 3], "admission must not write scene records");
}
