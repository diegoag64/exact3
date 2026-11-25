use super::*;

fn unbound_router(
    selection: &exact_engine_interim::RouterSelection,
) -> exact_engine_interim::SelectedRouter {
    let mut router = exact_engine_interim::checked_router(selection);
    router.input_bindings = None;
    router
}

const UNBOUND: Links = Links {
    router: Some(unbound_router),
    ..Links::ALL
};

const DOORS: &[&str] = &[
    "scroll before publication",
    "observed scroll after first publication",
    "posted scroll after push",
    "observed scroll after push",
    "posted scroll in native header",
    "observed scroll in native header",
    "begin composition",
    "blocked composition completion",
    "second field interaction",
    "dialog close",
    "dialog request close",
];

pub(super) fn is_transition(door: &str) -> bool {
    DOORS.contains(&door)
}

fn target(engine: &Captured, revision: u64, node: Node) -> Target {
    engine
        .image_read(|k, _, _| Target::new(revision, node, k.node(node).unwrap().key.generation))
        .unwrap()
}

pub(super) fn observation(
    engine: &mut Captured,
    target: Target,
    interaction: u32,
    kind: Observed,
    phase: Phase,
    value: &str,
) -> bool {
    let mut record = Observation::new(
        7,
        target.revision,
        1,
        target.node,
        target.generation,
        interaction,
        kind as u32,
        phase as u32,
    );
    record.value_count = value.len() as u32;
    post(
        engine,
        Event::Observed {
            record,
            value: value.as_bytes().to_vec(),
        },
    )
}

fn scroll(engine: &mut Captured, node: Node, offset: f64) -> bool {
    post(
        engine,
        Event::Scroll {
            node,
            motion: ScrollMotion::Offset(offset),
            position: None,
        },
    )
}

fn first_scroll(
    counts: &mut Counts,
    selection: &str,
    links: Links,
    navigation: Navigation,
    setup: fn(&mut Captured),
) {
    for authored in [0, 1] {
        let (mut engine, shape) = fixture_with_links(navigation, false, links);
        setup(&mut engine);
        set(&mut engine, &shape, 0, authored);
        for (i, site) in shape.nodes().filter(|(_, site)| site.kind == Kind::Scroll) {
            counts.check(
                "scroll before publication",
                !shape.inert(i, authored),
                scroll(&mut engine, site.node, 7.),
                || format!("{selection} {navigation:?} site={i} mask={authored}"),
            );
        }
        let held = engine.take_revision().unwrap().unwrap();
        for (i, site) in shape.nodes().filter(|(_, site)| site.kind == Kind::Scroll) {
            let stamp = target(&engine, held.header.revision, site.node);
            counts.check(
                "observed scroll after first publication",
                !shape.inert(i, authored),
                observation(&mut engine, stamp, 1, Observed::Scroll, Phase::Changed, "9"),
                || format!("{selection} {navigation:?} site={i} mask={authored}"),
            );
        }
    }
}

fn push_while_held(counts: &mut Counts, selection: &str, links: Links, authored: u64) {
    let (mut engine, mut shape) = fixture_with_links(Navigation::Push, false, links);
    assert!(post(&mut engine, Event::Back));
    let held = engine.take_revision().unwrap().unwrap();
    let page = shape.covered.take().unwrap();
    let push = |engine: &mut Captured| {
        let Answered::Node(Some(node)) = engine
            .sync(Question::Find {
                test_id: "open-push".into(),
            })
            .unwrap()
        else {
            panic!("push driver must be mounted");
        };
        assert!(post(engine, Event::Press { node }));
        let visit = engine.scene_facts().visits.last().unwrap().0;
        commit(
            engine,
            &[Op::SetProp {
                id: shape.sites[shape.scope].node,
                prop: PropId::NavigationKey,
                value: visit.to_string().into(),
            }],
        );
    };
    set(&mut engine, &shape, 0, authored);
    for after_push in [false, true] {
        if after_push {
            push(&mut engine);
        }
        for (i, site) in shape.nodes().filter(|&(i, site)| {
            site.kind == Kind::Scroll && shape.ancestors(i).any(|at| at == page)
        }) {
            let expected = !after_push && !shape.inert(i, authored);
            let case = || format!("{selection} push={after_push} site={i} mask={authored}");
            let stamp = target(&engine, held.header.revision, site.node);
            counts.check(
                "observed scroll after push",
                expected,
                observation(
                    &mut engine,
                    stamp,
                    1,
                    Observed::Scroll,
                    Phase::Changed,
                    "11",
                ),
                case,
            );
            counts.check(
                "posted scroll after push",
                expected,
                scroll(&mut engine, site.node, 12.),
                case,
            );
        }
    }
    assert!(engine.take_revision().unwrap().is_none());
}

