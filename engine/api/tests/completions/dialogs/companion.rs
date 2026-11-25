use super::*;
use exact_engine_images::{ImageScene, Imaged};

const APP: &str = r#"routes nav
  tab home "/"
    next "/next"

component App
  state mounted = false
  state disabled = false
  state guarded = 0
  action reveal
    showModal("confirm")
  action dismiss
    close("confirm")
  action mount
    mounted = !mounted
  action enable
    disabled = !disabled
  action guard
    guarded = guarded + 1
  view
    main navigationKey=`${top(nav).id}` navigationBack="guard"
      for tab in nav.tabs key=tab.name
        for entry in tab.stack key=entry.id
          column navigationKey=`${entry.id}`
            if entry.name == "next" && mounted
              button id="guard" press=guard disabled=disabled
                text "Guard"
            text entry.name
      button press=reveal testId="show"
        text "Show"
      button press=dismiss testId="close"
        text "Close"
      button press=mount testId="mount"
        text "Mount"
      button press=enable testId="enable"
        text "Enable"
      dialog id="confirm" testId="confirm"
        text "Confirm"
      scroll height=30 testId="scroll"
        text "Content" height=120
"#;
const SESSION: u64 = 51;

pub(super) fn image_stamp(revision: &exact_scene_images::Revision) -> Acknowledgement {
    let h = revision.header;
    Acknowledgement::new(h.session, h.revision, h.generation)
}

#[test]
fn image_command_only_turns_and_the_settled_report_shortcut() {
    for checked in [false, true] {
        let mut engine = selected(interim(APP, SESSION), "/").0;
        let mut image = ImageScene::new(SESSION).unwrap();
        let first = image.take(&mut engine).unwrap().unwrap();
        assert_eq!(first.header.revision, 1);
        assert_eq!(image.acknowledge(image_stamp(&first)), Verdict::Accepted);
        assert_eq!(
            image.acknowledge_dialogs(&mut engine, image_stamp(&first)),
            Ok(vec![])
        );
        let dialog = node(&mut engine, "confirm");
        let scroll = node(&mut engine, "scroll");
        for (control, expected) in [("show", show(dialog)), ("close", close(dialog))] {
            let shown = image.producer.snapshot();
            let target = Target::new(
                shown.header.revision,
                scroll,
                shown.item(scroll).unwrap().node.generation,
            );
            assert_eq!(image.scroll_target::<_, false>(&engine, target), Ok(true));
            assert_eq!(press(&mut engine, control), Verdict::Accepted);
            assert_eq!(image.scroll_target::<_, false>(&engine, target), Ok(true));
            #[cfg(debug_assertions)]
            let published = image.receipt_publishes.get();
            let revision = if checked {
                image.take_checked::<_, false>(&mut engine, None)
            } else {
                image.take_with_access(&mut engine, None)
            }
            .unwrap()
            .expect("a command-only turn needs a companion revision");
            #[cfg(debug_assertions)]
            assert_eq!(
                image.receipt_publishes.get() - published,
                usize::from(checked)
            );
            assert_eq!(revision.header.revision, target.revision + 1);
            assert!(revision.nodes.is_empty());
            assert!(revision.removals.is_empty());
            assert!(image.take(&mut engine).unwrap().is_none());
            let stamp = image_stamp(&revision);
            assert_eq!(
                image.acknowledge_dialogs(&mut engine, stamp),
                Ok(vec![expected])
            );
            assert_eq!(image.acknowledge_dialogs(&mut engine, stamp), Ok(vec![]));
            assert!(image.take(&mut engine).unwrap().is_none());
        }
    }
}

