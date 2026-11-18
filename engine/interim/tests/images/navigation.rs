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