#[test]
fn pressed_button_header_refuses_scroll_on_both_paths() {
    for links in [Links::CORE, Links::ALL] {
        let mut engine = header_engine(links, "auto", true);
        let [node, _] = engine.scrollable().try_into().unwrap();
        assert!(
            !scroll(&mut engine, node, 7.),
            "posted scroll in a pressed header"
        );

        let mut engine = header_engine(links, "none", true);
        let revision = engine.take_revision().unwrap().unwrap();
        let [node, _] = engine.scrollable().try_into().unwrap();
        let stamp = target(&engine, revision.header.revision, node);
        let Answered::Node(Some(page)) = engine
            .sync(Question::Find {
                test_id: "page".into(),
            })
            .unwrap()
        else {
            panic!("missing page");
        };
        commit(
            &mut engine,
            &[Op::SetProp {
                id: page,
                prop: PropId::NavigationBar,
                value: "auto".into(),
            }],
        );
        assert!(!observation(
            &mut engine,
            stamp,
            1,
            Observed::Scroll,
            Phase::Changed,
            "9"
        ));
        assert!(engine.take_revision().unwrap().is_none());
    }
}

fn header_engine(links: Links, bar: &str, pressed: bool) -> Captured {
    let content = if pressed {
        r#"          button press=save
            scroll height=30 width=100
              view height=250"#
    } else {
        r#"          h1 "Title"
          scroll height=30 width=100
            view height=250"#
    };
    let source = format!(
        r#"component App
  state n = 0
  action save
    n = n + 1
  view
    column navigationBack="back"
      column navigationKey="page" navigationBar="{bar}" testId="page"
        header
{content}
        scroll height=30 width=100
          view height=250
"#
    );
    let plan = contract::compile(&source).unwrap().encode();
    let mut engine =
        Captured::from_captured_plan::<true>(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, links)
            .unwrap();
    engine.open("/").unwrap();
    engine
}

fn native_header(counts: &mut Counts, selection: &str, links: Links) {
    for (bar, pressed) in ["auto", "transparent", "none"]
        .into_iter()
        .flat_map(|bar| [false, true].map(|pressed| (bar, pressed)))
    {
        let mut engine = header_engine(links, bar, pressed);
        let revision = engine.take_revision().unwrap().unwrap();
        let mut shown = Snapshot::default();
        shown.apply(&revision).unwrap();
        let [header, body] = engine.scrollable().try_into().unwrap();
        assert_eq!(shown.inert(header), bar != "none");
        assert!(!shown.inert(body));
        for node in [header, body] {
            let stamp = target(&engine, revision.header.revision, node);
            let expected = node != header || bar == "none";
            let case = || {
                format!(
                    "{selection} bar={bar} pressed={pressed} header={}",
                    node == header
                )
            };
            counts.check(
                "observed scroll in native header",
                expected,
                observation(
                    &mut engine,
                    stamp,
                    1,
                    Observed::Scroll,
                    Phase::Changed,
                    "13",
                ),
                case,
            );
            counts.check(
                "posted scroll in native header",
                expected,
                scroll(&mut engine, node, 14.),
                case,
            );
        }
    }
}

