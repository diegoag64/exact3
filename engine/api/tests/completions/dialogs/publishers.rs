use super::companion::image_stamp;
use super::delivery::{stamp, SESSION};
use super::*;
use exact_engine_api::ShownInputs;
use exact_engine_images::ImageScene;
use exact_engine_interim::{
    CapturedInputs, Linked, Links, Publish, DEFAULT_VIEWPORT, RECEIPTS, WALK,
};
use exact_scene::{Observation, Observed, Phase};

const SOURCE: &str = include_str!("../dialog-regressions.contract");
type Core = Interim<CapturedInputs<false, true>>;

fn open(plan: &[u8], publish: Publish, url: &str) -> Core {
    let mut engine = Core::from_captured_plan::<false>(
        plan,
        SESSION,
        Box::new(crate::harness::Fixed),
        DEFAULT_VIEWPORT,
        Linked(Links::ALL, publish),
    )
    .unwrap();
    engine.select_dialog_commands().unwrap();
    engine.open(url).unwrap();
    engine
}

fn activate_image(
    engine: &mut Core,
    image: &ImageScene,
    shown: &exact_scene_images::Snapshot,
    invoker: u32,
) -> Verdict {
    let identity = engine.shown_identity();
    let target = Target::new(
        shown.header.revision,
        invoker,
        shown.item(invoker).unwrap().node.generation,
    );
    image.dispatch_shown(
        engine,
        identity,
        target,
        Event::Native {
            target,
            kind: NativeEvent::Activate,
            request: 0,
            value: String::new(),
        },
    )
}

fn complete(
    session: u64,
    revision: u64,
    generation: u32,
    node: u32,
    node_generation: u32,
) -> Event {
    Event::Observed {
        record: Observation::new(
            session,
            revision,
            generation,
            node,
            node_generation,
            1,
            Observed::Navigation as u32,
            Phase::Completed as u32,
        ),
        value: Vec::new(),
    }
}

fn image_sequence(
    plan: &[u8],
    publish: Publish,
    order: usize,
    seed: Option<&'static str>,
) -> Vec<&'static str> {
    let mut failures = Vec::new();
    let mut engine = open(plan, publish, "/");
    install_seed(&mut engine, seed);
    let mut image = ImageScene::new(SESSION).unwrap();
    let mut ordinary_shown = Snapshot::default();
    let mut image_shown = exact_scene_images::Snapshot::default();
    let ordinary = engine.take_revision().unwrap().unwrap();
    let ordinary_stamp = stamp(&ordinary);
    let settle_ordinary = |engine: &mut Core, shown: &mut Snapshot| {
        if order & 8 == 0 {
            shown.apply(&ordinary).unwrap();
            assert_eq!(engine.acknowledge_dialogs(ordinary_stamp), Ok(vec![]));
        } else {
            assert_eq!(engine.refuse(ordinary_stamp), Verdict::Accepted);
            assert!(engine.acknowledge_dialogs(ordinary_stamp).is_err());
        }
    };
    if order & 1 == 0 {
        settle_ordinary(&mut engine, &mut ordinary_shown);
    }
    assert_eq!(press(&mut engine, "retarget"), Verdict::Accepted);
    let first = image.take(&mut engine).unwrap().unwrap();
    let first_stamp = image_stamp(&first);
    assert_eq!(ordinary_stamp.revision, first_stamp.revision);
    assert_ne!(ordinary_stamp.generation, first_stamp.generation);
    assert!(image
        .acknowledge_dialogs(&mut engine, ordinary_stamp)
        .is_err());
    assert!(engine.acknowledge_dialogs(first_stamp).is_err());
    let invoker = node(&mut engine, "invoker");
    let b = node(&mut engine, "b");
    if order & 1 == 0 {
        image_shown.apply(&first).unwrap();
        if activate_image(&mut engine, &image, &image_shown, invoker) != Verdict::Accepted {
            failures.push("I1: applied image activation was refused at an equal ordinary revision");
        }
    }
    if order & 1 != 0 && order & 2 == 0 {
        settle_ordinary(&mut engine, &mut ordinary_shown);
    }
    if order & 1 != 0 {
        image_shown.apply(&first).unwrap();
    }
    assert_eq!(
        image.acknowledge_dialogs(&mut engine, first_stamp),
        Ok(vec![])
    );
    if order & 3 == 3 {
        settle_ordinary(&mut engine, &mut ordinary_shown);
    }
    if order & 8 != 0 {
        let resend = engine.take_revision().unwrap().unwrap();
        assert_eq!(resend.header.whole, 1);
        ordinary_shown.apply(&resend).unwrap();
        assert_eq!(engine.acknowledge_dialogs(stamp(&resend)), Ok(vec![]));
    }
    assert_eq!(press(&mut engine, "tick"), Verdict::Accepted);
    let second = image.take(&mut engine).unwrap().unwrap();
    let second_stamp = image_stamp(&second);
    if order & 4 != 0 {
        assert_eq!(image.refuse(second_stamp), Verdict::Accepted);
        assert!(image
            .acknowledge_dialogs(&mut engine, second_stamp)
            .is_err());
    } else {
        image_shown.apply(&second).unwrap();
        assert_eq!(
            image.acknowledge_dialogs(&mut engine, second_stamp),
            Ok(vec![])
        );
    }
    if order & 1 != 0
        && activate_image(&mut engine, &image, &image_shown, invoker) != Verdict::Accepted
    {
        failures.push("I3: overlapping publishers lost the image invocation base");
    }
    assert_eq!(press(&mut engine, "close-b"), Verdict::Accepted);
    let actual = image.take(&mut engine).unwrap().map_or(vec![], |frame| {
        let stamp = image_stamp(&frame);
        image_shown.apply(&frame).unwrap();
        image.acknowledge_dialogs(&mut engine, stamp).unwrap()
    });
    if actual != [close(b)] {
        failures.push(if order & 1 == 0 {
            "I1: activation resolved the ordinary A instead of the image B"
        } else {
            "I3: an image delta failed to inherit the invoker targeting B"
        });
    }
    failures
}