#[test]
fn imaged_releases_show_and_close_and_rejects_a_retired_construction() {
    let source = format!("{APP}      image \"symbol:add\" width=24 height=24\n");
    let build = || Imaged::new(selected(interim(&source, SESSION), "/").0, SESSION).unwrap();
    let mut image = build();
    let revision = image.take_revision().unwrap().unwrap();
    assert_eq!(revision.images.len(), 1);
    let first = image_stamp(&revision);
    assert_eq!(image.acknowledge_dialogs(first), Ok(vec![]));
    let dialog = node(&mut image.engine, "confirm");
    for (control, command) in [("show", show(dialog)), ("close", close(dialog))] {
        image.set_presented_dialogs(&if control == "close" {
            vec![dialog]
        } else {
            vec![]
        });
        assert_eq!(press(&mut image.engine, control), Verdict::Accepted);
        let stamp = image_stamp(
            &image
                .take_revision()
                .unwrap()
                .expect("Imaged command-only revision"),
        );
        assert_eq!(image.acknowledge_dialogs(stamp), Ok(vec![command]));
        assert_eq!(image.acknowledge_dialogs(stamp), Ok(vec![]));
    }
    let mut reopened = build();
    let current = image_stamp(&reopened.take_revision().unwrap().unwrap());
    assert_eq!(
        reopened.acknowledge_dialogs(first),
        Err(Verdict::StaleGeneration)
    );
    assert_eq!(reopened.acknowledge_dialogs(current), Ok(vec![]));
}

#[derive(Clone, Copy, Debug)]
enum GuardSeed {
    None,
    KeptAfterUnmount,
    Disabled,
}

fn guard_check(initial: u8, next: u8, seed: GuardSeed) -> Result<(), String> {
    use exact_scene_images::Snapshot;
    let mut engine = selected(interim(APP, SESSION), "/next").0;
    let mut image = ImageScene::new(SESSION).unwrap();
    let mut shown = Snapshot::default();
    for (previous, state) in [(0, initial), (initial, next)] {
        for (bit, control) in [(1, "mount"), (2, "enable")] {
            if (previous ^ state) & bit != 0 {
                assert_eq!(press(&mut engine, control), Verdict::Accepted);
            }
        }
        if let Some(mut revision) = image.take(&mut engine).unwrap() {
            let visit = image
                .producer
                .snapshot()
                .entries()
                .into_iter()
                .find(|(_, url)| url == "/next")
                .unwrap()
                .0
                .visit;
            if revision.header.whole == 0 {
                let changed: Vec<_> = revision.entries.iter().map(|e| e.visit).collect();
                let wanted = if (previous == 1) != (state == 1) {
                    vec![visit]
                } else {
                    vec![]
                };
                assert_eq!(
                    changed, wanted,
                    "only the changed Back fact upserts an entry"
                );
            }
            let seed_set = match seed {
                GuardSeed::KeptAfterUnmount => previous == 1 && state & 1 == 0,
                GuardSeed::Disabled => state == 3,
                GuardSeed::None => false,
            };
            if seed_set {
                let entry = revision
                    .entries
                    .iter_mut()
                    .find(|e| e.visit == visit)
                    .expect("the seeded guard changes a published row");
                *entry = entry.with_back_guarded(true);
            }
            shown.apply(&revision).unwrap();
            assert_eq!(
                image.acknowledge_dialogs(&mut engine, image_stamp(&revision)),
                Ok(vec![])
            );
        }
    }
    let entry = shown
        .entries()
        .into_iter()
        .find(|(_, url)| url == "/next")
        .unwrap()
        .0;
    let fresh = engine.walk().unwrap().unwrap();
    let rebuilt = fresh.sides.entries[&entry.visit].0;
    assert_eq!(rebuilt.back_guarded(), next == 1);
    let before = engine.state(&["guarded".into()]).unwrap();
    let h = shown.header;
    let record = exact_scene::Observation::new(
        h.session,
        h.revision,
        h.generation,
        entry.node,
        shown.item(entry.node).unwrap().node.generation,
        1,
        exact_scene::Observed::Navigation as u32,
        exact_scene::Phase::Completed as u32,
    );
    assert_eq!(
        event(
            &mut engine,
            Event::Observed {
                record,
                value: vec![]
            }
        ),
        Verdict::Accepted
    );
    let dispatched = engine.state(&["guarded".into()]).unwrap() != before;
    if entry.back_guarded() != dispatched {
        return Err(format!(
            "published guard {} disagrees with dispatch {dispatched} in state {next}",
            entry.back_guarded()
        ));
    }
    assert_eq!(dispatched, next == 1);
    assert_eq!(engine.url(), if dispatched { "/next" } else { "/" });
    Ok(())
}