fn interaction_transitions(
    counts: &mut Counts,
    selection: &str,
    links: Links,
    navigation: Navigation,
    setup: fn(&mut Captured),
) {
    let (_, shape) = fixture_with_links(navigation, false, links);
    for (i, site) in shape
        .nodes()
        .filter(|&(i, site)| site.kind == Kind::Field && !shape.inert(i, 0))
    {
        let (mut engine, shape) = fixture_with_links(navigation, true, links);
        setup(&mut engine);
        let node = shape.sites[i].node;
        let revision = engine.take_revision().unwrap().unwrap();
        let stamp = target(&engine, revision.header.revision, node);
        let ancestor = site.parent.unwrap();
        let mask = 1 << ancestor;
        assert!(shape.inert(i, mask));
        let case = || format!("{selection} {navigation:?} site={i} inert ancestor {ancestor}");
        counts.check(
            "begin composition",
            true,
            observation(
                &mut engine,
                stamp,
                1,
                Observed::Composition,
                Phase::Began,
                "draft",
            ),
            case,
        );
        set(&mut engine, &shape, 0, mask);
        counts.check(
            "blocked composition completion",
            false,
            observation(
                &mut engine,
                stamp,
                1,
                Observed::Composition,
                Phase::Completed,
                "blocked",
            ),
            case,
        );
        assert_eq!(engine.state(&["n".into()]).unwrap(), ["0"]);
        set(&mut engine, &shape, mask, 0);
        let second = observation(
            &mut engine,
            stamp,
            2,
            Observed::Value,
            Phase::Completed,
            "edit",
        );
        counts.check(
            "second field interaction",
            true,
            second && engine.state(&["n".into()]).unwrap() == ["1"],
            case,
        );
    }

    let (mut engine, shape) = fixture_with_links(navigation, false, links);
    setup(&mut engine);
    for (_, site) in shape
        .nodes()
        .filter(|&(i, site)| site.kind == Kind::Field && !shape.inert(i, 0))
    {
        let dialog = shape.sites[site.parent.unwrap()].node;
        commit(
            &mut engine,
            &[Op::SetProp {
                id: dialog,
                prop: PropId::SemanticTag,
                value: "dialog".into(),
            }],
        );
    }
    let revision = engine.take_revision().unwrap().unwrap();
    for (_, site) in shape
        .nodes()
        .filter(|&(i, site)| site.kind == Kind::Field && !shape.inert(i, 0))
    {
        let dialog = site.parent.unwrap();
        let ancestor = shape.sites[dialog].parent.unwrap();
        let mask = 1 << ancestor;
        let stamp = target(&engine, revision.header.revision, shape.sites[dialog].node);
        assert!(shape.inert(dialog, mask));
        for authored in [0, mask] {
            set(&mut engine, &shape, 0, authored);
            for (name, kind) in [
                ("dialog close", NativeEvent::Close),
                ("dialog request close", NativeEvent::RequestClose),
            ] {
                counts.check(
                    name,
                    !shape.inert(dialog, authored),
                    send(
                        &mut engine,
                        stamp,
                        Event::Native {
                            target: stamp,
                            kind,
                            request: 1,
                            value: String::new(),
                        },
                    ),
                    || format!("{selection} {navigation:?} site={dialog} mask={authored}"),
                );
            }
            set(&mut engine, &shape, authored, 0);
        }
    }
}

pub(super) fn compare(counts: &mut Counts) {
    for (selection, links) in [
        ("core", Links::CORE),
        ("bound", Links::ALL),
        ("unbound", UNBOUND),
    ] {
        first_scroll(counts, selection, links, Navigation::Plain, |_| {});
        native_header(counts, selection, links);
        interaction_transitions(counts, selection, links, Navigation::Plain, |_| {});
        if selection != "core" {
            for navigation in [
                Navigation::Page,
                Navigation::Push,
                Navigation::Sheet,
                Navigation::NestedSheets,
                Navigation::CoverNestedSheets,
            ] {
                first_scroll(counts, selection, links, navigation, |_| {});
                interaction_transitions(counts, selection, links, navigation, |_| {});
            }
            for authored in [0, 1] {
                push_while_held(counts, selection, links, authored);
            }
        }
    }
}

#[test]
fn generated_held_input_transitions() {
    let mut counts = Counts::default();
    compare(&mut counts);
    for (name, (asked, admitted, mismatches, first)) in &counts.doors {
        eprintln!("{name}: {asked} comparisons, {admitted} affirmative, {mismatches} disagreements {first}");
    }
    assert!(counts
        .doors
        .values()
        .all(|&(asked, _, mismatches, _)| asked >= 6 && mismatches == 0));
}

#[cfg(debug_assertions)]
#[test]
fn generated_transitions_refuse_coverage_composition_and_dialog_seeds() {
    use exact_scene::Facts;
    let mut coverage = Counts::default();
    first_scroll(
        &mut coverage,
        "unbound",
        UNBOUND,
        Navigation::Sheet,
        |engine| {
            engine.seed_input_admission(Facts::IGNORE_COVERAGE);
        },
    );
    let mut composition = Counts::default();
    interaction_transitions(
        &mut composition,
        "core",
        Links::CORE,
        Navigation::Plain,
        |engine| {
            engine.seed_input_admission(Facts::KEEP_BLOCKED_COMPOSITION);
        },
    );
    let mut dialog = Counts::default();
    interaction_transitions(
        &mut dialog,
        "core",
        Links::CORE,
        Navigation::Plain,
        |engine| {
            engine.seed_input_admission(Facts::SKIP_DIALOG_CONTROL);
        },
    );
    for (counts, door) in [
        (
            coverage,
            &[
                "scroll before publication",
                "observed scroll after first publication",
            ][..],
        ),
        (composition, &["second field interaction"][..]),
        (dialog, &["dialog close", "dialog request close"][..]),
    ] {
        for name in door {
            let (asked, _, mismatches, first) = &counts.doors[name];
            eprintln!("{name}: mutation refused in {mismatches}/{asked} comparisons, {first}");
            assert!(*mismatches > 0, "{name} accepted its mutation");
        }
    }
}