fn receipt_sequence(plan: &[u8], publish: Publish) -> Vec<&'static str> {
    let mut engine = open(plan, publish, "/");
    assert_eq!(press(&mut engine, "show-a"), Verdict::Accepted);
    let ordinary = engine.take_revision().unwrap().unwrap();
    let stamp = stamp(&ordinary);
    let scope = engine.open_companion_dialogs(SESSION).unwrap().unwrap();
    scope.applied(stamp);
    if engine.release_companion_dialogs(stamp).is_empty() {
        let mut shown = Snapshot::default();
        shown.apply(&ordinary).unwrap();
        let a = node(&mut engine, "a");
        assert_eq!(engine.acknowledge_dialogs(stamp), Ok(vec![show(a)]));
        vec![]
    } else {
        vec!["I2: a companion receipt released an unapplied ordinary batch"]
    }
}

fn navigation_sequence(
    plan: &[u8],
    publish: Publish,
    seed: Option<&'static str>,
) -> Vec<&'static str> {
    let mut engine = open(plan, publish, "/");
    let mut ordinary = Snapshot::default();
    let first = engine.take_revision().unwrap().unwrap();
    ordinary.apply(&first).unwrap();
    assert_eq!(engine.acknowledge_dialogs(stamp(&first)), Ok(vec![]));
    assert_eq!(press(&mut engine, "use-header"), Verdict::Accepted);
    assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
    let mut image = ImageScene::new(SESSION).unwrap();
    let frame = image.take(&mut engine).unwrap().unwrap();
    let mut shown = exact_scene_images::Snapshot::default();
    shown.apply(&frame).unwrap();
    assert_eq!(
        image.acknowledge_dialogs(&mut engine, image_stamp(&frame)),
        Ok(vec![])
    );
    let node = node(&mut engine, "header-control");
    let h = shown.header;
    let observed = complete(
        h.session,
        h.revision,
        h.generation,
        node,
        shown.item(node).unwrap().node.generation,
    );
    install_seed(&mut engine, seed);
    let first = event(&mut engine, observed.clone());
    let second = event(&mut engine, observed);
    let count = engine.state(&["guarded".into()]).unwrap();
    if first != Verdict::Accepted || second != Verdict::Dropped || count != ["1"] {
        vec!["I4: one completed standalone image interaction must dispatch Back once"]
    } else {
        vec![]
    }
}

#[cfg(exact_canvas_draw)]
fn canvas_sequence(
    plan: &[u8],
    publish: Publish,
    order: usize,
    seed: Option<&'static str>,
) -> Vec<&'static str> {
    use super::doors::{Door, Kind};
    use exact_engine_api::Draws;
    let mut door = Kind::Canvas.open(&[], plan, publish, "/");
    let a = door.find("a").unwrap();
    assert_eq!(door.press("show-a"), Verdict::Accepted);
    let mut failures = Vec::new();
    let Door::Canvas(canvas) = &mut door else {
        unreachable!()
    };
    install_seed(&mut **canvas, seed);
    if order & 1 == 0 && Engine::take_revision(&mut **canvas).is_ok() {
        failures.push("I5: ordinary take entered a canvas engine");
        return failures;
    }
    let frame = canvas.take_canvas_revision().unwrap().unwrap();
    let ordinary = stamp(&frame.scene);
    if Engine::acknowledge(&mut **canvas, ordinary) != Verdict::OutOfOrder {
        failures.push("I5: ordinary acknowledgement entered a canvas engine");
    }
    if DialogCommands::acknowledge_dialogs(&mut **canvas, ordinary) != Err(Verdict::OutOfOrder) {
        failures.push("I5: ordinary dialog acknowledgement entered a canvas engine");
    }
    if Engine::refuse(&mut **canvas, ordinary) != Verdict::OutOfOrder {
        failures.push("I5: ordinary refusal entered a canvas engine");
    }
    let ack = frame.acknowledgement.clone();
    if order & 2 == 0 {
        let mut shown = Snapshot::default();
        shown.apply(&frame.scene).unwrap();
        if canvas.acknowledge_canvas_dialogs(&ack) != Ok(vec![show(a)]) {
            failures.push("I5: the canvas batch did not survive a foreign door");
        }
        if failures.is_empty() && order & 8 != 0 {
            assert_eq!(press(canvas, "use-header"), Verdict::Accepted);
            assert_eq!(press(canvas, "push"), Verdict::Accepted);
            let routed = canvas.take_canvas_revision().unwrap().unwrap();
            shown.apply(&routed.scene).unwrap();
            assert_eq!(
                canvas.acknowledge_canvas_dialogs(&routed.acknowledgement),
                Ok(vec![])
            );
            let id = node(canvas, "header-control");
            let h = shown.header;
            let observed = complete(
                h.session,
                h.revision,
                h.generation,
                id,
                shown.item(id).unwrap().node.generation,
            );
            if event(canvas, observed.clone()) != Verdict::Accepted
                || canvas.state(&["guarded".into()]).unwrap() != ["1"]
            {
                failures.push("I4: canvas navigation did not dispatch its acknowledged guard");
            }
            if order & 4 != 0
                && (event(canvas, observed) != Verdict::Dropped
                    || canvas.state(&["guarded".into()]).unwrap() != ["1"])
            {
                failures.push("duplicate canvas completion ran the Back guard again");
            }
        }
    } else if canvas.refuse_canvas(&ack) != Verdict::Accepted {
        failures.push("I5: the canvas flight did not survive for its own refusal");
    }
    failures
}