#[test]
fn guarded_back_matches_the_published_visit() {
    for initial in 0..4 {
        for next in 0..4 {
            guard_check(initial, next, GuardSeed::None).unwrap();
        }
    }
    println!("16 generated transitions agree with acknowledged Back and the fresh walk");
    for (initial, next, seed) in [
        (1, 0, GuardSeed::KeptAfterUnmount),
        (1, 3, GuardSeed::Disabled),
    ] {
        let error = guard_check(initial, next, seed).unwrap_err();
        assert!(
            error.contains("published guard true disagrees with dispatch false"),
            "{error}"
        );
        println!("{seed:?}: {error}");
    }
}

#[derive(Clone, Copy, Debug)]
enum Seed {
    None,
    BothDoors,
    NoRevision,
    AcceptStaleStamp,
}

fn companion_check(seed: Seed) -> Result<(), String> {
    let mut engine = selected(interim(APP, SESSION), "/").0;
    let mut plain = Presented::new();
    plain.publish(&mut engine, &[]);
    let mut image = ImageScene::new(SESSION).unwrap();
    let initial = image.take(&mut engine).unwrap().unwrap();
    let mut shown = exact_scene_images::Snapshot::default();
    shown.apply(&initial).unwrap();
    assert_eq!(
        image.acknowledge_dialogs(&mut engine, image_stamp(&initial)),
        Ok(vec![])
    );
    assert_eq!(press(&mut engine, "show"), Verdict::Accepted);
    let revision = image.take(&mut engine).unwrap();
    let revision = match seed {
        Seed::NoRevision => None,
        _ => revision,
    }
    .ok_or("command-only turn yielded no revision")?;
    let stamp = image_stamp(&revision);
    for (foreign, verdict) in [
        (
            Acknowledgement::new(SESSION + 1, stamp.revision, stamp.generation),
            Verdict::WrongSession,
        ),
        (
            Acknowledgement::new(SESSION, stamp.revision, stamp.generation - 1),
            Verdict::StaleGeneration,
        ),
    ] {
        assert_eq!(image.refuse(foreign), verdict);
        assert_eq!(
            image.acknowledge_dialogs(&mut engine, foreign),
            Err(verdict)
        );
    }
    shown.apply(&revision).unwrap();
    let once = image.acknowledge_dialogs(&mut engine, stamp).unwrap();
    let target = node(&mut engine, "confirm");
    assert_eq!(once, [show(target)]);
    assert!(shown.row::<exact_scene_images::Dialog>(target).is_some());
    assert_ne!(stamp.generation, plain.scene.header.generation);
    assert_eq!(
        engine.acknowledge_dialogs(stamp),
        Err(Verdict::StaleGeneration)
    );
    let mut ordinary = engine
        .take_revision()
        .unwrap()
        .map(|revision| {
            plain.apply(&revision);
            engine
                .acknowledge_dialogs(super::delivery::stamp(&revision))
                .unwrap()
        })
        .unwrap_or_default();
    if matches!(seed, Seed::BothDoors) {
        ordinary.extend(once);
    }
    if !ordinary.is_empty() {
        return Err("both doors released the same command".into());
    }
    assert_eq!(press(&mut engine, "close"), Verdict::Accepted);
    plain.publish(&mut engine, &[close(target)]);
    assert!(image.take(&mut engine).unwrap().is_none());
    let stale_core = Acknowledgement::new(
        SESSION,
        plain.scene.header.revision,
        plain.scene.header.generation,
    );
    assert_eq!(
        image.acknowledge_dialogs(&mut engine, stale_core),
        Err(Verdict::StaleGeneration)
    );

    let mut replacement = selected(interim(APP, SESSION), "/").0;
    let mut reopened = ImageScene::new(SESSION).unwrap();
    let current = reopened.take(&mut replacement).unwrap().unwrap();
    let old = if matches!(seed, Seed::AcceptStaleStamp) {
        image_stamp(&current)
    } else {
        image_stamp(&initial)
    };
    if reopened.acknowledge_dialogs(&mut replacement, old) != Err(Verdict::StaleGeneration) {
        return Err("retired companion stamp was accepted".into());
    }
    assert!(
        reopened.take(&mut replacement).unwrap().is_none(),
        "stale acknowledgement changed the flight"
    );
    assert_eq!(
        image.acknowledge_dialogs(&mut replacement, stamp),
        Err(Verdict::StaleGeneration)
    );
    assert_eq!(
        reopened.acknowledge_dialogs(&mut replacement, image_stamp(&current)),
        Ok(vec![])
    );
    Ok(())
}

