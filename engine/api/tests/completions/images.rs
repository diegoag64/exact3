use super::harness::*;
use exact_engine_api::*;
use exact_engine_images::Imaged;
use exact_image_api::*;
use exact_scene_images::{ImageSource, Snapshot};

const SOURCE: &str = r#"component App
  state identity = 1
  state count = 0
  state draft = "start"
  state visible = true
  action add
    count = count + 1
  action hide
    visible = false
  view
    column testId="root"
      button press=add testId="add"
        text "Add"
      button press=hide testId="hide"
        text "Hide"
      if visible
        image "https://door.example/image" testId="image"
      text `${count}`
"#;
fn present(e: &mut Imaged, s: &mut Snapshot) {
    while let Some(r) = e.take_revision().unwrap() {
        s.apply(&r).unwrap();
        assert_eq!(
            e.acknowledge(Acknowledgement::new(
                r.header.session,
                r.header.revision,
                r.header.generation
            )),
            Verdict::Accepted
        );
    }
}
fn report(e: &mut Imaged, s: &Snapshot) -> ImageSize {
    let node = node(&mut e.engine, "image");
    ImageSize {
        session: s.header.session,
        revision: s.header.revision,
        node,
        generation: s.item(node).unwrap().node.generation,
        source: s.row::<ImageSource>(node).unwrap().1.clone(),
        width: 40.,
        height: 20.,
    }
}
fn sizes(fault: usize, bypass: bool) -> Result<(), String> {
    let mut base = interim(SOURCE, 7);
    base.open("/").unwrap();
    let mut e = Imaged::new(base, 7).unwrap();
    let mut shown = Snapshot::default();
    present(&mut e, &mut shown);
    let valid = report(&mut e, &shown);
    let mut bad = valid.clone();
    match fault {
        0 => bad.session += 1,
        1 => bad.generation += 1,
        2 => {
            assert_eq!(press(&mut e.engine, "hide"), Verdict::Accepted);
            present(&mut e, &mut shown);
        }
        3 => bad.source.push_str("/replaced"),
        4 => bad.revision += 1,
        _ => unreachable!(),
    }
    let state = Inspect::state(&e.engine);
    let scene = format!("{shown:?}");
    let verdict = e.image_sizes(&[if bypass { valid } else { bad }]);
    present(&mut e, &mut shown);
    if verdict == Verdict::Accepted {
        return Err("stale image was accepted".into());
    }
    if state != Inspect::state(&e.engine) {
        return Err("image refusal changed state".into());
    }
    if scene != format!("{shown:?}") {
        return Err("image refusal changed scene or revision".into());
    }
    let from = shown.header.revision;
    assert_eq!(press(&mut e.engine, "add"), Verdict::Accepted);
    present(&mut e, &mut shown);
    assert!(shown.header.revision > from);
    Ok(())
}
#[test]
pub(super) fn completion_image_observations_compare_identity_and_keep_the_session_usable() {
    for fault in 0..5 {
        sizes(fault, false).unwrap();
    }
    for fault in [0, 1, 3, 4] {
        assert!(sizes(fault, true).is_err());
    }
    // Dimensions are an idempotent observation, not a one-shot reply. The second creates
    // neither a turn nor a new revision.
    let mut base = interim(SOURCE, 7);
    base.open("/").unwrap();
    let mut e = Imaged::new(base, 7).unwrap();
    let mut shown = Snapshot::default();
    present(&mut e, &mut shown);
    let value = report(&mut e, &shown);
    assert_eq!(
        e.image_sizes(std::slice::from_ref(&value)),
        Verdict::Accepted
    );
    present(&mut e, &mut shown);
    let before = (
        e.turns(0).len(),
        format!("{shown:?}"),
        Inspect::state(&e.engine),
    );
    assert_eq!(e.image_sizes(&[value]), Verdict::Idle);
    present(&mut e, &mut shown);
    assert_eq!(
        before,
        (
            e.turns(0).len(),
            format!("{shown:?}"),
            Inspect::state(&e.engine)
        )
    );
}
