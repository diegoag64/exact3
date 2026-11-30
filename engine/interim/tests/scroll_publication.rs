//! One hostless report through the image companion and the interim.
use exact_engine_api::*;
use exact_engine_images::Imaged;
use exact_engine_interim::{Interim, Links};
use exact_image_api::{ImageObservations, ImageSize};
use exact_scene_images as scene;
use std::{fmt::Write, time::Instant};

#[path = "scroll_publication/fixes.rs"]
mod fixes;

const SESSION: u64 = 83;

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

fn fixture(rows: usize, nested: bool) -> Imaged {
    fixture_with_lists(rows, nested, false, "Mark")
}

fn fixture_with_lists(rows: usize, nested: bool, second_list: bool, title: &str) -> Imaged {
    fixture_with_slots(rows, nested, second_list, title, 0)
}

fn fixture_with_slots(
    rows: usize,
    nested: bool,
    second_list: bool,
    title: &str,
    extra_slots: usize,
) -> Imaged {
    image_fixture(&list_source(
        rows,
        nested,
        second_list,
        title,
        extra_slots,
        false,
    ))
}

fn list_source(
    rows: usize,
    nested: bool,
    second_list: bool,
    title: &str,
    extra_slots: usize,
    reads_viewport: bool,
) -> String {
    let mut source = String::new();
    if reads_viewport {
        source.push_str("shape Viewport\n  height: number\n");
    }
    if nested {
        source.push_str("routes nav\n  tab home \"/\"\n  tab detail \"/detail\"\n");
    }
    writeln!(
        source,
        "component App\n  state count = {rows}\n  state draft = \"\""
    )
    .unwrap();
    source.push_str(
        "  state marked = false\n  action mark\n    marked = not marked\n  action abort\n    marked = not marked\n    count = count / (count - count)\n  state tick = 0\n  action add\n    count = count + 1\n  action edit(v: string)\n    draft = v\n  action beat\n    tick = tick + 1\n  task timer when draft != \"\" key=draft\n    after(10, beat)\n",
    );
    if reads_viewport {
        source.push_str("  resource viewport = exactViewport() as shape Viewport\n");
    }
    for slot in 0..extra_slots {
        writeln!(source, "  state padding{slot} = 0").unwrap();
    }
    source.push_str("  action hover(entered: bool)\n    if entered\n      tick = tick + 1\n");
    if nested {
        source.push_str("  action next\n    nav = select(nav, \"detail\")\n");
    }
    source.push_str("  view\n");
    let mut indent = "    ";
    if nested {
        source.push_str(
            "    main navigationBack=\"back\" navigationKey=`${top(nav).id}` width=\"100%\" height=240\n      row role=\"tablist\"\n        button role=\"tab\" aria-controls=\"panel-home\" aria-selected=(nav.tab == \"home\")\n          text \"Home\"\n        button role=\"tab\" aria-controls=\"panel-detail\" aria-selected=(nav.tab == \"detail\") press=next testId=\"next\"\n          text \"Detail\"\n      for tab in nav.tabs key=tab.name\n        column role=\"tabpanel\" id=`panel-${tab.name}` position=\"absolute\" inset=0\n          for visit in tab.stack key=visit.id\n            column navigationKey=`${visit.id}` position=\"absolute\" inset=0\n              header\n                h1 \"Header\"\n              if visit.name == \"detail\"\n",
        );
        indent = "                ";
    }
    let title = format!("    text \"{title}\"");
    for line in [
        "column",
        "  input input=edit hover=hover value=draft testId=\"field\" aria-label=\"Draft\"",
        "  button press=add testId=\"add\"",
        "    text \"Append\"",
        "  button press=mark testId=\"mark\" aria-pressed=marked -exact-hit-slop=\"env(safe-area-inset-top)\"",
        &title,
        "  button press=abort testId=\"abort\"",
        "    text \"Abort\"",
        "  text `${count}|${draft}|${tick}` font-size=\"1rem\"",
        #[cfg(exact_vectors)]
        "  svg width=16 height=16 viewBox=\"0 0 16 16\" aria-label=\"Icon\"",
        #[cfg(exact_vectors)]
        "    path d=\"M0 0 L16 16\"",
        "  list virtualized=true height=160 width=\"100%\" estimated-item-height=40 testId=\"list\"",
        "    for i in range(count) key=i",
        "      row height=40 align-items=\"start\" testId=`row-${i}`",
        "        image `https://image.example/${i}` width=24 alt=\"Row image\"",
        "        text `Row ${i}` font-weight=600",
    ] {
        writeln!(source, "{indent}{line}").unwrap();
    }
    if second_list {
        for line in [
            "  list virtualized=true height=160 width=\"100%\" estimated-item-height=40 testId=\"other\"",
            "    for i in range(count) key=i",
            "      text `Other ${i}` height=40",
        ] {
            writeln!(source, "{indent}{line}").unwrap();
        }
    }
    if reads_viewport {
        writeln!(source, "{indent}  text `${{viewport.height}}`").unwrap();
    }
    source
}

fn image_fixture(source: &str) -> Imaged {
    let plan = contract::compile(source).unwrap_or_else(|e| panic!("{e:?}"));
    let mut engine = image_engine(&plan.encode());
    engine.open("/").unwrap();
    Imaged::new(engine, SESSION).unwrap()
}

fn image_engine(bytes: &[u8]) -> Interim {
    let viewport = Viewport {
        width: 320.,
        height: 240.,
        font: 16.,
    };
    Interim::from_plan(bytes, SESSION, Box::new(Fixed), viewport, Links::ALL).unwrap()
}

fn node(engine: &mut Imaged, id: &str) -> Node {
    match engine.sync(Question::Find { test_id: id.into() }) {
        Ok(Answered::Node(Some(node))) => node,
        other => panic!("{id}: {other:?}"),
    }
}

fn send(engine: &mut Imaged, event: Event) -> Verdict {
    assert_eq!(engine.post(event), Verdict::Queued);
    engine.run()
}

