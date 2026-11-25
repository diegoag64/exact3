use exact_engine_api::*;
use exact_engine_interim::{CapturedInputs, Interim, Links, DEFAULT_VIEWPORT, RECEIPTS, WALK};
use exact_scene::Snapshot;

const APP: &str = r#"
routes nav
  home "/"
  detail "/detail"

component App
  state calls = 0
  state disabled = false
  state divisor = 1
  action pushDetail
    nav = push(nav, path("detail"))
  action guard(by: number)
    calls = calls + 1
    divisor = by
  action disable
    disabled = true
  view
    column navigationBack="guard"
      for visit in stack(nav) key=visit.id
        column navigationKey=`${visit.id}`
          if visit.name == "home"
            button "Detail" press=pushDetail testId="push"
          else
            button "Guard" id="guard" press=guard(1) disabled=disabled
            button "Disable" press=disable testId="disable"
      for i in range(1 / divisor) key=i
        text "Valid"
"#;

struct Fixed;

impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}

fn run(engine: &mut impl Engine, event: Event) -> Verdict {
    assert_eq!(engine.post(event), Verdict::Queued);
    engine.run()
}

fn press(engine: &mut impl Engine, test_id: &str) -> Verdict {
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: test_id.into(),
    }) else {
        panic!("missing {test_id}");
    };
    run(engine, Event::Press { node })
}

fn stamp(revision: &Revision) -> Acknowledgement {
    let h = revision.header;
    Acknowledgement::new(h.session, h.revision, h.generation)
}

fn show(engine: &mut Interim, snapshot: &mut Snapshot) {
    let revision = engine.take_revision().unwrap().unwrap();
    snapshot.apply(&revision).unwrap();
    assert_eq!(engine.acknowledge(stamp(&revision)), Verdict::Accepted);
    assert_eq!(
        snapshot.tables().sides.entries,
        engine.walk().unwrap().unwrap().sides.entries
    );
}

#[test]
fn back_guard_is_published_and_runs_only_for_the_acknowledged_enabled_visit() {
    let plan = contract::compile(APP).unwrap();
    assert!(exact_engine_interim::back_guards_required(&plan));
    assert!(!exact_engine_interim::dialog_commands_required(&plan));
    for publish in [WALK, RECEIPTS] {
        let mut engine = Interim::from_plan(
            &plan.encode(),
            7,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            exact_engine_interim::Linked(Links::ALL, publish),
        )
        .unwrap();
        assert!(engine.select_back_guards().unwrap());
        engine.open("/").unwrap();
        assert!(engine.select_back_guards().is_err());
        let mut snapshot = Snapshot::default();
        show(&mut engine, &mut snapshot);
        assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
        show(&mut engine, &mut snapshot);
        let entries = snapshot.entries();
        assert_eq!(entries.len(), 2);
        assert_eq!((entries[0].1.as_str(), entries[0].0.order), ("/", 0));
        assert_eq!(
            (entries[1].1.as_str(), entries[1].0.order),
            ("/detail", (1 << 31) | 1)
        );
        let guarded_visit = entries[1].0.visit;
        assert_eq!(run(&mut engine, Event::Back), Verdict::Accepted);
        assert_eq!(engine.url(), "/detail");
        assert_eq!(engine.state(&["calls".into()]).unwrap(), ["1"]);
        assert_eq!(press(&mut engine, "disable"), Verdict::Accepted);
        let abandoned = engine.take_revision().unwrap().unwrap();
        assert_eq!(
            abandoned
                .entries
                .iter()
                .find(|entry| entry.visit == guarded_visit)
                .map(|entry| entry.order),
            Some(1)
        );
        assert_eq!(engine.refuse(stamp(&abandoned)), Verdict::Accepted);
        assert_eq!(engine.acknowledge(stamp(&abandoned)), Verdict::OutOfOrder);
        assert_eq!(run(&mut engine, Event::Back), Verdict::Dropped);
        show(&mut engine, &mut snapshot);
        assert_eq!(snapshot.entries()[1].0.order, 1);
        assert_eq!(run(&mut engine, Event::Back), Verdict::Accepted);
        assert_eq!(engine.url(), "/");
        assert_eq!(engine.state(&["calls".into()]).unwrap(), ["1"]);
    }
}