#[test]
fn generated_two_publishers_on_one_engine() {
    let started = std::time::Instant::now();
    let plan = contract::compile(SOURCE).unwrap().encode();
    #[cfg(exact_canvas_draw)]
    let canvas = canvas_plan();
    let mut failures = std::collections::BTreeMap::new();
    let mut sequences = 0;
    for publish in [RECEIPTS, WALK] {
        for order in 0..32 {
            let image = if order & 16 == 0 {
                image_sequence(&plan, publish, order, None)
            } else {
                wrapped_input_sequence(&plan, publish, order, None)
            };
            for failure in image {
                *failures.entry(failure).or_insert(0) += 1;
            }
            #[cfg(exact_canvas_draw)]
            for failure in canvas_sequence(&canvas, publish, order, None) {
                *failures.entry(failure).or_insert(0) += 1;
            }
            sequences += 1 + usize::from(cfg!(exact_canvas_draw));
        }
        for failure in receipt_sequence(&plan, publish)
            .into_iter()
            .chain(navigation_sequence(&plan, publish, None))
        {
            *failures.entry(failure).or_insert(0) += 1;
        }
        sequences += 2;
    }
    println!(
        "{sequences} paired schedules in {:?}; failures by invariant: {failures:#?}",
        started.elapsed()
    );
    assert!(failures.is_empty());
}

fn install_seed<S: exact_engine_interim::Answering>(
    engine: &mut Interim<S>,
    seed: Option<&'static str>,
) {
    #[cfg(debug_assertions)]
    if let Some(seed) = seed {
        engine.seed_dialog_publisher(seed);
    }
    #[cfg(not(debug_assertions))]
    let _ = (engine, seed);
}

#[cfg(debug_assertions)]
fn admit_image_receipt(plan: &[u8], seed: Option<&'static str>) -> Result<(), &'static str> {
    use exact_engine_interim::CompanionInput;
    let mut engine = open(plan, RECEIPTS, "/");
    let ordinary = engine.take_revision().unwrap().unwrap();
    let mut shown = Snapshot::default();
    shown.apply(&ordinary).unwrap();
    let ordinary = stamp(&ordinary);
    assert_eq!(engine.acknowledge_dialogs(ordinary), Ok(vec![]));
    assert_eq!(press(&mut engine, "show-a"), Verdict::Accepted);
    let mut image = ImageScene::new(SESSION).unwrap();
    let frame = image.take(&mut engine).unwrap().unwrap();
    let stamp = image_stamp(&frame);
    assert_eq!(ordinary.revision, stamp.revision);
    let mut shown = exact_scene_images::Snapshot::default();
    shown.apply(&frame).unwrap();
    let scope = <ImageScene as CompanionInput<CapturedInputs<false, true>>>::dialog_scope(&image)
        .unwrap()
        .clone();
    install_seed(&mut engine, seed);
    scope.applied(ordinary);
    scope.applied(stamp);
    if !engine.release_companion_dialogs(ordinary).is_empty() {
        return Err("release let an ordinary stamp settle the image batch");
    }
    let a = node(&mut engine, "a");
    if image.acknowledge_dialogs(&mut engine, stamp) != Ok(vec![show(a)]) {
        return Err("receipt let a foreign stamp block the image receipt");
    }
    Ok(())
}

#[cfg(debug_assertions)]
fn use_image_with_a_different_engine(
    plan: &[u8],
    seed: Option<&'static str>,
) -> Result<(), &'static str> {
    let mut owner = open(plan, RECEIPTS, "/");
    let mut other = open(plan, RECEIPTS, "/");
    let mut image = ImageScene::new(SESSION).unwrap();
    assert_eq!(press(&mut owner, "show-a"), Verdict::Accepted);
    let frame = image.take(&mut owner).unwrap().unwrap();
    let stamp = image_stamp(&frame);
    install_seed(&mut other, seed);
    if image.take(&mut other).is_ok() {
        return Err("image take admitted a different engine");
    }
    if image.acknowledge_dialogs(&mut other, stamp) != Err(Verdict::StaleGeneration) {
        return Err("image apply admitted a different engine");
    }
    let mut shown = exact_scene_images::Snapshot::default();
    shown.apply(&frame).unwrap();
    let a = node(&mut owner, "a");
    assert_eq!(
        image.acknowledge_dialogs(&mut owner, stamp),
        Ok(vec![show(a)])
    );
    Ok(())
}