fn publish<const STAMP: bool>(
    engine: &mut Imaged,
    access: Option<scene::Access>,
) -> Option<scene::Revision> {
    let revision = if STAMP {
        engine.scene.take_with_access(&mut engine.engine, access)
    } else {
        engine
            .scene
            .take_checked::<_, false>(&mut engine.engine, access)
    }
    .unwrap()?;
    let h = revision.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    Some(revision)
}

fn report<const STAMP: bool>(engine: &mut Imaged, node: Node, offset: f64) -> Verdict {
    let shown = engine.scene.producer.snapshot();
    let header = shown.header;
    let generation = shown.item(node).unwrap().node.generation;
    let target = exact_scene::Target::new(header.revision, node, generation);
    let resolved = if STAMP {
        engine
            .scene
            .scroll_target::<_, false>(&engine.engine, target)
    } else {
        engine
            .scene
            .scroll_target_checked::<_, false, false>(&engine.engine, target)
    }
    .unwrap();
    let value = offset.to_string().into_bytes();
    let record = exact_scene::Observation {
        session: SESSION,
        generation: header.generation,
        revision: header.revision,
        node,
        node_generation: generation,
        kind: exact_scene::Observed::Scroll as u32,
        phase: exact_scene::Phase::Changed as u32,
        value_count: value.len() as u32,
        ..Default::default()
    };
    engine.image_scroll(record, value, offset, resolved)
}

#[test]
fn scroll_reports_count_scene_and_layout_work() {
    counts::<false>(false).unwrap();
}

#[allow(unexpected_cfgs)]
mod slot_encodings {
    #[cfg(any(debug_assertions, exact_slot_tests))]
    include!("scroll_publication/slot_encodings.rs");
}

#[test]
fn mixed_turn_records_match_fresh_slot_snapshots_byte_for_byte() {
    for nested in [false, true] {
        for rows in [20, 200] {
            let app = tempfile::tempdir().unwrap();
            let source = app.path().join("app.contract");
            std::fs::write(&source, list_source(rows, nested, false, "Mark", 0, false)).unwrap();
            let (plan, map) = contract::compile_path_mapped(&source).unwrap();
            let plan = plan.encode();
            let table = map.development_table(&plan, app.path()).unwrap();
            let run = |_uncached: bool| {
                let mut engine = image_engine(&plan);
                engine.development_sites(&table).unwrap();
                #[cfg(any(debug_assertions, exact_slot_tests))]
                if _uncached {
                    engine.seed_uncached_slots();
                }
                engine.open("/").unwrap();
                let mut engine = Imaged::new(engine, SESSION).unwrap();
                let revisions = trace::<true>(&mut engine, nested);
                let turns = engine.turns(0);
                let details: Vec<_> = turns
                    .iter()
                    .map(|turn| {
                        let detail = engine
                            .detail(turn.index)
                            .expect("a mapped turn has details");
                        (
                            &detail.target,
                            &detail.handler,
                            &detail.old,
                            &detail.refusal,
                        )
                    })
                    .collect();
                assert!(details
                    .iter()
                    .any(|detail| detail.2 == &[Some("false".into())]));
                assert!(details.iter().any(|detail| detail.3.is_some()));
                serde_json::to_string(&(revisions, turns, details)).unwrap()
            };
            let record = run(false);
            println!("{rows} rows, nested {nested}: {record}");
            #[cfg(any(debug_assertions, exact_slot_tests))]
            assert_eq!(record, run(true), "{rows} rows, nested {nested}");
        }
    }
}

#[test]
fn two_scrollers_share_a_quiet_flush() {
    for rows in [20, 200] {
        quiet_flush(rows, false);
        #[cfg(debug_assertions)]
        quiet_flush(rows, true);
    }
}

fn quiet_flush(rows: usize, omit_advance: bool) {
    let mut engine = fixture_with_lists(rows, false, true, "Mark");
    assert!(publish::<true>(&mut engine, None).is_some());
    let list = node(&mut engine, "list");
    let other = node(&mut engine, "other");
    for scroller in [list, other] {
        assert_eq!(
            report::<true>(&mut engine, scroller, 201.),
            Verdict::Accepted
        );
        assert!(publish::<true>(&mut engine, None).is_some());
    }
    assert_eq!(report::<true>(&mut engine, list, 202.), Verdict::Accepted);
    assert!(publish::<true>(&mut engine, None).is_none());
    #[cfg(debug_assertions)]
    {
        scene_work(&engine);
        engine.scene.receipt_publishes.take();
        engine.scene.seed_skip_report_advance = omit_advance;
    }
    let _ = omit_advance;
    let started = Instant::now();
    assert_eq!(report::<true>(&mut engine, list, 203.), Verdict::Accepted);
    assert_eq!(report::<true>(&mut engine, other, 202.), Verdict::Accepted);
    assert!(publish::<true>(&mut engine, None).is_none());
    #[cfg(debug_assertions)]
    {
        let work = scene_work(&engine);
        let receipts = engine.scene.receipt_publishes.take();
        println!(
            "{rows} two reports (seed {omit_advance}) | {work:?} | {receipts} receipt publishes | {} µs",
            started.elapsed().as_micros()
        );
        assert_eq!((work, receipts), ([0; 4], usize::from(omit_advance)));
    }
    #[cfg(not(debug_assertions))]
    println!(
        "{rows} two reports | no revision | {} µs",
        started.elapsed().as_micros()
    );
}