#[test]
fn the_companion_check_catches_two_doors_a_missing_revision_and_a_stale_stamp() {
    companion_check(Seed::None).unwrap();
    for (seed, reason) in [
        (Seed::BothDoors, "both doors released the same command"),
        (Seed::NoRevision, "command-only turn yielded no revision"),
        (
            Seed::AcceptStaleStamp,
            "retired companion stamp was accepted",
        ),
    ] {
        let error = companion_check(seed).unwrap_err();
        assert_eq!(error, reason);
        println!("{seed:?}: {error}");
    }
}

#[cfg(exact_canvas_draw)]
#[test]
fn canvas_accepts_the_plan_and_releases_dialog_commands_with_its_composite_stamp() {
    use exact_engine_api::{DrawList, DrawSession, Draws};
    use exact_engine_interim::{Calling, Declared, Drawing, Links, DEFAULT_VIEWPORT};
    let source = format!("{APP}      canvas surface=rectangle() width=20 height=10\n");
    let plan = contract::compile(&source).unwrap().encode();
    let mut core = Calling::<Declared>::new(
        &plan,
        SESSION,
        Box::new(crate::harness::Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    assert!(core.select_dialog_commands().unwrap());
    let mut canvas = Drawing::new(
        core,
        DrawSession::new(SESSION).advance(),
        &["rectangle"],
        1.,
    )
    .unwrap();
    canvas.open("/").unwrap();
    let mut displayed = Snapshot::default();
    let frame = canvas.take_canvas_revision().unwrap().unwrap();
    displayed.apply(&frame.scene).unwrap();
    assert_eq!(
        canvas.acknowledge_canvas_dialogs(&frame.acknowledgement),
        Ok(vec![])
    );
    let draws = canvas.take_draws().unwrap();
    assert_eq!(draws.len(), 1);
    assert_eq!(
        canvas.deliver(
            &draws[0].capability,
            Reply::Drawn(Ok(DrawList {
                lists: vec![],
                wants_frame: false,
            }))
        ),
        Verdict::Accepted
    );
    let drawing = canvas.take_canvas_revision().unwrap().unwrap();
    assert!(drawing.scene.nodes.is_empty());
    assert_eq!(drawing.drawings.len(), 1);
    displayed.apply(&drawing.scene).unwrap();
    assert_eq!(
        canvas.acknowledge_canvas_dialogs(&drawing.acknowledgement),
        Ok(vec![])
    );

    let dialog = node(&mut canvas, "confirm");
    for (control, command) in [("show", show(dialog)), ("close", close(dialog))] {
        assert_eq!(press(&mut canvas, control), Verdict::Accepted);
        let frame = canvas
            .take_canvas_revision()
            .unwrap()
            .expect("canvas command-only revision");
        assert!(frame.scene.nodes.is_empty());
        displayed.apply(&frame.scene).unwrap();
        assert_eq!(
            canvas.acknowledge_canvas_dialogs(&frame.acknowledgement),
            Ok(vec![command])
        );
        assert_eq!(
            canvas.acknowledge_canvas_dialogs(&frame.acknowledgement),
            Ok(vec![])
        );
    }
    use exact_scene::{Observation, Observed, Phase};
    let scroll = node(&mut canvas, "scroll");
    let h = displayed.header;
    let mut record = Observation::new(
        h.session,
        h.revision,
        h.generation,
        scroll,
        displayed.item(scroll).unwrap().node.generation,
        0,
        Observed::Scroll as u32,
        Phase::Completed as u32,
    );
    let value = b"10".to_vec();
    record.value_count = value.len() as u32;
    assert_eq!(
        event(&mut canvas, Event::Observed { record, value }),
        Verdict::Accepted
    );
}

#[test]
#[cfg(debug_assertions)]
fn dialog_cost_follows_the_scheduled_command_in_every_publisher() {
    use super::doors;
    use exact_engine_interim::{RECEIPTS, WALK};
    for &door in doors::ALL {
        for rows in [8, 64] {
            let base = r#"component App
  action show
    showModal("dialog")
  view
    main
      button press=show testId="show"
        text "Show"
      dialog id="dialog" testId="dialog"
        text "Dialog"
"#;
            let source = format!("{base}{}", "      text \"Retained\"\n".repeat(rows));
            let plan = contract::compile(&source).unwrap().encode();
            let canvas = contract::compile(&format!(
                "{source}      canvas surface=rectangle() width=20 height=10\n"
            ))
            .unwrap()
            .encode();
            for publisher in [RECEIPTS, WALK] {
                for seeded in [false, true] {
                    let mut engine = door.open(&plan, &canvas, publisher, "/");
                    let mut displayed = door.displayed();
                    let initial = engine.take().unwrap().unwrap();
                    displayed.apply(&initial).unwrap();
                    assert_eq!(engine.acknowledge(&initial.stamp()), Ok(vec![]));
                    engine.core_mut().take_dialog_work();
                    engine.core_mut().take_dialog_calls();
                    engine.core_mut().take_dialog_delivery_work();
                    engine.core_mut().seed_dialog_walk(seeded);

                    let start = std::time::Instant::now();
                    assert_eq!(engine.press("show"), Verdict::Accepted);
                    let frame = engine.take().unwrap().unwrap();
                    displayed.apply(&frame).unwrap();
                    let target = engine.find("dialog").unwrap();
                    assert_eq!(engine.acknowledge(&frame.stamp()), Ok(vec![show(target)]));
                    assert_eq!(engine.acknowledge(&frame.stamp()), Ok(vec![]));
                    assert!(engine.take().unwrap().is_none());

                    let work = engine.core_mut().take_dialog_work();
                    let delivery = engine.core_mut().take_dialog_delivery_work();
                    assert_eq!(engine.core_mut().take_dialog_calls(), [1; 3]);
                    // One existing target, one effect and one revision. No retained-row scan.
                    let bounded = work == [0, 1, 2, 1, 1] && delivery == [1, 1, 0, 0, 0, 0];
                    assert_eq!(bounded, !seeded, "{door:?}, {rows}: {work:?}, {delivery:?}");
                    println!(
                        "{door:?}, {rows} rows, seeded {seeded}: {work:?}, {delivery:?}, {:?}",
                        start.elapsed()
                    );
                }
            }
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn an_unselected_companion_does_zero_dialog_work() {
    use exact_engine_interim::{Linked, Links, DEFAULT_VIEWPORT, RECEIPTS, WALK};
    for publisher in [RECEIPTS, WALK] {
        for rows in [8, 64] {
            let plan = contract::compile(&format!(
                "component App\n  state count = 0\n  action tick\n    count = count + 1\n  view\n    main\n      button press=tick testId=\"tick\"\n        text `${{count}}`\n{}",
                "      text \"Retained\"\n".repeat(rows)
            )).unwrap().encode();
            let new = || {
                Interim::from_plan(
                    &plan,
                    SESSION,
                    Box::new(crate::harness::Fixed),
                    DEFAULT_VIEWPORT,
                    Linked(Links::ALL, publisher),
                )
                .unwrap()
            };
            let (mut control, mut engine) = (new(), new());
            assert!(!engine.select_dialog_commands().unwrap());
            for engine in [&mut control, &mut engine] {
                engine.open("/").unwrap();
            }
            let mut control = Imaged::new(control, SESSION).unwrap();
            let mut engine = Imaged::new(engine, SESSION).unwrap();
            let start = std::time::Instant::now();
            for initial in [true, false] {
                if !initial {
                    assert_eq!(press(&mut control.engine, "tick"), Verdict::Accepted);
                    assert_eq!(press(&mut engine.engine, "tick"), Verdict::Accepted);
                }
                let old = control.take_revision().unwrap().unwrap();
                let new = engine.take_revision().unwrap().unwrap();
                assert_eq!(
                    serde_json::to_vec(&new).unwrap(),
                    serde_json::to_vec(&old).unwrap()
                );
                assert_eq!(control.acknowledge(image_stamp(&old)), Verdict::Accepted);
                assert_eq!(engine.acknowledge_dialogs(image_stamp(&new)), Ok(vec![]));
            }
            let calls = engine.take_dialog_calls();
            let work = engine.take_dialog_work();
            let delivery = engine.take_dialog_delivery_work();
            assert_eq!((calls, work, delivery), ([0; 3], [0; 5], [0; 6]));
            println!(
                "Image, {rows} unselected rows: {calls:?}, {work:?}, {delivery:?}, {:?}",
                start.elapsed()
            );
        }
    }
}

#[test]
fn a_plan_with_only_a_back_guard_selects_the_entry_fact() {
    let source = APP
        .replace("showModal(\"confirm\")", "guarded = guarded + 1")
        .replace("close(\"confirm\")", "guarded = guarded + 1")
        .replace(
            "press=guard disabled=disabled",
            "press=guard disabled=disabled display=\"none\"",
        );
    let plan = contract::compile(&source).unwrap();
    assert!(!exact_engine_interim::dialog_commands_required(&plan));
    assert!(exact_engine_interim::back_guards_required(&plan));
    let mut engine = interim(&source, SESSION);
    assert!(!engine.select_dialog_commands().unwrap());
    engine.open("/next").unwrap();
    assert_eq!(press(&mut engine, "mount"), Verdict::Accepted);
    let mut shown = Presented::new();
    shown.publish(&mut engine, &[]);
    assert!(shown
        .scene
        .entries()
        .iter()
        .any(|(entry, url)| url == "/next" && entry.back_guarded()));
    assert_eq!(event(&mut engine, Event::Back), Verdict::Accepted);
    assert_eq!(engine.state(&["guarded".into()]).unwrap(), ["1"]);
}

#[test]
#[cfg(debug_assertions)]
fn guard_work_reads_only_the_candidates_for_each_visit() {
    use super::doors;
    use exact_engine_interim::{RECEIPTS, WALK};
    for &door in doors::ALL {
        for rows in [8, 64] {
            let source = format!("{APP}{}", "      text \"Retained\"\n".repeat(rows));
            let plan = contract::compile(&source).unwrap().encode();
            let canvas = contract::compile(&format!(
                "{source}      canvas surface=rectangle() width=20 height=10\n"
            ))
            .unwrap()
            .encode();
            for publisher in [RECEIPTS, WALK] {
                for seeded in [false, true] {
                    let mut engine = door.open(&plan, &canvas, publisher, "/next");
                    let initial = engine.take().unwrap().unwrap();
                    assert_eq!(engine.acknowledge(&initial.stamp()), Ok(vec![]));
                    engine.core_mut().take_dialog_delivery_work();
                    engine.core_mut().seed_dialog_walk(seeded);
                    let start = std::time::Instant::now();
                    assert_eq!(engine.press("mount"), Verdict::Accepted);
                    let frame = engine.take().unwrap().unwrap();
                    assert_eq!(engine.acknowledge(&frame.stamp()), Ok(vec![]));
                    let [_, _, _, _, visits, ancestors] =
                        engine.core_mut().take_dialog_delivery_work();
                    // Two retained visits and one capture. Each reads a candidate and walks
                    // its scope and the entry’s own ancestry at depth at most two.
                    let mut bounded = (1..=3).contains(&visits) && ancestors <= 4 * visits;
                    assert_eq!(engine.input(Event::Back), Verdict::Accepted);
                    let [_, _, _, _, back_visits, back_ancestors] =
                        engine.core_mut().take_dialog_delivery_work();
                    bounded &= (back_visits, back_ancestors) == (1, 3);
                    assert_eq!(
                        bounded, !seeded,
                        "{visits}/{ancestors}, {back_visits}/{back_ancestors}"
                    );
                    println!("{door:?}, {rows} rows, seeded {seeded}: publication {visits}/{ancestors}, Back {back_visits}/{back_ancestors}, {:?}", start.elapsed());
                }
            }
        }
    }
}