#[cfg(debug_assertions)]
fn image_navigation_rejects_an_ordinary_stamp(
    plan: &[u8],
    seed: Option<&'static str>,
) -> Result<(), &'static str> {
    let mut engine = super::delivery::open(plan, RECEIPTS, "/next");
    let mut ordinary = Presented::new();
    ordinary.publish(&mut engine, &[]);
    let node = node(&mut engine, "header-control");
    let h = ordinary.scene.header;
    let event = complete(
        h.session,
        h.revision,
        h.generation,
        node,
        ordinary.scene.item(node).unwrap().node.generation,
    );
    let mut image = exact_engine_images::Imaged::new(engine, SESSION).unwrap();
    let frame = image.take_revision().unwrap().unwrap();
    let mut shown = exact_scene_images::Snapshot::default();
    shown.apply(&frame).unwrap();
    assert_eq!(image.acknowledge_dialogs(image_stamp(&frame)), Ok(vec![]));
    install_seed(&mut image.engine, seed);
    assert_eq!(image.post(event), Verdict::Queued);
    if image.run() != Verdict::StaleGeneration || image.url() != "/next" {
        return Err("navigation accepted the ordinary publisher’s observation");
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn each_seeded_publisher_check_is_refused_by_its_invariant() {
    let plan = contract::compile(SOURCE).unwrap().encode();
    for (check, run, refusal) in [
        (
            "receipt",
            admit_image_receipt as fn(&[u8], Option<&'static str>) -> Result<(), &'static str>,
            "receipt let a foreign stamp block the image receipt",
        ),
        (
            "release",
            admit_image_receipt,
            "release let an ordinary stamp settle the image batch",
        ),
        (
            "image take",
            use_image_with_a_different_engine,
            "image take admitted a different engine",
        ),
        (
            "image apply",
            use_image_with_a_different_engine,
            "image apply admitted a different engine",
        ),
        (
            "navigation",
            image_navigation_rejects_an_ordinary_stamp,
            "navigation accepted the ordinary publisher’s observation",
        ),
    ] {
        assert_eq!(run(&plan, None), Ok(()));
        assert_eq!(run(&plan, Some(check)), Err(refusal));
        println!("{check}: {refusal}");
    }
    for (check, actual, refusal) in [
        (
            "lookup",
            image_sequence(&plan, RECEIPTS, 0, Some("lookup")),
            "I1: activation resolved the ordinary A instead of the image B",
        ),
        (
            "interaction",
            navigation_sequence(&plan, RECEIPTS, Some("interaction")),
            "I4: one completed standalone image interaction must dispatch Back once",
        ),
    ] {
        assert!(actual.contains(&refusal), "{check}: {actual:?}");
        println!("{check}: {refusal}");
    }
    #[cfg(exact_canvas_draw)]
    {
        let canvas = canvas_plan();
        for (check, order, refusal) in [
            ("take", 0, "I5: ordinary take entered a canvas engine"),
            (
                "acknowledge",
                1,
                "I5: ordinary acknowledgement entered a canvas engine",
            ),
            ("refuse", 1, "I5: ordinary refusal entered a canvas engine"),
        ] {
            assert!(canvas_sequence(&canvas, RECEIPTS, order, None).is_empty());
            let actual = canvas_sequence(&canvas, RECEIPTS, order, Some(check));
            assert!(actual.contains(&refusal), "{check}: {actual:?}");
            println!("{check}: {refusal}");
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn image_navigation_counts_changed_rows_and_one_dispatch() {
    for publish in [RECEIPTS, WALK] {
        for retained in [8, 64] {
            let source = format!("{SOURCE}{}", "      text \"Retained\"\n".repeat(retained));
            let plan = contract::compile(&source).unwrap().encode();
            for seed in [None, Some("navigation walk")] {
                let mut engine = open(&plan, publish, "/next");
                assert_eq!(press(&mut engine, "use-header"), Verdict::Accepted);
                let mut image = ImageScene::new(SESSION).unwrap();
                let first = image.take(&mut engine).unwrap().unwrap();
                let mut shown = exact_scene_images::Snapshot::default();
                shown.apply(&first).unwrap();
                assert_eq!(
                    image.acknowledge_dialogs(&mut engine, image_stamp(&first)),
                    Ok(vec![])
                );
                assert!(first.nodes.len() >= retained);
                assert_eq!(
                    engine.take_image_navigation_work(),
                    [first.nodes.len(), first.nodes.len(), 0, 0]
                );
                let start = std::time::Instant::now();
                assert_eq!(press(&mut engine, "tick"), Verdict::Accepted);
                let second = image.take(&mut engine).unwrap().unwrap();
                shown.apply(&second).unwrap();
                assert_eq!(
                    image.acknowledge_dialogs(&mut engine, image_stamp(&second)),
                    Ok(vec![])
                );
                assert!(second.nodes.len() + second.removals.len() <= 1);
                let node = node(&mut engine, "header-control");
                let h = shown.header;
                let observed = complete(
                    h.session,
                    h.revision,
                    h.generation,
                    node,
                    shown.item(node).unwrap().node.generation,
                );
                install_seed(&mut engine, seed);
                assert_eq!(event(&mut engine, observed.clone()), Verdict::Accepted);
                assert_eq!(event(&mut engine, observed), Verdict::Dropped);
                let work = engine.take_image_navigation_work();
                let bounded = work[0] <= 1 && work[1] <= 1 && work[2] <= 8 && work[3] == 1;
                assert_eq!(bounded, seed.is_none(), "{retained} rows: {work:?}");
                println!(
                    "{retained} retained rows, seed {seed:?}: {work:?} in {:?}",
                    start.elapsed()
                );
            }
        }
    }
}

#[cfg(exact_canvas_draw)]
fn canvas_plan() -> Vec<u8> {
    contract::compile(&format!(
        "{SOURCE}      canvas surface=rectangle() width=20 height=10\n"
    ))
    .unwrap()
    .encode()
}

#[cfg(exact_canvas_draw)]
#[test]
fn ordinary_refusal_leaves_the_canvas_batch_releasable() {
    let plan = canvas_plan();
    for publish in [RECEIPTS, WALK] {
        assert!(canvas_sequence(&plan, publish, 1, None).is_empty());
    }
}

#[cfg(exact_canvas_draw)]
#[test]
fn ordinary_take_leaves_the_canvas_batch_for_the_composite() {
    let plan = canvas_plan();
    for publish in [RECEIPTS, WALK] {
        assert!(canvas_sequence(&plan, publish, 0, None).is_empty());
    }
}

#[test]
fn equal_revision_numbers_use_the_image_invocation() {
    let plan = contract::compile(SOURCE).unwrap().encode();
    for publish in [RECEIPTS, WALK] {
        assert!(image_sequence(&plan, publish, 0, None).is_empty());
    }
}

#[test]
fn overlapping_takes_keep_the_image_invocation_in_a_later_delta() {
    let plan = contract::compile(SOURCE).unwrap().encode();
    for publish in [RECEIPTS, WALK] {
        for order in [1, 3] {
            assert!(image_sequence(&plan, publish, order, None).is_empty());
        }
    }
}

#[test]
fn standalone_image_navigation_dispatches_its_acknowledged_guard_once() {
    let plan = contract::compile(SOURCE).unwrap().encode();
    for publish in [RECEIPTS, WALK] {
        assert!(navigation_sequence(&plan, publish, None).is_empty());
    }
}

#[test]
fn companion_receipt_cannot_release_an_unapplied_ordinary_batch() {
    let plan = contract::compile(SOURCE).unwrap().encode();
    for publish in [RECEIPTS, WALK] {
        assert!(receipt_sequence(&plan, publish).is_empty());
    }
}

fn wrapped_input_sequence(
    plan: &[u8],
    publish: Publish,
    order: usize,
    seed: Option<&'static str>,
) -> Vec<&'static str> {
    use exact_engine_images::Imaged;
    let mut engine = open(plan, publish, "/");
    assert_eq!(press(&mut engine, "use-header"), Verdict::Accepted);
    assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
    let invoker = node(&mut engine, "invoker");
    let mut ordinary = Presented::new();
    ordinary.publish(&mut engine, &[]);
    let h = ordinary.scene.header;
    let ordinary_stamp = Acknowledgement::new(h.session, h.revision, h.generation);
    let generation = ordinary.scene.item(invoker).unwrap().node.generation;
    let target = Target::new(h.revision, invoker, generation);
    let activate = Event::Native {
        target,
        kind: NativeEvent::Activate,
        request: 0,
        value: String::new(),
    };
    assert_eq!(press(&mut engine, "retarget"), Verdict::Accepted);
    if order & 1 != 0 {
        let verdict = if order & 2 != 0 {
            let capture = engine.shown_identity();
            engine.post_shown(capture, target.revision, generation, activate.clone())
        } else {
            engine.post(activate.clone())
        };
        assert_eq!(verdict, Verdict::Queued);
    }
    let mut image = Imaged::new(engine, SESSION).unwrap();
    install_seed(&mut image.engine, seed);
    let initial = image.take_revision().unwrap().unwrap();
    let own = image_stamp(&initial);
    assert_eq!(own.revision, ordinary_stamp.revision);
    assert_ne!(own.generation, ordinary_stamp.generation);
    let mut failures = Vec::new();
    let take = image.engine.take_revision();
    let refuse = image.engine.refuse(own);
    let acknowledge = image.engine.acknowledge(own);
    if take.is_ok() || refuse != Verdict::OutOfOrder || acknowledge != Verdict::OutOfOrder {
        failures.push("image owner admitted an ordinary publication operation");
    }
    assert_eq!(image.acknowledge_dialogs(own), Ok(vec![]));
    if order & 1 != 0 {
        if image.run() != Verdict::StaleGeneration {
            failures.push("queued activation changed publishers");
        }
        assert_eq!(press(&mut image.engine, "close-b"), Verdict::Accepted);
        if image.take_revision().unwrap().is_some() {
            failures.push("queued activation opened the image dialog");
        }
    } else {
        assert_eq!(image.post(Event::Back), Verdict::Queued);
        if !matches!(
            Engine::run(&mut image.engine),
            Verdict::OutOfOrder | Verdict::Dropped
        ) || image.url() != "/next"
            || image.state(&["guarded".into()]).unwrap() != ["0"]
        {
            failures.push("ordinary Back entered an image-owned engine");
        }
        while image.run() != Verdict::Idle {}
        let before = image.state(&["guarded".into()]).unwrap();
        assert_eq!(image.post(activate), Verdict::Queued);
        if !matches!(
            Engine::run(&mut image.engine),
            Verdict::OutOfOrder | Verdict::Dropped
        ) || image.state(&["guarded".into()]).unwrap() != before
        {
            failures.push("ordinary activation entered an image-owned engine");
        }
    }
    failures
}

#[test]
fn wrapped_input_keeps_its_publisher() {
    let plan = contract::compile(SOURCE).unwrap().encode();
    for publish in [RECEIPTS, WALK] {
        for order in [0, 1, 3] {
            let failures = wrapped_input_sequence(&plan, publish, order, None);
            assert!(failures.is_empty(), "{order}: {failures:?}");
        }
    }
}

#[test]
fn captured_image_dismissal_uses_the_image_target() {
    use exact_engine_api::Question;
    use exact_engine_images::Imaged;
    assert_eq!(SOURCE.matches("    showModal(\"missing\")").count(), 1);
    let source = SOURCE.replace("    showModal(\"missing\")", "");
    let plan = contract::compile(&source).unwrap().encode();
    for publish in [RECEIPTS, WALK] {
        for captured in [false, true] {
            let mut engine = open(&plan, publish, "/");
            let a = node(&mut engine, "a");
            assert_eq!(press(&mut engine, "show-a"), Verdict::Accepted);
            let mut host = Imaged::new(engine, SESSION).unwrap();
            let mut shown = exact_scene_images::Snapshot::default();
            let frame = host.take_revision().unwrap().unwrap();
            shown.apply(&frame).unwrap();
            assert_eq!(
                host.acknowledge_dialogs(image_stamp(&frame)),
                Ok(vec![show(a)])
            );
            let close_a = node(&mut host.engine, "close-a");
            assert_eq!(host.post(Event::Press { node: close_a }), Verdict::Queued);
            assert_eq!(host.run(), Verdict::Accepted);
            let frame = host.take_revision().unwrap().unwrap();
            shown.apply(&frame).unwrap();
            assert_eq!(
                host.acknowledge_dialogs(image_stamp(&frame)),
                Ok(vec![close(a)])
            );
            let target = Target::new(
                shown.header.revision,
                a,
                shown.item(a).unwrap().node.generation,
            );
            let dismissal = Event::Native {
                target,
                kind: NativeEvent::Close,
                request: 0,
                value: String::new(),
            };
            let posted = if captured {
                let identity = host.shown_identity();
                host.post_shown(identity, target.revision, target.generation, dismissal)
            } else {
                host.post(dismissal)
            };
            assert_eq!(posted, Verdict::Queued);
            host.sync(Question::Find {
                test_id: "a".into(),
            })
            .unwrap();
            assert_eq!(host.state(&["tick".into()]).unwrap(), ["1"]);
            assert_eq!(host.run(), Verdict::Idle);
        }
    }
}

#[test]
fn completed_navigation_attempts_a_guard_once_on_each_publisher() {
    use super::doors::{Displayed, ALL};
    assert_eq!(
        SOURCE
            .matches("  action guard\n    guarded = guarded + 1\n    showModal(\"a\")")
            .count(),
        1
    );
    let refused = SOURCE.replace(
        "  action guard\n    guarded = guarded + 1\n    showModal(\"a\")",
        "  action guard\n    guarded = guarded + 1\n    showModal(\"missing\")",
    );
    let mut failures = Vec::new();
    for (source, first) in [
        (SOURCE, Verdict::Accepted),
        (&refused, Verdict::CommitRefused),
    ] {
        for retained in [8, 64] {
            let source = format!("{source}{}", "      text \"Retained\"\n".repeat(retained));
            let plan = contract::compile(&source).unwrap().encode();
            let canvas = contract::compile(&format!(
                "{source}      canvas surface=rectangle() width=20 height=10\n"
            ))
            .unwrap()
            .encode();
            for publish in [RECEIPTS, WALK] {
                for &kind in ALL {
                    let mut door = kind.open(&plan, &canvas, publish, "/");
                    assert_eq!(door.press("use-header"), Verdict::Accepted);
                    assert_eq!(door.press("push"), Verdict::Accepted);
                    let frame = door.take().unwrap().unwrap();
                    let mut shown = kind.displayed();
                    shown.apply(&frame).unwrap();
                    assert_eq!(door.acknowledge(&frame.stamp()), Ok(vec![]));
                    let node = door.find("header-control").unwrap();
                    let (session, generation) = match &shown {
                        Displayed::Standard(scene) => {
                            (scene.header.session, scene.header.generation)
                        }
                        Displayed::Image(scene) => (scene.header.session, scene.header.generation),
                    };
                    let input = complete(
                        session,
                        shown.revision(),
                        generation,
                        node,
                        shown.generation(node).unwrap(),
                    );
                    #[cfg(debug_assertions)]
                    door.core_mut().take_image_navigation_work();
                    let start = std::time::Instant::now();
                    let a = door.input(input.clone());
                    let b = door.input(input);
                    #[cfg(debug_assertions)]
                    {
                        let work = door.core_mut().take_image_navigation_work();
                        assert_eq!(work[3], 1, "{kind:?} {retained}: one dispatch attempt");
                        println!(
                            "{kind:?}, {retained} retained rows: {work:?} in {:?}",
                            start.elapsed()
                        );
                    }
                    #[cfg(not(debug_assertions))]
                    let _ = start;
                    if (a, b) != (first, Verdict::Dropped) {
                        failures.push(format!("{kind:?} {first:?}: got {a:?}, {b:?}"));
                    }
                    assert_eq!(door.core().url(), "/next");
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

fn applied_batch_after_rejection(
    plan: &[u8],
    publish: Publish,
    seed: Option<&'static str>,
) -> Result<(), &'static str> {
    use exact_engine_interim::CompanionInput;
    let mut engine = open(plan, publish, "/");
    install_seed(&mut engine, seed);
    let a = node(&mut engine, "a");
    let invoker = node(&mut engine, "invoker");
    let mut image = ImageScene::new(SESSION).unwrap();
    let mut shown = exact_scene_images::Snapshot::default();
    let first = image.take(&mut engine).unwrap().unwrap();
    shown.apply(&first).unwrap();
    let target = Target::new(
        shown.header.revision,
        invoker,
        shown.item(invoker).unwrap().node.generation,
    );
    assert_eq!(
        image.acknowledge_dialogs(&mut engine, image_stamp(&first)),
        Ok(vec![])
    );
    for _ in 0..2 {
        assert_eq!(press(&mut engine, "tick"), Verdict::Accepted);
        let frame = image.take(&mut engine).unwrap().unwrap();
        shown.apply(&frame).unwrap();
        assert_eq!(
            image.acknowledge_dialogs(&mut engine, image_stamp(&frame)),
            Ok(vec![])
        );
    }
    assert_eq!(press(&mut engine, "show-a"), Verdict::Accepted);
    let frame = image.take(&mut engine).unwrap().unwrap();
    shown.apply(&frame).unwrap();
    let stamp = image_stamp(&frame);
    let scope =
        <ImageScene as CompanionInput<CapturedInputs<false, true>>>::dialog_scope(&image).unwrap();
    scope.applied(stamp);
    let capture = engine.shown_identity();
    assert_eq!(
        image.dispatch_shown(
            &mut engine,
            capture,
            target,
            Event::Native {
                target,
                kind: NativeEvent::Activate,
                request: 0,
                value: String::new(),
            }
        ),
        Verdict::Dropped
    );
    if engine.release_companion_dialogs(stamp) != [show(a)] {
        return Err("reconciling a rejected activation consumed the applied batch");
    }
    Ok(())
}

#[test]
fn rejected_activation_leaves_an_applied_batch_for_release() {
    let plan = contract::compile(SOURCE).unwrap().encode();
    for publish in [RECEIPTS, WALK] {
        assert_eq!(applied_batch_after_rejection(&plan, publish, None), Ok(()));
    }
}

fn later_command_after_batch(
    plan: &[u8],
    publish: Publish,
    seed: Option<&'static str>,
) -> Result<(), &'static str> {
    use exact_engine_interim::{CompanionInput, DialogScene};
    let mut engine = open(plan, publish, "/");
    install_seed(&mut engine, seed);
    let a = node(&mut engine, "a");
    let mut image = ImageScene::new(SESSION).unwrap();
    let frame = image.take(&mut engine).unwrap().unwrap();
    assert_eq!(
        image.acknowledge_dialogs(&mut engine, image_stamp(&frame)),
        Ok(vec![])
    );
    let scope =
        <ImageScene as CompanionInput<CapturedInputs<false, true>>>::dialog_scope(&image).unwrap();
    let scene = DialogScene {
        generation_of_dialog: &|_| None,
        #[cfg(debug_assertions)]
        count_rows: &|| 0,
        back: None,
    };
    let batch = engine.prepare_companion_dialogs(scope, &scene).unwrap();
    assert!(!batch.needs_revision());
    assert_eq!(press(&mut engine, "show-a"), Verdict::Accepted);
    engine.publish_companion_dialogs(scope, &scene, None, batch);
    let frame = image
        .take(&mut engine)
        .unwrap()
        .ok_or("the later command lost its publication")?;
    assert_eq!(
        image.acknowledge_dialogs(&mut engine, image_stamp(&frame)),
        Ok(vec![show(a)])
    );
    Ok(())
}

#[test]
fn publishing_an_earlier_batch_keeps_commands_from_later_turns() {
    let plan = contract::compile(SOURCE).unwrap().encode();
    for publish in [RECEIPTS, WALK] {
        assert_eq!(later_command_after_batch(&plan, publish, None), Ok(()));
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_input_ownership_and_batch_defects_fail_their_schedule() {
    let plan = contract::compile(SOURCE).unwrap().encode();
    for (order, seed, expected) in [
        (
            0,
            "input owner",
            "ordinary Back entered an image-owned engine",
        ),
        (3, "queued owner", "queued activation changed publishers"),
    ] {
        assert!(wrapped_input_sequence(&plan, RECEIPTS, order, None).is_empty());
        let failures = wrapped_input_sequence(&plan, RECEIPTS, order, Some(seed));
        assert!(failures.contains(&expected), "{seed}: {failures:?}");
        println!("{seed}: {expected}");
    }
    #[cfg(exact_canvas_draw)]
    {
        let canvas = canvas_plan();
        assert!(canvas_sequence(&canvas, RECEIPTS, 12, None).is_empty());
        let failures = canvas_sequence(&canvas, RECEIPTS, 12, Some("interaction"));
        assert_eq!(
            failures,
            ["duplicate canvas completion ran the Back guard again"]
        );
        println!("{}", failures[0]);
    }
    for (seed, path, expected) in [
        (
            "applied batch",
            applied_batch_after_rejection
                as fn(&[u8], Publish, Option<&'static str>) -> Result<(), &'static str>,
            "reconciling a rejected activation consumed the applied batch",
        ),
        (
            "batch cut",
            later_command_after_batch,
            "the later command lost its publication",
        ),
    ] {
        assert_eq!(path(&plan, RECEIPTS, None), Ok(()));
        assert_eq!(path(&plan, RECEIPTS, Some(seed)), Err(expected));
        println!("{seed}: {expected}");
    }
}

#[test]
fn dropping_a_settled_image_releases_the_publication_claim() {
    use exact_engine_images::Imaged;
    let plan = contract::compile(SOURCE).unwrap().encode();
    for publish in [RECEIPTS, WALK] {
        let engine = open(&plan, publish, "/");
        let mut wrapper = Imaged::new(engine, SESSION).unwrap();
        let frame = wrapper.take_revision().unwrap().unwrap();
        assert_eq!(wrapper.acknowledge_dialogs(image_stamp(&frame)), Ok(vec![]));
        let Imaged { mut engine, scene } = wrapper;
        drop(scene);
        let frame = engine.take_revision().unwrap().unwrap();
        assert_eq!(engine.acknowledge_dialogs(stamp(&frame)), Ok(vec![]));
    }
}

#[test]
fn a_foreign_image_input_leaves_back_for_its_owner() {
    use exact_engine_images::Imaged;
    let plan = contract::compile(SOURCE).unwrap().encode();
    for publish in [RECEIPTS, WALK] {
        let mut other = open(&plan, publish, "/");
        let foreign = other.open_companion_dialogs(SESSION).unwrap().unwrap();
        let mut engine = open(&plan, publish, "/");
        assert_eq!(press(&mut engine, "use-header"), Verdict::Accepted);
        assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
        let mut image = Imaged::new(engine, SESSION).unwrap();
        let frame = image.take_revision().unwrap().unwrap();
        assert_eq!(image.acknowledge_dialogs(image_stamp(&frame)), Ok(vec![]));
        assert_eq!(image.post(Event::Back), Verdict::Queued);
        assert_eq!(
            image.engine.run_image_input(Some(&foreign)),
            Verdict::StaleGeneration
        );
        assert_eq!(image.url(), "/next");
        assert_eq!(image.state(&["guarded".into()]).unwrap(), ["0"]);
        assert_eq!(image.engine.posted_len(), 1);
        assert_eq!(image.run(), Verdict::Accepted);
        assert_eq!(image.url(), "/next");
        assert_eq!(image.state(&["guarded".into()]).unwrap(), ["1"]);
        assert_eq!(
            image.engine.replay_event(Event::Back, None),
            Verdict::Accepted
        );
        assert_eq!(image.url(), "/next");
        assert_eq!(image.state(&["guarded".into()]).unwrap(), ["2"]);
    }
}
