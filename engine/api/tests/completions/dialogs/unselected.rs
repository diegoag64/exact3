use crate::harness::{press, Fixed};
use exact_engine_api::{Acknowledgement, Engine, Verdict};
use exact_engine_images::Imaged;
use exact_engine_interim::{Interim, Linked, Links, Publish, DEFAULT_VIEWPORT, RECEIPTS, WALK};
use exact_scene_images::Snapshot;
use std::io::Write as _;

const IMAGE: &str = r#"
component App
  state count = 0
  action tick
    count = count + 1
  view
    main
      button press=tick testId="tick"
        text "Tick"
      image "asset.png" width=24 height=24
"#;

const ROUTED: &str = r#"
routes nav
  tab home "/"
    detail "/item/:id"

component App
  state count = 0
  state next = 0
  action tick
    count = count + 1
  action pushVisit
    let id = next + 1
    next = id
    nav = push(nav, path("detail", `${id}`))
  view
    main navigationKey=`${top(nav).id}` navigationBack=""
      button press=tick testId="tick"
        text "Tick"
      button press=pushVisit testId="push"
        text "Push"
      for tab in nav.tabs key=tab.name
        for visit in tab.stack key=visit.id
          column navigationKey=`${visit.id}`
            text visit.name
"#;

#[test]
fn unselected_image_and_route_publications() {
    let mut output = std::env::var_os("EXACT_UNSELECTED_PUBLICATIONS")
        .map(|path| std::fs::File::create(path).unwrap());
    for (publisher, name) in [(RECEIPTS, "receipts"), (WALK, "walk")] {
        for (source, routed) in [(IMAGE, false), (ROUTED, true)] {
            for rows in [8, 512] {
                let reads = sample(source, routed, rows, publisher, name, &mut output, false);
                assert!(reads.is_none_or(|reads| reads == 1));
            }
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn an_unselected_take_refuses_a_second_selection_read() {
    for rows in [8, 512] {
        let reads = sample(IMAGE, false, rows, RECEIPTS, "receipts", &mut None, true);
        assert_eq!(reads, Some(2), "the seeded take repeats the selection");
    }
}

fn sample(
    source: &str,
    routed: bool,
    rows: usize,
    publisher: Publish,
    name: &str,
    output: &mut Option<std::fs::File>,
    _seed: bool,
) -> Option<usize> {
    let source = format!("{source}{}", "      text `${count}`\n".repeat(rows));
    let plan = contract::compile(&source).unwrap();
    let mut engine = Interim::from_plan(
        &plan.encode(),
        29,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Linked(Links::ALL, publisher),
    )
    .unwrap();
    assert!(!engine.select_dialog_commands().unwrap());
    engine.open("/").unwrap();
    if routed {
        for _ in 1..rows {
            assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
        }
    }

    let mut image = Imaged::new(engine, 29).unwrap();
    let mut scene = Snapshot::default();
    let start = std::time::Instant::now();
    for step in 0..2 {
        if step != 0 {
            assert_eq!(press(&mut image.engine, "tick"), Verdict::Accepted);
            #[cfg(debug_assertions)]
            if _seed {
                image.scene.seed_reselect_plain_image();
            }
        }
        let frame = image.take_revision().unwrap().unwrap();
        assert!(image.take_revision().unwrap().is_none());
        scene.apply(&frame).unwrap();
        assert_eq!(scene.entries().len(), if routed { rows } else { 0 });
        let h = frame.header;
        assert_eq!(
            image.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
            Verdict::Accepted
        );
        assert!(image.take_revision().unwrap().is_none());
        if let Some(output) = output {
            serde_json::to_writer(&mut *output, &frame).unwrap();
            writeln!(output).unwrap();
        }
    }
    #[cfg(debug_assertions)]
    {
        assert_eq!(image.take_dialog_work(), [0; 5]);
        assert_eq!(image.take_dialog_delivery_work(), [0; 6]);
        let reads = image.scene.dialog_selection_reads();
        println!(
            "{name}, routed={routed}, rows={rows}, visits={}, bindings={}, image work={:?}, selection reads={reads}, elapsed={:?}",
            scene.entries().len(), plan.bindings.len(), image.scene.work.get(), start.elapsed(),
        );
        Some(reads)
    }
    #[cfg(not(debug_assertions))]
    {
        println!(
            "{name}, routed={routed}, rows={rows} in {:?}",
            start.elapsed()
        );
        None
    }
}