// One push plus at most one retried take, and one Back, may read two entry bindings,
// the published visit and the live visit. Each read has one ID candidate and crosses
// at most four ancestors in this fixture. The extra rows contain neither IDs nor visits.
#[cfg(debug_assertions)]
#[test]
fn the_guard_work_law_refuses_a_scan_of_retained_rows() {
    for publisher in [WALK, RECEIPTS] {
        for rows in [8, 64] {
            for seed in [false, true] {
                let source = format!("{APP}{}", "      text \"Retained\"\n".repeat(rows));
                let plan = contract::compile(&source).unwrap().encode();
                let mut engine = Interim::from_plan(
                    &plan,
                    7,
                    Box::new(Fixed),
                    DEFAULT_VIEWPORT,
                    exact_engine_interim::Linked(Links::ALL, publisher),
                )
                .unwrap();
                assert!(engine.select_back_guards().unwrap());
                engine.open("/").unwrap();
                let mut snapshot = Snapshot::default();
                show(&mut engine, &mut snapshot);
                engine.take_dialog_delivery_work();
                engine.seed_dialog_walk(seed);
                let start = std::time::Instant::now();
                assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
                let revision = engine.take_revision().unwrap().unwrap();
                assert!(engine.take_revision().unwrap().is_none());
                assert_eq!(engine.acknowledge(stamp(&revision)), Verdict::Accepted);
                assert_eq!(run(&mut engine, Event::Back), Verdict::Accepted);
                assert_eq!(engine.url(), "/detail");
                assert!(engine.take_revision().unwrap().is_none());
                let [_, _, _, _, candidates, ancestors] = engine.take_dialog_delivery_work();
                println!("{rows} rows, seed {seed}: {candidates} candidates, {ancestors} ancestors, {:?}", start.elapsed());
                let within_law = (1..=8).contains(&candidates) && ancestors <= 32;
                assert_eq!(
                    within_law, !seed,
                    "{candidates} candidates; {ancestors} ancestors"
                );
                if seed {
                    assert!(candidates > 8, "seed did not exceed the candidate bound");
                }
            }
        }
    }
}

