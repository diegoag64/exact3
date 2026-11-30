use exact_engine_api::*;
use exact_engine_images::Imaged;
use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
use exact_image_api::*;
use exact_scene_images::{ImageSource, Revision, Snapshot};
#[cfg(exact_native)]
#[path = "images/navigation.rs"]
mod navigation;
struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: size,
            height: size,
            baseline: size,
        }
    }
}
fn engine() -> Imaged {
    let source = "component App\n  view\n    column align-items=\"flex-start\"\n      for i in [0,1,2,3,4,5,6,7,8,9,10,11] key=i\n        image `http://localhost/image-${i}` aria-label=`Image ${i}`\n";
    let plan = contract::compile(source).unwrap();
    let mut e = Interim::from_plan(
        &plan.encode(),
        83,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    e.open("/").unwrap();
    Imaged::new(e, 83).unwrap()
}
fn take(e: &mut Imaged, s: &mut Snapshot) -> Option<Revision> {
    let r = e.take_revision().unwrap()?;
    s.apply(&r).unwrap();
    assert_eq!(
        e.acknowledge(Acknowledgement::new(
            r.header.session,
            r.header.revision,
            r.header.generation
        )),
        Verdict::Accepted
    );
    Some(r)
}
fn observations(s: &Snapshot) -> Vec<ImageSize> {
    s.tables()
        .items
        .iter()
        .filter_map(|i| {
            let (_, source) = s.row::<ImageSource>(i.node.node)?;
            Some(ImageSize {
                session: s.header.session,
                revision: s.header.revision,
                node: i.node.node,
                generation: i.node.generation,
                source: source.clone(),
                width: 40.,
                height: 20.,
            })
        })
        .collect()
}
fn acceptance(seed_duplicate: bool) -> Result<(), String> {
    let mut e = engine();
    let mut s = Snapshot::default();
    take(&mut e, &mut s).unwrap();
    let sizes = observations(&s);
    assert_eq!(sizes.len(), 12);
    let before = e.turns(0).len();
    assert_eq!(e.image_sizes(&sizes), Verdict::Accepted);
    if take(&mut e, &mut s).is_none() {
        return Err("natural size did not publish layout".into());
    }
    for i in s
        .tables()
        .items
        .iter()
        .filter(|i| s.row::<ImageSource>(i.node.node).is_some())
    {
        if (i.node.width, i.node.height) != (40., 20.) {
            return Err("natural geometry differs".into());
        }
    }
    if seed_duplicate {
        e.seed_duplicate_size(&observations(&s));
    }
    assert_eq!(e.image_sizes(&observations(&s)), Verdict::Idle);
    if e.turns(0).len() != before + 1 {
        return Err("duplicate dimensions made a second turn".into());
    }
    assert!(take(&mut e, &mut s).is_none());
    Ok(())
}
#[test]
fn natural_size_batches_twelve_and_repeated_dimensions_make_no_turn() {
    acceptance(false).unwrap();
}
#[test]
fn seeded_duplicate_dimensions_turn_is_refused() {
    assert_eq!(
        acceptance(true).unwrap_err(),
        "duplicate dimensions made a second turn"
    );
}
#[test]
fn twelve_independent_arrivals_in_any_order_have_twelve_turns_and_no_echo() {
    for order in [
        vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        vec![11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
        vec![4, 0, 11, 8, 1, 10, 5, 2, 9, 6, 3, 7],
    ] {
        let mut e = engine();
        let mut s = Snapshot::default();
        take(&mut e, &mut s);
        let before = e.turns(0).len();
        for index in order {
            let report = observations(&s)[index].clone();
            assert_eq!(
                e.image_sizes(std::slice::from_ref(&report)),
                Verdict::Accepted
            );
            take(&mut e, &mut s).unwrap();
            assert_eq!(e.image_sizes(&[report]), Verdict::Idle);
            assert!(take(&mut e, &mut s).is_none());
        }
        assert_eq!(e.turns(0).len(), before + 12);
    }
}
#[test]
fn stale_source_generation_session_and_invalid_dimensions_do_not_mutate_layout() {
    let mut e = engine();
    let mut s = Snapshot::default();
    take(&mut e, &mut s);
    let report = observations(&s)[0].clone();
    let before = e.turns(0).len();
    for which in 0..5 {
        let mut bad = report.clone();
        match which {
            0 => bad.session += 1,
            1 => bad.generation += 1,
            2 => bad.source += "/old",
            3 => bad.width = f32::NAN,
            _ => bad.revision += 1,
        }
        assert_ne!(e.image_sizes(&[bad]), Verdict::Accepted);
    }
    assert_eq!(e.turns(0).len(), before);
    assert!(take(&mut e, &mut s).is_none());
}

#[test]
fn a_stale_member_does_not_discard_the_other_images_natural_sizes() {
    let mut e = engine();
    let mut s = Snapshot::default();
    take(&mut e, &mut s);
    let mut sizes = observations(&s);
    sizes[0].source.push_str("/stale");
    let before = e.turns(0).len();
    assert_eq!(e.image_sizes(&sizes), Verdict::Accepted);
    take(&mut e, &mut s).unwrap();
    assert_eq!(e.turns(0).len(), before + 1);
    let valid = observations(&s);
    assert_eq!(e.image_sizes(&valid[1..]), Verdict::Idle);
}

#[test]
fn image_companion_keeps_each_visits_route_and_refuses_a_missing_route_seed() {
    use exact_scene::Side;
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/app.contract");
    let plan = contract::compile_path(&path).unwrap();
    let mut base = Interim::from_plan(
        &plan.encode(),
        83,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    base.open("/").unwrap();
    let core = base.walk().unwrap().unwrap();
    let expected: Vec<_> = exact_scene::Entry::of(&core.sides)
        .values()
        .map(|(r, _)| (r.visit, r.route))
        .collect();
    assert!(!expected.is_empty() && expected.iter().all(|(_, route)| *route > 0));
    let mut e = Imaged::new(base, 83).unwrap();
    let revision = e.take_revision().unwrap().unwrap();
    let accepts = |r: &Revision| {
        r.entries
            .iter()
            .map(|r| (r.visit, r.route))
            .collect::<Vec<_>>()
            == expected
    };
    assert!(
        accepts(&revision),
        "the image companion drops retained route identities"
    );
    let mut seed = revision.clone();
    seed.entries[0].route = 0;
    assert!(!accepts(&seed));
}

fn source_changes() -> Imaged {
    let source = "component App\n  state src = \"first.png\"\n  action clear\n    src = \"\"\n  action replace\n    src = \"second.png\"\n  view\n    column align-items=\"flex-start\"\n      image src aria-label=\"Photo\"\n      button \"Clear\" press=clear testId=\"clear\"\n      button \"Replace\" press=replace testId=\"replace\"\n";
    let plan = contract::compile(source).unwrap();
    let mut e = Interim::from_plan(
        &plan.encode(),
        83,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    e.open("/").unwrap();
    Imaged::new(e, 83).unwrap()
}
fn press(e: &mut Imaged, name: &str) {
    let Answered::Node(Some(node)) = e
        .sync(Question::Find {
            test_id: name.into(),
        })
        .unwrap()
    else {
        panic!("fixture control {name} missing")
    };
    // The image session posts a press it has resolved against its own scene.
    assert_eq!(e.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(e.run(), Verdict::Accepted);
}
fn intrinsic(e: &Imaged, node: Node) -> Option<(f32, f32)> {
    e.image_read(|k, _, _| k.arena().intrinsic(k.node(node).unwrap().key.index))
        .unwrap()
}
/// A shown 400 by 200 image, then its source cleared and the absence reported.
fn clearing_source_acceptance(
    report: impl Fn(&mut Imaged, &[ImageSize]) -> Verdict,
) -> Result<(), String> {
    let mut e = source_changes();
    let mut s = Snapshot::default();
    take(&mut e, &mut s).unwrap();
    let mut size = observations(&s).remove(0);
    (size.width, size.height) = (400., 200.);
    assert_eq!(e.image_sizes(&[size.clone()]), Verdict::Accepted);
    take(&mut e, &mut s).unwrap();
    press(&mut e, "clear");
    take(&mut e, &mut s).unwrap();
    size.source.clear();
    (size.width, size.height) = (0., 0.);
    size.revision = s.header.revision;
    let before = e.turns(0).len();
    let verdict = report(&mut e, &[size.clone()]);
    if verdict != Verdict::Accepted {
        return Err(format!("the clear was not reported: {verdict:?}"));
    }
    if e.turns(0).len() != before + 1 {
        return Err("the clear did not make one observation turn".into());
    }
    if intrinsic(&e, size.node).is_some() {
        return Err("the cleared source kept its natural size".into());
    }
    let cleared = take(&mut e, &mut s).ok_or("the clear published no layout")?;
    if cleared
        .nodes
        .iter()
        .any(|n| n.node == size.node && (n.width, n.height) == (400., 200.))
    {
        return Err("the cleared image kept its natural geometry".into());
    }
    if e.image_sizes(&[size]) != Verdict::Idle {
        return Err("a repeated clear made another turn".into());
    }
    Ok(())
}
#[test]
fn clearing_a_source_removes_its_natural_dimensions_in_one_observation_turn() {
    clearing_source_acceptance(|e, sizes| e.image_sizes(sizes)).unwrap();
}
#[test]
fn seeded_retained_clear_dimensions_fail_the_same_observation_comparison() {
    assert_eq!(
        clearing_source_acceptance(|e, sizes| e.seed_kept_clear(sizes)).unwrap_err(),
        "the cleared source kept its natural size"
    );
}
#[test]
fn a_cleared_report_with_dimensions_or_for_a_shown_source_changes_nothing() {
    let mut e = source_changes();
    let mut s = Snapshot::default();
    take(&mut e, &mut s).unwrap();
    let mut size = observations(&s).remove(0);
    assert_eq!(e.image_sizes(&[size.clone()]), Verdict::Accepted);
    take(&mut e, &mut s).unwrap();
    let before = e.turns(0).len();
    size.source.clear();
    assert_eq!(e.image_sizes(&[size.clone()]), Verdict::AppRefused);
    (size.width, size.height) = (0., 0.);
    assert_eq!(e.image_sizes(&[size.clone()]), Verdict::Dropped);
    assert_eq!(e.turns(0).len(), before);
    assert_eq!(intrinsic(&e, size.node), Some((40., 20.)));
}
#[test]
fn a_nonempty_replacement_keeps_the_previous_natural_size_until_accepted() {
    let mut e = source_changes();
    let mut s = Snapshot::default();
    take(&mut e, &mut s).unwrap();
    let mut size = observations(&s).remove(0);
    (size.width, size.height) = (400., 200.);
    assert_eq!(e.image_sizes(&[size.clone()]), Verdict::Accepted);
    take(&mut e, &mut s).unwrap();
    press(&mut e, "replace");
    take(&mut e, &mut s).unwrap();
    assert_eq!(intrinsic(&e, size.node), Some((400., 200.)));
    size.source = "second.png".into();
    size.revision = s.header.revision;
    (size.width, size.height) = (40., 20.);
    assert_eq!(e.image_sizes(&[size.clone()]), Verdict::Accepted);
    assert_eq!(intrinsic(&e, size.node), Some((40., 20.)));
}

#[test]
fn conflicting_batch_sizes_are_refused_before_a_turn_in_either_order() {
    for reverse in [false, true] {
        let mut e = engine();
        let mut s = Snapshot::default();
        take(&mut e, &mut s).unwrap();
        assert_eq!(
            e.image_sizes(&[observations(&s).remove(0)]),
            Verdict::Accepted
        );
        take(&mut e, &mut s).unwrap();
        let (before, revision) = (e.turns(0).len(), s.header.revision);
        let unchanged = observations(&s).remove(0);
        let mut changed = unchanged.clone();
        changed.width += 1.;
        let batch = if reverse {
            [changed, unchanged]
        } else {
            [unchanged, changed]
        };
        assert_eq!(
            e.image_sizes(&batch),
            Verdict::AppRefused,
            "reverse {reverse}"
        );
        assert_eq!(e.turns(0).len(), before, "reverse {reverse}");
        assert!(take(&mut e, &mut s).is_none(), "reverse {reverse}");
        assert_eq!(s.header.revision, revision);
    }
}

#[test]
fn image_wrapper_reserves_publication_for_its_scene() {
    let mut host = engine();
    assert!(Engine::take_revision(&mut host.engine).is_err());
    let frame = host.take_revision().unwrap().unwrap();
    let h = frame.header;
    let stamp = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(
        Engine::acknowledge(&mut host.engine, stamp),
        Verdict::OutOfOrder
    );
    assert_eq!(Engine::refuse(&mut host.engine, stamp), Verdict::OutOfOrder);
    let mut shown = Snapshot::default();
    shown.apply(&frame).unwrap();
    assert_eq!(host.acknowledge(stamp), Verdict::Accepted);
}

#[cfg(exact_native)]
#[test]
fn captured_wake_reaches_the_image_engine() {
    use exact_engine_interim::CapturedInputs;
    use std::{cell::Cell, rc::Rc};

    let plan = contract::compile(
        "component App\n  state count = 0\n  action tick\n    count = count + 1\n  task alarm mount\n    after(5, tick)\n  view\n    column\n      image \"symbol:star\"\n      text `${count}`\n",
    ).unwrap();
    let mut engine = Interim::<CapturedInputs<true, true>>::from_captured_plan::<true>(
        &plan.encode(),
        83,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    engine.open("/").unwrap();
    let time = Rc::new(Cell::new(0.));
    let read = time.clone();
    assert_eq!(
        engine.live_clock(Box::new(move || read.get())),
        Verdict::Accepted
    );
    let mut images = Imaged::new(engine, 83).unwrap();
    let shown = images.take_revision().unwrap().unwrap().header;
    assert_eq!(
        images.acknowledge(Acknowledgement::new(
            shown.session,
            shown.revision,
            shown.generation
        )),
        Verdict::Accepted
    );
    let before = images.engine.turns(0).len() as u64;
    let arm = images.engine.armed_deadline().unwrap();
    assert_eq!(arm.time.at_ms, 5.);
    time.set(5.);
    assert_eq!(images.engine.post_deadline(arm, 5.), Verdict::Queued);
    let verdict = images.run();
    let idle = images.run();
    let deadline = images.engine.deadline().map(|due| due.at_ms);
    let count = images.engine.state(&["count".into()]).unwrap();
    let turns = images.engine.turns(before);
    assert_eq!(
        (verdict, idle, deadline, count.as_slice()),
        (
            Verdict::Accepted,
            Verdict::Idle,
            None,
            ["1".to_string()].as_slice()
        )
    );
    let [turn] = turns.as_slice() else {
        panic!("one clock firing, got {} turns", turns.len())
    };
    assert_eq!(turn.verdict, Verdict::Accepted);
    assert!(
        matches!(&turn.cause, Cause::ClockFired(firing) if firing.step.unwrap().scheduled_ms == Some(5.))
    );
    assert_eq!(turn.arrival.map(Arrival::ms), Some(5.));
    assert_eq!(images.engine.post_deadline(arm, 10.), Verdict::OwnerGone);
    assert_eq!(images.engine.turns(before).len(), 1);
}

#[test]
fn image_reports_cannot_cross_source_kinds_with_the_same_display_name() {
    for (initial, next, initial_kind, next_kind, scoped) in [
        ("symbol:add", "plus", 2u32, 1u32, false),
        ("plus", "symbol:add", 1u32, 2u32, true),
    ] {
        let source = format!(
            "component App\n  state changed = false\n  action change\n    changed = true\n  view\n    column align-items=\"flex-start\"\n      button \"Change\" press=change testId=\"change\"\n      image (changed ? \"{next}\" : \"{initial}\") width=96 aria-label=\"Icon\"\n"
        );
        let plan = contract::compile(&source).unwrap();
        let mut base = Interim::from_plan(
            &plan.encode(),
            83,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            Links::ALL,
        )
        .unwrap();
        base.open("/").unwrap();
        let mut e = Imaged::new(base, 83).unwrap();
        let mut s = Snapshot::default();
        take(&mut e, &mut s).unwrap();
        let scope = e.scene.size_scope();
        let image = s
            .tables()
            .items
            .iter()
            .find(|i| s.row::<ImageSource>(i.node.node).is_some())
            .unwrap()
            .node;
        let (row, name) = s.row::<ImageSource>(image.node).unwrap();
        assert_eq!((row.kind, name.as_str()), (initial_kind, "plus"));

        press(&mut e, "change");
        let report = ImageSize {
            session: s.header.session,
            revision: s.header.revision,
            node: image.node,
            generation: image.generation,
            source: "plus".into(),
            width: 320.,
            height: 120.,
        };
        let before = e.turns(0).len();
        let verdict = if scoped {
            e.image_sizes_scoped(&scope, &[report])
        } else {
            e.image_sizes(&[report])
        };
        assert_eq!(verdict, Verdict::Dropped, "{initial} -> {next}");
        assert_eq!(e.turns(0).len(), before, "{initial} -> {next}");
        assert_eq!(intrinsic(&e, image.node), None, "{initial} -> {next}");

        take(&mut e, &mut s).unwrap();
        let (row, name) = s.row::<ImageSource>(image.node).unwrap();
        assert_eq!((row.kind, name.as_str()), (next_kind, "plus"));
    }
}