#[cfg(debug_assertions)]
#[test]
#[ignore = "awaits a scroll admission stamp for the core host"]
fn a_text_only_list_admits_quiet_reports_without_a_walk() {
    let mut counts = vec![];
    for rows in [20, 200] {
        let source = format!(
            "component App\n  view\n    list virtualized=true height=160 width=\"100%\" estimated-item-height=40\n      for i in range({rows}) key=i\n        text `Row ${{i}}` height=40\n"
        );
        let plan = contract::compile(&source).unwrap();
        let mut engine = Interim::from_plan(
            &plan.encode(),
            SESSION,
            Box::new(Fixed),
            Viewport {
                width: 320.,
                height: 240.,
                font: 16.,
            },
            Links::ALL,
        )
        .unwrap();
        engine.open("/").unwrap();
        let list = engine.scrollable()[0];
        let mut host = exact_engine_host::Host::new(SESSION).unwrap();
        let work = std::cell::Cell::default();
        let facts = exact_scene::Facts {
            work: Some(&work),
            ..Default::default()
        };
        let take = |host: &mut exact_engine_host::Host, engine: &Interim| {
            if let Some(revision) = engine
                .image_read(|kernel, _, _| host.next(kernel, &facts))
                .unwrap()
                .unwrap()
            {
                assert_eq!(
                    host.acknowledge(Acknowledgement::new(SESSION, revision.header.revision, 1)),
                    Verdict::Accepted
                );
                revision.header.revision
            } else {
                0
            }
        };
        let mut revision = take(&mut host, &engine);
        let generation = engine
            .image_read(|kernel, _, _| kernel.node(list).unwrap().key.generation)
            .unwrap();
        for (i, value) in [b"201", b"202", b"203"].into_iter().enumerate() {
            let record = exact_scene::Observation {
                session: SESSION,
                generation: 1,
                revision,
                node: list,
                node_generation: generation,
                kind: exact_scene::Observed::Scroll as u32,
                phase: exact_scene::Phase::Changed as u32,
                value_count: 3,
                ..Default::default()
            };
            work.take();
            let start = Instant::now();
            let event = engine
                .image_read(|kernel, _, _| host.observed(record, value, kernel, &facts))
                .unwrap()
                .unwrap()
                .unwrap();
            let observed = work.take();
            assert_eq!(engine.post(event), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            let next = take(&mut host, &engine);
            if i == 0 {
                assert!(next > revision);
                revision = next;
            } else {
                assert_eq!(next, 0);
                println!(
                    "{rows} core quiet admission | {observed:?} | {} µs including turn and publication",
                    start.elapsed().as_micros()
                );
                counts.push(observed);
            }
        }
    }
    assert_eq!(counts, [[0; 3]; 4]);
}

#[cfg(debug_assertions)]
#[test]
fn quiet_scrolls_do_not_read_the_scene() {
    counts::<true>(true).unwrap();
}

#[test]
fn a_quiet_image_only_list_does_not_need_a_paragraph() {
    for rows in [20, 200] {
        paragraph_free_report::<true>(rows);
        paragraph_free_report::<false>(rows);
    }
}

fn paragraph_free_report<const STAMP: bool>(rows: usize) {
    let source = format!(
        "component App\n  view\n    list virtualized=true height=160 width=\"100%\" estimated-item-height=40 testId=\"list\"\n      for i in range({rows}) key=i\n        image `https://image.example/${{i}}` width=24 height=40\n"
    );
    let (mut engine, list) = certify(image_fixture(&source));
    assert!(engine
        .scene
        .producer
        .snapshot()
        .tables()
        .sides
        .texts
        .is_empty());
    #[cfg(debug_assertions)]
    scene_work(&engine);
    let start = Instant::now();
    assert_eq!(report::<STAMP>(&mut engine, list, 203.), Verdict::Accepted);
    assert!(publish::<STAMP>(&mut engine, None).is_none());
    println!(
        "{rows} image-only report, stamp {STAMP} | {} µs",
        start.elapsed().as_micros()
    );
    #[cfg(debug_assertions)]
    {
        let work = scene_work(&engine);
        println!("{rows} image-only report, stamp {STAMP} | {work:?}");
        if STAMP {
            assert_eq!(work, [0; 4]);
        } else {
            assert!(work[0] > 0 && work[1] > 0);
            assert_eq!(work[3], 1);
        }
    }
    assert_eq!(
        engine.scene.producer.snapshot().tables(),
        cold_tables(&engine, None)
    );
}

#[cfg(debug_assertions)]
#[test]
fn an_aborted_non_scroll_turn_breaks_the_quiet_report_suffix() {
    for rows in [20, 200] {
        for omit in [false, true] {
            let (mut engine, list) = certify(fixture(rows, false));
            let abort = node(&mut engine, "abort");
            assert_eq!(
                send(&mut engine, Event::Press { node: abort }),
                Verdict::CommitRefused
            );
            if omit {
                engine.scene.seed_omit = Some(exact_engine_images::StampMember::Turn);
            }
            scene_work(&engine);
            assert_eq!(report::<true>(&mut engine, list, 203.), Verdict::Accepted);
            assert!(publish::<true>(&mut engine, None).is_none());
            let counts = scene_work(&engine);
            assert_eq!(counts[3], usize::from(!omit));
            eprintln!("{rows} report after a real aborted turn (seed {omit}) | {counts:?}");
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn certification_belongs_to_the_first_report_after_publication() {
    for nested in [false, true] {
        for rows in [20, 200] {
            for step in ["press", "field", "timer", "resize"] {
                let baseline = certification_work::<false>(rows, nested, step, false);
                assert_eq!(
                    certification_work::<true>(rows, nested, step, false),
                    baseline,
                    "{step} and first report for {nested} {rows}"
                );
                if step == "press" {
                    let eager = certification_work::<true>(rows, nested, step, true);
                    assert_eq!(eager[0][0], baseline[0][0] + baseline[1][0]);
                    assert_eq!(eager[0][3], 1, "the eager seed clones the displayed tables");
                }
            }
        }
    }
}

#[cfg(debug_assertions)]
fn scene_work(engine: &Imaged) -> [usize; 4] {
    let [visits, records, text] = engine.scene.work.take();
    [visits, records, text, engine.scene.table_clones.take()]
}

#[cfg(debug_assertions)]
fn certification_work<const STAMP: bool>(
    rows: usize,
    nested: bool,
    step: &str,
    eager: bool,
) -> [[usize; 4]; 2] {
    let mut engine = fixture(rows, nested);
    if nested {
        let next = node(&mut engine, "next");
        assert_eq!(
            send(&mut engine, Event::Press { node: next }),
            Verdict::Accepted
        );
    }
    let access = Some(scene::access::read as scene::Access);
    assert!(publish::<STAMP>(&mut engine, access).is_some());
    let list = node(&mut engine, "list");
    assert_eq!(report::<STAMP>(&mut engine, list, 201.), Verdict::Accepted);
    assert!(publish::<STAMP>(&mut engine, access).is_some());
    let mark = node(&mut engine, "mark");
    let field = node(&mut engine, "field");
    let edit = Event::Text {
        node: field,
        text: "draft".into(),
    };
    if step == "timer" {
        assert_eq!(send(&mut engine, edit.clone()), Verdict::Accepted);
        assert!(publish::<STAMP>(&mut engine, access).is_some());
    }
    scene_work(&engine);
    let start = Instant::now();
    let verdict = match step {
        "press" => send(&mut engine, Event::Press { node: mark }),
        "field" => send(&mut engine, edit),
        "timer" => send(&mut engine, Event::Clock { by_ms: Some(10.) }),
        "resize" => engine.resize(Viewport {
            width: 360.,
            height: 240.,
            font: 16.,
        }),
        _ => unreachable!("ordinary inputs in the count table"),
    };
    assert_eq!(verdict, Verdict::Accepted);
    assert!(publish::<STAMP>(&mut engine, access).is_some());
    if eager {
        let shown = engine.scene.producer.snapshot();
        let target = exact_scene::Target::new(
            shown.header.revision,
            list,
            shown.item(list).unwrap().node.generation,
        );
        assert!(engine
            .scene
            .scroll_target::<_, false>(&engine.engine, target)
            .unwrap());
    }
    let ordinary = scene_work(&engine);
    println!(
        "{nested} {rows} {step} stamp {STAMP} seed {eager} | {ordinary:?} | {} µs",
        start.elapsed().as_micros()
    );
    let start = Instant::now();
    assert_eq!(report::<STAMP>(&mut engine, list, 202.), Verdict::Accepted);
    assert!(publish::<STAMP>(&mut engine, access).is_none());
    let first = scene_work(&engine);
    println!(
        "{nested} {rows} first after {step} stamp {STAMP} seed {eager} | {first:?} | {} µs",
        start.elapsed().as_micros()
    );
    [ordinary, first]
}

#[cfg(debug_assertions)]
#[test]
fn the_full_walk_seed_exceeds_the_quiet_budget() {
    let failure = counts::<false>(true).unwrap_err();
    assert!(failure.contains("false 20 inside:"), "{failure}");
    assert_eq!(failure.matches("scene work").count(), 8, "{failure}");
    eprintln!("full walk refused: {failure}");
}

fn counts<const STAMP: bool>(quiet: bool) -> Result<(), String> {
    println!(
        "shape data report | visits records text reads table clones | layouts root probes computes slot JSON native preparations | revision | µs"
    );
    let mut refusals = Vec::new();
    for nested in [false, true] {
        for rows in [20, 200] {
            let mut engine = fixture(rows, nested);
            if nested {
                let next = node(&mut engine, "next");
                assert_eq!(
                    send(&mut engine, Event::Press { node: next }),
                    Verdict::Accepted
                );
            }
            assert!(publish::<STAMP>(&mut engine, None).is_some());
            let list = node(&mut engine, "list");
            assert_eq!(report::<STAMP>(&mut engine, list, 201.), Verdict::Accepted);
            assert!(publish::<STAMP>(&mut engine, None).is_some());
            let sources = |engine: &Imaged| {
                let shown = engine.scene.producer.snapshot();
                shown
                    .tables()
                    .items
                    .iter()
                    .filter_map(|item| {
                        shown
                            .row::<scene::ImageSource>(item.node.node)
                            .map(|(_, source)| source.clone())
                    })
                    .collect::<std::collections::BTreeSet<_>>()
            };
            let mut mounted = sources(&engine);
            for (case, offset, revised) in [
                ("inside", 202., false),
                ("step", 241., true),
                ("same", 241., false),
            ] {
                if STAMP && case != "step" {
                    assert_eq!(
                        report::<STAMP>(
                            &mut engine,
                            list,
                            if case == "inside" {
                                offset - 1.
                            } else {
                                offset
                            }
                        ),
                        Verdict::Accepted
                    );
                    assert!(publish::<STAMP>(&mut engine, None).is_none());
                }
                #[cfg(debug_assertions)]
                {
                    scene_work(&engine);
                    engine.take_scroll_work();
                }
                let start = Instant::now();
                assert_eq!(
                    report::<STAMP>(&mut engine, list, offset),
                    Verdict::Accepted
                );
                let answer = publish::<STAMP>(&mut engine, None).is_some();
                let elapsed = start.elapsed().as_micros();
                #[cfg(debug_assertions)]
                let (scene_work, layout) = (scene_work(&engine), engine.take_scroll_work());
                #[cfg(debug_assertions)]
                println!(
                    "{nested} {rows} {case} | {:?} | {:?} | {answer} | {elapsed}",
                    scene_work, layout
                );
                #[cfg(not(debug_assertions))]
                println!("{nested} {rows} {case} | {answer} | {elapsed}");
                if answer != revised {
                    refusals.push(format!(
                        "{nested} {rows} {case}: expected revision {revised}"
                    ));
                }
                let next = sources(&engine);
                if case == "step" {
                    assert_eq!(next.difference(&mounted).count(), 1);
                    assert_eq!(mounted.difference(&next).count(), 1);
                } else {
                    assert_eq!(mounted, next);
                }
                mounted = next;
                #[cfg(debug_assertions)]
                if quiet
                    && case != "step"
                    && (scene_work != [0; 4] || layout[1] > 3 || layout[2..5] != [0; 3])
                {
                    refusals.push(format!("{nested} {rows} {case}: {scene_work:?} scene work, {layout:?} layout and slot work"));
                }
            }
        }
    }
    let _ = quiet;
    if refusals.is_empty() {
        Ok(())
    } else {
        Err(refusals.join("\n"))
    }
}

fn trace<const STAMP: bool>(
    engine: &mut Imaged,
    nested: bool,
) -> Vec<(&'static str, Option<Vec<u8>>)> {
    let mut trace = Vec::new();
    let mut access = None;
    let collect = |trace: &mut Vec<_>, engine: &mut Imaged, step, access, changes| {
        let revision = publish::<STAMP>(engine, access);
        if let Some(changes) = changes {
            assert_eq!(revision.is_some(), changes, "{step}");
        }
        trace.push((
            step,
            revision.map(|revision| serde_json::to_vec(&revision).unwrap()),
        ));
    };
    collect(&mut trace, engine, "open", access, Some(true));
    if nested {
        let next = node(engine, "next");
        assert_eq!(send(engine, Event::Press { node: next }), Verdict::Accepted);
        collect(&mut trace, engine, "navigate", access, Some(true));
    }
    let list = node(engine, "list");
    assert_eq!(report::<STAMP>(engine, list, 1.), Verdict::Accepted);
    collect(&mut trace, engine, "warm", access, Some(true));
    for step in [
        "refusal",
        "abort",
        "press",
        "field",
        "image",
        "timer",
        "append",
        "resize",
        "font",
        "access on",
        "access off",
    ] {
        match step {
            "refusal" => {
                assert_eq!(
                    engine.resize(Viewport {
                        width: 0.,
                        height: 240.,
                        font: 16.
                    }),
                    Verdict::AppRefused
                );
                let mark = node(engine, "mark");
                assert_eq!(
                    send(
                        engine,
                        Event::Scroll {
                            node: mark,
                            motion: ScrollMotion::Offset(0.),
                            position: None,
                        }
                    ),
                    Verdict::AppRefused
                );
            }
            "abort" => {
                let node = node(engine, "abort");
                assert_eq!(send(engine, Event::Press { node }), Verdict::CommitRefused);
            }
            "press" | "append" => {
                let id = node(engine, if step == "press" { "mark" } else { "add" });
                assert_eq!(send(engine, Event::Press { node: id }), Verdict::Accepted);
            }
            "field" => {
                let node = node(engine, "field");
                assert_eq!(
                    send(
                        engine,
                        Event::Text {
                            node,
                            text: "Draft".into()
                        }
                    ),
                    Verdict::Accepted
                );
            }
            "image" => {
                let shown = engine.scene.producer.snapshot();
                let source = shown
                    .tables()
                    .items
                    .iter()
                    .find_map(|item| {
                        shown
                            .row::<scene::ImageSource>(item.node.node)
                            .map(|(_, source)| (item.node, source.clone()))
                    })
                    .unwrap();
                let size = ImageSize {
                    session: SESSION,
                    revision: shown.header.revision,
                    node: source.0.node,
                    generation: source.0.generation,
                    source: source.1,
                    width: 40.,
                    height: 30.,
                };
                assert_eq!(engine.image_sizes(&[size]), Verdict::Accepted);
            }
            "timer" => assert_eq!(
                send(engine, Event::Clock { by_ms: Some(10.) }),
                Verdict::Accepted
            ),
            "resize" | "font" => assert_eq!(
                engine.resize(Viewport {
                    width: 360.,
                    height: 240.,
                    font: if step == "font" { 22. } else { 16. },
                }),
                Verdict::Accepted
            ),
            "access on" => access = Some(scene::access::read as scene::Access),
            "access off" => access = None,
            _ => unreachable!(),
        }
        let changed = match step {
            "refusal" | "abort" => Some(false),
            "access on" | "access off" | "press" => None,
            _ => Some(true),
        };
        collect(&mut trace, engine, step, access, changed);
        let verdict = report::<STAMP>(engine, list, 2.);
        if matches!(step, "access on" | "access off") {
            trace.push((
                "scroll admission",
                Some(serde_json::to_vec(&verdict).unwrap()),
            ));
        } else {
            assert_eq!(verdict, Verdict::Accepted, "{step}");
        }
        collect(
            &mut trace,
            engine,
            "interleaved scroll",
            access,
            Some(false),
        );
    }
    let (position, revision) = fixes::natural_size_scroll::<STAMP, false>();
    trace.push((
        "relative scroll after natural size",
        Some(serde_json::to_vec(&position).unwrap()),
    ));
    trace.push(("natural size and scroll revision", Some(revision)));
    trace
}

#[test]
fn mixed_turns_publish_the_same_revision_bytes_with_and_without_a_stamp() {
    for nested in [false, true] {
        for rows in [20, 200] {
            let fast = trace::<true>(&mut fixture(rows, nested), nested);
            let full = trace::<false>(&mut fixture(rows, nested), nested);
            assert_eq!(fast.len(), full.len());
            for (a, b) in fast.into_iter().zip(full) {
                assert_eq!(a, b, "{rows} rows, nested {nested}");
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProjectionChange {
    Label,
    Insets,
    Router,
    #[cfg(exact_native)]
    Field,
    #[cfg(exact_native)]
    Hover,
}

#[cfg(debug_assertions)]
impl ProjectionChange {
    fn member(self) -> exact_engine_images::StampMember {
        use exact_engine_images::StampMember;
        match self {
            Self::Label => StampMember::Epoch,
            Self::Insets => StampMember::Environment,
            Self::Router => StampMember::Router,
            #[cfg(exact_native)]
            Self::Field => StampMember::Field,
            #[cfg(exact_native)]
            Self::Hover => StampMember::Hover,
        }
    }
}

#[test]
fn an_independent_projection_change_invalidates_the_certificate() {
    let cases = [
        ProjectionChange::Label,
        ProjectionChange::Insets,
        ProjectionChange::Router,
        #[cfg(exact_native)]
        ProjectionChange::Field,
        #[cfg(exact_native)]
        ProjectionChange::Hover,
    ];
    for case in cases {
        let baseline = projection_change::<false>(case, None);
        let verdict = if case == ProjectionChange::Router {
            Verdict::Accepted
        } else {
            Verdict::Dropped
        };
        assert_eq!(baseline.0, verdict, "{case:?}");
        let publishes = case == ProjectionChange::Label
            || case == ProjectionChange::Router && cfg!(exact_native);
        if publishes {
            assert!(baseline.1.is_some(), "{case:?} publishes a change");
        } else if case == ProjectionChange::Router {
            assert!(
                baseline.1.is_none(),
                "the core scene keeps both tab entries"
            );
        }
        assert_eq!(projection_change::<true>(case, None), baseline, "{case:?}");
        #[cfg(debug_assertions)]
        for omitted in cases {
            let seeded = projection_change::<true>(case, Some(omitted));
            if omitted != case {
                assert_eq!(seeded, baseline, "{case:?}, omitted {omitted:?}");
                continue;
            }
            assert_eq!(seeded.0, Verdict::Accepted, "{case:?}");
            if publishes {
                assert!(seeded.1.is_none(), "the seed suppresses {case:?}");
                eprintln!("{case:?}: omitting its comparison suppresses the revision");
            } else if case != ProjectionChange::Router {
                eprintln!("{case:?}: omitting its comparison admits the stale target");
            }
        }
    }
}

fn projection_change<const STAMP: bool>(
    case: ProjectionChange,
    omit: Option<ProjectionChange>,
) -> (Verdict, Option<Vec<u8>>) {
    if case == ProjectionChange::Router {
        return router_projection_change::<STAMP>(omit);
    }
    let mut engine = fixture(20, false);
    let list = node(&mut engine, "list");
    let mark = node(&mut engine, "mark");
    assert!(publish::<STAMP>(&mut engine, None).is_some());
    assert_eq!(report::<STAMP>(&mut engine, list, 201.), Verdict::Accepted);
    assert!(publish::<STAMP>(&mut engine, None).is_some());
    assert_eq!(report::<STAMP>(&mut engine, list, 202.), Verdict::Accepted);
    assert!(publish::<STAMP>(&mut engine, None).is_none());

    #[cfg(debug_assertions)]
    {
        engine.scene.seed_omit = omit.map(ProjectionChange::member);
    }
    let _ = omit;
    match case {
        ProjectionChange::Label | ProjectionChange::Insets => {
            let cause = Cause::Event(Event::Scroll {
                node: list,
                motion: ScrollMotion::Offset(202.),
                position: None,
            });
            assert_eq!(
                engine.image_turn(cause, |kernel| {
                    let before = kernel.layout_stamp();
                    let serial = kernel.publication_serial();
                    if matches!(case, ProjectionChange::Label) {
                        kernel
                            .apply(
                                kernel.roots()[0],
                                123,
                                &[exact_kernel::Op::SetProp {
                                    id: mark,
                                    prop: exact_kernel::PropId::AccessibilityLabel,
                                    value: exact_kernel::PropValue::Str("Changed".into()),
                                }],
                            )
                            .unwrap();
                    } else {
                        let env = kernel.env().with_insets(13., 0., 0., 0.);
                        kernel.set_env(env).unwrap();
                    }
                    let (incarnation, epoch, pass) = kernel.layout_stamp();
                    assert_eq!(
                        (incarnation, pass, kernel.publication_serial()),
                        (before.0, before.2, serial)
                    );
                    assert_eq!(
                        epoch,
                        before.1 + u64::from(matches!(case, ProjectionChange::Label))
                    );
                    Verdict::Accepted
                }),
                Verdict::Accepted
            );
        }
        #[cfg(exact_native)]
        ProjectionChange::Field => engine.install_field_policy(),
        #[cfg(exact_native)]
        ProjectionChange::Hover => engine.install_hover_receiver(),
        ProjectionChange::Router => unreachable!("router changes in a scroll edge action"),
    }
    let verdict = report::<STAMP>(&mut engine, list, 203.);
    let revision =
        publish::<STAMP>(&mut engine, None).map(|revision| serde_json::to_vec(&revision).unwrap());
    (verdict, revision)
}

fn router_projection_change<const STAMP: bool>(
    omit: Option<ProjectionChange>,
) -> (Verdict, Option<Vec<u8>>) {
    let mut engine = image_fixture(
        r#"routes nav
  tab home "/"
  tab detail "/detail"

component App
  action visit
    nav = select(nav, "detail")
  view
    list virtualized=true width=320 height=161 estimated-item-height=40 reach-margin="0px" reachend=visit testId="list"
      for i in range(20) key=i
        text `Row ${i}` height=40
"#,
    );
    assert!(publish::<STAMP>(&mut engine, None).is_some());
    let list = node(&mut engine, "list");
    assert_eq!(report::<STAMP>(&mut engine, list, 597.), Verdict::Accepted);
    publish::<STAMP>(&mut engine, None);
    assert_eq!(report::<STAMP>(&mut engine, list, 598.), Verdict::Accepted);
    assert!(publish::<STAMP>(&mut engine, None).is_none());
    let stamp = |engine: &Imaged| {
        engine
            .image_read(|kernel, _, _| (kernel.layout_stamp(), kernel.publication_serial()))
            .unwrap()
    };
    let before = stamp(&engine);
    let verdict = report::<STAMP>(&mut engine, list, 600.);
    assert_eq!(engine.url(), "/detail");
    assert_eq!(
        stamp(&engine),
        before,
        "the route changes without a kernel write or layout"
    );
    #[cfg(debug_assertions)]
    {
        engine.scene.seed_omit = omit.map(ProjectionChange::member);
    }
    let _ = omit;
    let revision = publish::<STAMP>(&mut engine, None).map(|revision| {
        assert!(engine
            .scene
            .producer
            .snapshot()
            .entries()
            .iter()
            .any(|(_, url)| url == "/detail"));
        serde_json::to_vec(&revision).unwrap()
    });
    (verdict, revision)
}

#[cfg(exact_native)]
#[test]
fn staged_viewport_dimensions_and_font_are_checked_before_layout() {
    for viewport in [
        Viewport {
            width: 360.,
            height: 240.,
            font: 16.,
        },
        Viewport {
            width: 320.,
            height: 240.,
            font: 22.,
        },
    ] {
        let expected = staged_viewport::<false>(viewport, false);
        assert_eq!(staged_viewport::<true>(viewport, false), expected);
        #[cfg(debug_assertions)]
        assert_eq!(staged_viewport::<true>(viewport, true), expected);
    }
}

#[cfg(exact_native)]
fn staged_viewport<const STAMP: bool>(viewport: Viewport, omit: bool) -> Vec<u8> {
    let (mut engine, list) = certified_list();
    let proof = |engine: &Imaged| {
        engine
            .image_read(|kernel, _, _| {
                (
                    kernel.layout_stamp(),
                    kernel.publication_serial(),
                    kernel.env(),
                )
            })
            .unwrap()
    };
    let before = proof(&engine);
    assert_eq!(
        engine
            .engine
            .resize_with_insets(viewport, SafeAreaInsets::default()),
        Verdict::Accepted
    );
    assert_eq!(
        proof(&engine),
        before,
        "the desired viewport changes before kernel layout"
    );
    #[cfg(debug_assertions)]
    {
        use exact_engine_images::StampMember;
        scene_work(&engine);
        engine.scene.seed_omit = omit.then_some(if viewport.width != 320. {
            StampMember::Viewport
        } else {
            StampMember::Font
        });
    }
    let _ = omit;
    assert_eq!(report::<STAMP>(&mut engine, list, 203.), Verdict::Accepted);
    #[cfg(debug_assertions)]
    {
        let work = scene_work(&engine);
        assert_eq!(work[3], usize::from(!omit));
        eprintln!("staged {viewport:?} (seed {omit}) | {work:?}");
    }
    let revision = publish::<STAMP>(&mut engine, None).expect("layout publishes the new viewport");
    serde_json::to_vec(&revision).unwrap()
}

#[test]
fn a_refused_revision_forces_a_whole_snapshot() {
    let mut engine = fixture(20, false);
    assert_eq!(
        engine.scene.refuse(Acknowledgement::new(SESSION + 1, 1, 1)),
        Verdict::WrongSession,
    );
    assert_eq!(
        engine.scene.refuse(Acknowledgement::new(SESSION, 1, 2)),
        Verdict::StaleGeneration,
    );
    assert_eq!(
        engine.scene.refuse(Acknowledgement::new(SESSION, 1, 1)),
        Verdict::OutOfOrder,
    );
    let first = engine.take_revision().unwrap().unwrap();
    let h = first.header;
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(
        engine.scene.refuse(Acknowledgement::new(
            h.session + 1,
            h.revision,
            h.generation
        )),
        Verdict::WrongSession,
    );
    assert_eq!(
        engine.scene.refuse(Acknowledgement::new(
            h.session,
            h.revision,
            h.generation + 1
        )),
        Verdict::StaleGeneration,
    );
    assert_eq!(
        engine.scene.refuse(Acknowledgement::new(
            h.session,
            h.revision + 1,
            h.generation
        )),
        Verdict::OutOfOrder,
    );
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(
        engine
            .scene
            .refuse(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted,
    );
    let second = publish::<true>(&mut engine, None).unwrap();
    assert_eq!((second.header.base, second.header.whole), (0, 1));
    assert_eq!(second.nodes, first.nodes);
}

fn certified_list() -> (Imaged, Node) {
    certify(fixture(20, false))
}

fn certify(mut engine: Imaged) -> (Imaged, Node) {
    assert!(publish::<true>(&mut engine, None).is_some());
    let list = node(&mut engine, "list");
    assert_eq!(report::<true>(&mut engine, list, 201.), Verdict::Accepted);
    assert!(publish::<true>(&mut engine, None).is_some());
    assert_eq!(report::<true>(&mut engine, list, 202.), Verdict::Accepted);
    assert!(publish::<true>(&mut engine, None).is_none());
    (engine, list)
}

#[test]
fn a_replaced_engine_does_not_inherit_a_scene_certificate() {
    for (stamped, omit) in [
        (false, false),
        (true, false),
        (true, cfg!(debug_assertions)),
    ] {
        let (mut held, list) = certified_list();
        let (replacement, other_list) = certify(fixture_with_lists(20, false, false, "More"));
        assert_eq!(list, other_list);
        let stamp = |engine: &Interim| {
            engine
                .image_read(|kernel, _, _| (kernel.layout_stamp(), kernel.publication_serial()))
                .unwrap()
        };
        assert_eq!(stamp(&held.engine), stamp(&replacement.engine));
        held.engine = replacement.engine;
        #[cfg(debug_assertions)]
        if omit {
            held.scene.seed_omit = Some(exact_engine_images::StampMember::KernelOwner);
        }
        let verdict = if stamped {
            report::<true>(&mut held, list, 203.)
        } else {
            report::<false>(&mut held, list, 203.)
        };
        let expected = if omit {
            Verdict::Accepted
        } else {
            Verdict::Dropped
        };
        assert_eq!(verdict, expected, "stamp enabled: {stamped}, seed: {omit}");
    }
}

#[test]
fn a_replaced_producer_owes_its_first_whole_revision() {
    for in_flight in [false, true] {
        let (mut engine, list) = certified_list();
        if in_flight {
            assert_eq!(report::<true>(&mut engine, list, 241.), Verdict::Accepted);
            assert!(engine.scene.take(&mut engine.engine).unwrap().is_some());
        }
        engine.scene.producer = scene::Producer::new(SESSION, 1).unwrap().into();
        let whole = publish::<true>(&mut engine, None).expect("the new producer owes a revision");
        assert_eq!(
            (whole.header.revision, whole.header.base, whole.header.whole),
            (1, 0, 1)
        );
    }
    #[cfg(debug_assertions)]
    {
        let (mut engine, _) = certified_list();
        engine.scene.producer = scene::Producer::new(SESSION, 1).unwrap().into();
        engine.scene.seed_omit = Some(exact_engine_images::StampMember::Producer);
        assert!(
            publish::<true>(&mut engine, None).is_none(),
            "the seed strands the new producer"
        );
    }
}

#[test]
fn a_duplicate_acknowledgement_does_not_strand_a_refused_revision() {
    let mut engine = fixture(20, false);
    let first = publish::<false>(&mut engine, None).unwrap().header;
    let list = node(&mut engine, "list");
    assert_eq!(report::<false>(&mut engine, list, 201.), Verdict::Accepted);
    let second = engine
        .scene
        .take_checked::<_, false>(&mut engine.engine, None)
        .unwrap()
        .unwrap()
        .header;
    assert_eq!((first.revision, second.revision), (1, 2));
    assert_eq!(
        engine
            .scene
            .acknowledge(Acknowledgement::new(SESSION, first.revision, 1)),
        Verdict::Accepted
    );
    assert_eq!(
        engine
            .scene
            .refuse(Acknowledgement::new(SESSION, second.revision, 1)),
        Verdict::Accepted
    );
    let retry = publish::<false>(&mut engine, None).unwrap().header;
    assert_eq!((retry.base, retry.whole), (0, 1));
}

#[test]
fn accessibility_alone_publishes_an_authored_state_row() {
    for rows in [20, 200] {
        changed_reader(rows, false);
        #[cfg(debug_assertions)]
        changed_reader(rows, true);
    }
}

fn changed_reader(rows: usize, omit: bool) {
    let (mut engine, _) = certify(fixture(rows, false));
    let mark = node(&mut engine, "mark");
    assert_eq!(
        send(&mut engine, Event::Press { node: mark }),
        Verdict::Accepted
    );
    assert!(publish::<false>(&mut engine, None).is_none());
    assert!(engine
        .scene
        .producer
        .snapshot()
        .row::<scene::Authored>(mark)
        .is_none());
    if !omit {
        let refuse: scene::Access = |_, _| Err("reader refused the authored row".into());
        let before = engine.scene.producer.snapshot().header;
        for _ in 0..2 {
            let error = engine
                .scene
                .take_checked::<_, false>(&mut engine.engine, Some(refuse))
                .unwrap_err();
            assert_eq!(error, "reader refused the authored row");
            assert_eq!(engine.scene.producer.snapshot().header, before);
            assert!(engine
                .scene
                .producer
                .snapshot()
                .row::<scene::Authored>(mark)
                .is_none());
        }
    }
    #[cfg(debug_assertions)]
    let nodes = {
        if omit {
            engine.scene.seed_omit = Some(exact_engine_images::StampMember::Access);
        }
        scene_work(&engine);
        engine.scene.receipt_publishes.take();
        engine.scene.producer.snapshot().tables().items.len()
    };
    let start = Instant::now();
    let revision = publish::<false>(&mut engine, Some(scene::access::read));
    println!(
        "{rows} rows, omit reader change {omit} | {} µs",
        start.elapsed().as_micros()
    );
    #[cfg(debug_assertions)]
    {
        let work = scene_work(&engine);
        println!("reader change work | {work:?}");
        assert_eq!(engine.scene.receipt_publishes.take(), 1);
        let records = if omit { 0 } else { nodes };
        assert_eq!((work[0], work[1], work[3]), (records, records, 0));
        assert!(work[2] <= 32 * nodes);
    }
    if omit {
        assert!(revision.is_none());
        assert!(engine
            .scene
            .producer
            .snapshot()
            .row::<scene::Authored>(mark)
            .is_none());
        return;
    }
    let revision = revision.expect("the new reader owes an authored state row");
    assert_eq!(revision.header.whole, 0);
    let shown = engine
        .scene
        .producer
        .snapshot()
        .row::<scene::Authored>(mark);
    let (state, _) = shown.unwrap();
    assert_ne!(state.state & scene::state::PRESSED, 0);
    assert_eq!(
        engine.scene.producer.snapshot().tables(),
        cold_tables(&engine, Some(scene::access::read))
    );
    assert!(publish::<false>(&mut engine, None).is_some());
    assert_eq!(
        engine.scene.producer.snapshot().tables(),
        cold_tables(&engine, None)
    );
}

fn cold_tables(engine: &Imaged, access: Option<scene::Access>) -> scene::Tables {
    engine
        .image_read(|kernel, _, _| {
            scene::walk(
                kernel,
                &scene::Facts {
                    access,
                    #[cfg(exact_vectors)]
                    vector_site: Some(&|id| engine.vector_site(id)),
                    ..Default::default()
                },
            )
        })
        .unwrap()
        .unwrap()
}

#[test]
fn a_requested_reader_cannot_certify_an_older_projection() {
    let (mut engine, list) = certified_list();
    let mark = node(&mut engine, "mark");
    assert_eq!(
        send(&mut engine, Event::Press { node: mark }),
        Verdict::Accepted
    );
    assert!(publish::<true>(&mut engine, None).is_none());
    let access = Some(scene::access::read as scene::Access);
    assert!(publish::<true>(&mut engine, access).is_some());
    assert_eq!(report::<true>(&mut engine, list, 203.), Verdict::Accepted);
    assert_eq!(report::<true>(&mut engine, list, 204.), Verdict::Accepted);
}

#[cfg(debug_assertions)]
#[test]
fn switching_readers_reaches_the_receipt_publisher() {
    for omit in [false, true] {
        let (mut engine, _) = certified_list();
        engine.scene.receipt_publishes.take();
        if omit {
            engine.scene.seed_omit = Some(exact_engine_images::StampMember::Access);
        }
        publish::<true>(&mut engine, Some(scene::access::read));
        assert_eq!(engine.scene.receipt_publishes.take(), usize::from(!omit));
    }
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
fn quiet_reports_keep_selected_readers_without_a_walk() {
    for rows in [20, 200] {
        for access in [None, Some(scene::access::read as scene::Access)] {
            for (field, hover) in [(true, false), (false, true), (true, true)] {
                let mut engine = fixture(rows, true);
                if field {
                    engine.install_field_policy();
                }
                if hover {
                    engine.install_hover_receiver();
                }
                let next = node(&mut engine, "next");
                assert_eq!(
                    send(&mut engine, Event::Press { node: next }),
                    Verdict::Accepted
                );
                assert!(publish::<true>(&mut engine, access).is_some());
                let list = node(&mut engine, "list");
                assert_eq!(report::<true>(&mut engine, list, 1.), Verdict::Accepted);
                assert!(publish::<true>(&mut engine, access).is_some());
                assert_eq!(report::<true>(&mut engine, list, 2.), Verdict::Accepted);
                assert!(publish::<true>(&mut engine, access).is_none());
                engine.scene.work.take();
                engine.take_slot_work();
                assert_eq!(report::<true>(&mut engine, list, 3.), Verdict::Accepted);
                assert!(publish::<true>(&mut engine, access).is_none());
                assert_eq!(engine.scene.work.take(), [0; 3]);
                assert_eq!(engine.take_slot_work(), [0; 2]);
            }
        }
    }
}