#[test]
fn a_refused_guard_preserves_the_shown_visit_and_staged_state() {
    assert_eq!(APP.matches("press=guard(1)").count(), 1);
    let source = APP.replacen("press=guard(1)", "press=guard(0)", 1);
    let plan = contract::compile(&source).unwrap().encode();
    let mut engine =
        Interim::from_plan(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    assert!(engine.select_back_guards().unwrap());
    engine.open("/").unwrap();
    let mut snapshot = Snapshot::default();
    show(&mut engine, &mut snapshot);
    assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
    show(&mut engine, &mut snapshot);
    let shown = snapshot.tables().sides.entries;
    for _ in 0..2 {
        assert_eq!(run(&mut engine, Event::Back), Verdict::CommitRefused);
        assert_eq!(engine.url(), "/detail");
        assert_eq!(
            engine.state(&["calls".into(), "divisor".into()]).unwrap(),
            ["0", "1"]
        );
        assert!(engine.take_revision().unwrap().is_none());
        assert_eq!(engine.walk().unwrap().unwrap().sides.entries, shown);
    }
}

#[test]
fn standalone_image_acknowledgement_controls_back() {
    let plan = contract::compile(APP).unwrap().encode();
    let mut engine =
        Interim::from_plan(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    assert!(engine.select_back_guards().unwrap());
    engine.open("/").unwrap();
    let mut images = exact_engine_images::ImageScene::new(7).unwrap();
    let mut shown = exact_scene_images::Snapshot::default();
    let mut show = |images: &mut exact_engine_images::ImageScene, engine: &mut Interim| {
        let revision = images.take(engine).unwrap().unwrap();
        shown.apply(&revision).unwrap();
        let h = revision.header;
        assert_eq!(
            images.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
            Verdict::Accepted
        );
        shown
            .entries()
            .iter()
            .map(|(entry, _)| entry.order)
            .collect::<Vec<_>>()
    };
    assert_eq!(show(&mut images, &mut engine), [0]);
    assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
    assert_eq!(show(&mut images, &mut engine), [0, (1 << 31) | 1]);
    assert_eq!(run(&mut engine, Event::Back), Verdict::Accepted);
    assert_eq!(engine.url(), "/detail");
    assert_eq!(engine.state(&["calls".into()]).unwrap(), ["1"]);
    assert!(images.take(&mut engine).unwrap().is_none());
    assert_eq!(press(&mut engine, "disable"), Verdict::Accepted);
    let rejected = images.take(&mut engine).unwrap().unwrap();
    let h = rejected.header;
    let stamp = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(images.refuse(stamp), Verdict::Accepted);
    assert_eq!(images.acknowledge(stamp), Verdict::OutOfOrder);
    assert_eq!(run(&mut engine, Event::Back), Verdict::Dropped);
    assert_eq!(engine.url(), "/detail");
    assert_eq!(show(&mut images, &mut engine), [0, 1]);
    assert_eq!(run(&mut engine, Event::Back), Verdict::Accepted);
    assert_eq!(engine.url(), "/");
    assert_eq!(engine.state(&["calls".into()]).unwrap(), ["1"]);
}

#[test]
fn guard_selection_refuses_a_router_without_live_input_bindings() {
    let plan = contract::compile(APP).unwrap().encode();
    let links = Links {
        router: Some(|request| {
            let mut router = exact_engine_interim::checked_router(request);
            assert!(router.mounted_scroll_bindings.is_some());
            router.input_bindings = None;
            router
        }),
        ..Links::ALL
    };
    let mut engine =
        Interim::from_plan(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, links).unwrap();
    let refusal = engine.select_back_guards().unwrap_err();
    assert!(
        refusal.starts_with("missing links:") && refusal.contains("input bindings"),
        "{refusal}"
    );
}

#[test]
fn a_guard_identity_change_advances_an_unchanged_scene() {
    let plan = contract::compile(
        r#"
routes nav
  home "/"
  detail "/detail"

component App
  state calls = 0
  state firstId = "guard"
  state secondId = "other"
  action pushDetail
    nav = push(nav, path("detail"))
  action hit(by: number)
    calls = calls + by
  action exchange
    firstId = "other"
    secondId = "guard"
  view
    column navigationBack="guard"
      for visit in stack(nav) key=visit.id
        column navigationKey=`${visit.id}`
          if visit.name == "home"
            button "Detail" press=pushDetail testId="push"
          else
            button "First" id=firstId press=hit(1)
            button "Second" id=secondId press=hit(10)
            button "Exchange" press=exchange testId="exchange"
"#,
    )
    .unwrap()
    .encode();
    for publish in [WALK, RECEIPTS] {
        let mut engine = Interim::from_plan(
            &plan,
            7,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            exact_engine_interim::Linked(Links::ALL, publish),
        )
        .unwrap();
        assert!(engine.select_back_guards().unwrap());
        engine.open("/").unwrap();
        let mut shown = Snapshot::default();
        show(&mut engine, &mut shown);
        assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
        show(&mut engine, &mut shown);
        let before = shown.tables();
        assert!(shown.entries()[1].0.back_guarded());
        assert_eq!(press(&mut engine, "exchange"), Verdict::Accepted);
        let revision = engine.take_revision().unwrap().unwrap();
        assert_eq!(revision.header.base, shown.header.revision);
        assert_eq!(revision.header.tables, 0);
        assert!(revision.nodes.is_empty() && revision.removals.is_empty());
        assert_eq!(run(&mut engine, Event::Back), Verdict::Dropped);
        shown.apply(&revision).unwrap();
        assert_eq!(shown.tables(), before);
        assert_eq!(engine.acknowledge(stamp(&revision)), Verdict::Accepted);
        assert_eq!(run(&mut engine, Event::Back), Verdict::Accepted);
        assert_eq!(engine.state(&["calls".into()]).unwrap(), ["10"]);
        assert_eq!(engine.url(), "/detail");
    }
}

#[test]
fn an_authored_inert_ancestor_clears_the_guard() {
    let button = r#"            button "Guard" id="guard" press=guard(1) disabled=disabled"#;
    assert_eq!(APP.matches(button).count(), 1);
    let source = APP.replacen(
        button,
        "            column inert=disabled\n              button \"Guard\" id=\"guard\" press=guard(1)",
        1,
    );
    let plan = contract::compile(&source).unwrap().encode();
    let mut engine =
        Interim::from_plan(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    assert!(engine.select_back_guards().unwrap());
    engine.open("/").unwrap();
    let mut shown = Snapshot::default();
    show(&mut engine, &mut shown);
    assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
    show(&mut engine, &mut shown);
    assert!(shown.entries()[1].0.back_guarded());
    assert_eq!(press(&mut engine, "disable"), Verdict::Accepted);
    show(&mut engine, &mut shown);
    let guarded = shown.entries()[1].0.back_guarded();
    assert_eq!(run(&mut engine, Event::Back), Verdict::Accepted);
    assert!(
        !guarded,
        "the control inherits inertness, but Back ran it {} time(s)",
        engine.state(&["calls".into()]).unwrap()[0]
    );
    assert_eq!(engine.url(), "/");
}

#[test]
#[ignore = "awaits the shown guard identity on queued Back"]
fn awaiting_queued_back_keeps_its_original_guard_identity() {
    let plan = contract::compile(APP).unwrap().encode();
    let mut engine =
        Interim::from_plan(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    assert!(engine.select_back_guards().unwrap());
    engine.open("/").unwrap();
    let mut shown = Snapshot::default();
    show(&mut engine, &mut shown);
    assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
    show(&mut engine, &mut shown);
    assert!(shown.entries()[1].0.back_guarded());
    assert_eq!(press(&mut engine, "disable"), Verdict::Accepted);
    let replacement = engine.take_revision().unwrap().unwrap();
    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    shown.apply(&replacement).unwrap();
    assert!(!shown.entries()[1].0.back_guarded());
    assert_eq!(engine.acknowledge(stamp(&replacement)), Verdict::Accepted);
    let verdict = engine.run();
    assert_eq!(
        verdict,
        Verdict::Dropped,
        "the earlier Back reached {}",
        engine.url()
    );
    assert_eq!(engine.url(), "/detail");
}

#[cfg(not(exact_native))]
#[test]
#[ignore = "awaits selected-tab coverage in the base layout"]
fn awaiting_base_tab_stack_keeps_the_selected_guard_live() {
    let plan = contract::compile(
        r#"
routes nav
  tab first "/"
    detail "/detail"
  tab second "/second"

component App
  state calls = 0
  action pushDetail
    nav = push(nav, path("detail"))
  action selectTab(name: string)
    nav = select(nav, name)
  action hit
    calls = calls + 1
  view
    column navigationBack="guard"
      button "First tab" press=selectTab("first") testId="first"
      button "Second tab" press=selectTab("second") testId="second"
      button "Detail" press=pushDetail testId="push"
      for tab in nav.tabs key=tab.name
        for visit in tab.stack key=visit.id
          column navigationKey=`${visit.id}`
            if visit.name == "detail"
              button "Guard" id="guard" press=hit
            else
              text "Second"
"#,
    )
    .unwrap()
    .encode();
    let mut engine =
        Interim::from_plan(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    assert!(engine.select_back_guards().unwrap());
    let mut shown = Snapshot::default();
    engine.open("/").unwrap();
    for control in ["second", "first", "push"] {
        assert_eq!(press(&mut engine, control), Verdict::Accepted, "{control}");
    }
    show(&mut engine, &mut shown);
    let entries = shown.entries();
    assert!(
        entries
            .iter()
            .any(|(entry, url)| url == "/second" && entry.node != 0),
        "{entries:?}"
    );
    let (detail, _) = entries.iter().find(|(_, url)| url == "/detail").unwrap();
    assert!(detail.back_guarded());
    assert!(
        !shown.inert(detail.node),
        "the retained second tab covers the selected detail"
    );
    assert_eq!(run(&mut engine, Event::Back), Verdict::Accepted);
    assert_eq!(engine.state(&["calls".into()]).unwrap(), ["1"]);
}

#[cfg(debug_assertions)]
#[test]
#[ignore = "awaits bounded live binding admission before the first revision"]
fn awaiting_first_back_checks_no_unrelated_records() {
    let mut counts = Vec::new();
    for rows in [8, 64] {
        let source = format!("{APP}{}", "      text \"Retained\"\n".repeat(rows));
        let plan = contract::compile(&source).unwrap().encode();
        let mut engine =
            Interim::from_plan(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap();
        assert!(engine.select_back_guards().unwrap());
        engine.open("/detail").unwrap();
        assert_eq!(run(&mut engine, Event::Back), Verdict::Dropped);
        assert_eq!(engine.url(), "/detail");

        let mut host = exact_engine_host::Host::unrouted(7, RECEIPTS).unwrap();
        host.select_input_bindings();
        let work = std::cell::Cell::new([0; 3]);
        let start = std::time::Instant::now();
        let binding = engine
            .image_scene(|kernel, engine| {
                host.live_navigation_binding(
                    engine.presented_visit(),
                    kernel,
                    &exact_scene::Facts {
                        work: Some(&work),
                        ..engine.scene_facts()
                    },
                )
            })
            .unwrap();
        assert!(binding.is_some(), "the visit is already realised");
        let records = work.get()[1];
        println!(
            "{rows} retained rows: {records} records in {:?}",
            start.elapsed()
        );
        counts.push(records);
    }
    assert_eq!(counts, [0, 0], "prepublication Back scanned live records");
}

#[test]
fn captured_scroll_enables_the_guard_on_the_acknowledged_detail() {
    let plan = contract::compile(
        r#"
routes nav
  home "/"
  detail "/detail"

component App
  state enabled = false
  state calls = 0
  action pushDetail
    nav = push(nav, path("detail"))
  action reachEnd
    enabled = true
  action guard
    calls = calls + 1
  view
    column navigationBack="guard"
      for visit in stack(nav) key=visit.id
        column navigationKey=`${visit.id}`
          if visit.name == "home"
            button "Detail" press=pushDetail testId="push"
          else
            button "Guard" id="guard" press=guard disabled=!enabled
            list virtualized=true height=64 width=120 estimated-item-height=40 reach-margin="0px" reachend=reachEnd testId="list"
              for i in range(8) key=i
                text `${i}` height=40
"#,
    )
    .unwrap();
    assert!(exact_engine_interim::back_guards_required(&plan));
    assert!(!exact_engine_interim::dialog_commands_required(&plan));
    let mut engine = Interim::<CapturedInputs<false, true>>::from_captured_plan::<true>(
        &plan.encode(),
        7,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    assert!(engine.select_back_guards().unwrap());
    engine.open("/").unwrap();
    let mut shown = Snapshot::default();
    let publish = |engine: &mut Interim<CapturedInputs<false, true>>, shown: &mut Snapshot| {
        let revision = engine.take_revision().unwrap().expect("a revision");
        shown.apply(&revision).unwrap();
        assert_eq!(engine.acknowledge(stamp(&revision)), Verdict::Accepted);
    };
    publish(&mut engine, &mut shown);
    assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
    publish(&mut engine, &mut shown);
    assert!(!shown.entries().last().unwrap().0.back_guarded());
    assert_eq!(engine.url(), "/detail");
    let Ok(Answered::Node(Some(list))) = engine.sync(Question::Find {
        test_id: "list".into(),
    }) else {
        panic!("missing list");
    };
    let generation = shown.item(list).unwrap().node.generation;
    let value = 256.0_f64.to_string().into_bytes();
    // The captured Apple scroll entry takes the target's stamp and writes generation 1.
    let record = Observation {
        session: shown.header.session,
        revision: shown.header.revision,
        generation: 1,
        node: list,
        node_generation: generation,
        interaction: 0,
        kind: exact_scene::Observed::Scroll as u32,
        phase: exact_scene::Phase::Changed as u32,
        value_offset: 0,
        value_count: value.len() as u32,
    };
    let verdict = run(&mut engine, Event::Observed { record, value });
    assert_eq!(verdict, Verdict::Accepted, "captured scroll report");
    assert_eq!(engine.state(&["enabled".into()]).unwrap(), ["true"]);
    publish(&mut engine, &mut shown);
    assert!(shown.entries().last().unwrap().0.back_guarded());
    assert_eq!(run(&mut engine, Event::Back), Verdict::Accepted);
    assert_eq!(engine.url(), "/detail");
    assert_eq!(engine.state(&["calls".into()]).unwrap(), ["1"]);
}
