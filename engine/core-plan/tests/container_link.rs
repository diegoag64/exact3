//! A selected layout job receives the declared container, and its refusal aborts boot.
use exact_core::{layout_seam::Constraints, CoreFault};

#[test]
fn a_container_calls_its_selected_solver_and_propagates_a_refusal() {
    let plan = contract::compile(
        "component App\n  view\n    row width=100\n      view width=40\n      view width=30\n",
    )
    .unwrap();
    let mut links = exact_core_link::DYNAMIC;
    assert!(exact_core_link::emit(&plan)
        .unwrap()
        .contains("exact_core_layout::solve"));
    links.layout = None;
    assert_eq!(
        links
            .admit(&plan)
            .unwrap()
            .missing
            .get("layout.container-unlinked"),
        Some(&1)
    );
    links.layout = Some(|_| Err(CoreFault::StepBudgetExceeded));
    let result =
        exact_core_plan::boot_selected(&plan, 1, Constraints::new(6400, 6400), "/", 0., links);
    assert!(result.err().unwrap().contains("StepBudgetExceeded"));
}

/// One dirty leaf and its one-child formatting context. Other layout roots retain
/// their constraints. The budget includes the job's questions, diff and publication.
#[cfg(debug_assertions)]
#[test]
fn one_leaf_size_edit_touches_one_context_and_restores_on_refusal() {
    use exact_core::{layout_seam::LayoutKind, style_ir::*, CoreSession};
    use FlexDirection::{Column, Row};
    use LayoutKind::{Container, Scroll, Text};
    // The same edit through both jobs, a measured item, a scroll port and the unlinked seam.
    for (case, direction, root_kind, leaf_kind, wrap, linked) in [
        ("block", None, Container, Container, false, true),
        ("row", Some(Row), Container, Container, false, true),
        ("column", Some(Column), Container, Container, false, true),
        ("wrap", Some(Row), Container, Container, true, true),
        ("text", Some(Row), Container, Text, false, true),
        ("scroll", None, Scroll, Container, false, true),
        ("unlinked", None, Container, Container, false, false),
    ] {
        for n in [8, 64] {
            let mut session = CoreSession::new(1);
            session.set_container_solver(linked.then_some(exact_core_layout::solve));
            let leaves = session
                .turn(|turn| {
                    (0..n)
                        .map(|_| {
                            let root = turn.layout_node(
                                "",
                                None,
                                root_kind,
                                Constraints::new(6400, 6400),
                                StyleSite::default(),
                            )?;
                            if let Some(direction) = direction {
                                for (prop, value) in [
                                    (StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
                                    (
                                        StylePropId::FLEX_DIRECTION,
                                        StyleValue::FlexDirection(direction),
                                    ),
                                ] {
                                    turn.set_style_value(
                                        root,
                                        prop,
                                        Some(StyleOperand::Value(value)),
                                    )?;
                                }
                            }
                            if wrap {
                                turn.set_style_value(
                                    root,
                                    StylePropId::WRAP,
                                    Some(StyleOperand::Value(StyleValue::Keyword(1))),
                                )?;
                            }
                            turn.layout_node(
                                if leaf_kind == Text { "one word" } else { "" },
                                Some(root),
                                leaf_kind,
                                Constraints::default(),
                                StyleSite::default(),
                            )
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .unwrap();
            let initial = session.take_revision().unwrap();
            session.acknowledge(initial.epoch).unwrap();
            let edit = |t: &mut exact_core::Turn<'_>, id, size| {
                t.set_style_value(
                    id,
                    StylePropId::HEIGHT,
                    Some(StyleOperand::Value(StyleValue::Length(size))),
                )
            };
            let leaf = leaves[n / 2];
            let initial_height = session
                .reader()
                .get(leaf)
                .unwrap()
                .layout
                .unwrap()
                .rect
                .height;
            let failed = session.turn(|t| {
                edit(t, leaf, 100)?;
                t.into_view(|q| {
                    assert_eq!(q.layout(leaf)?.rect.height, 100);
                    Ok(())
                })?;
                Err::<(), _>(CoreFault::StepBudgetExceeded)
            });
            assert!(failed.is_err());
            assert_eq!(
                session
                    .reader()
                    .get(leaf)
                    .unwrap()
                    .layout
                    .unwrap()
                    .rect
                    .height,
                initial_height
            );
            assert!(session.take_revision().is_none());
            let within = |c: exact_core::layout_seam::LayoutCounters| {
                c.nodes_measured <= 4
                    && c.child_visits <= 2
                    && c.line_item_reads <= 2
                    && c.solver_work <= 128
                    && c.host_measurements <= 5
                    && (c.solver_work != 0) == linked
            };
            let start = std::time::Instant::now();
            session.turn(|t| edit(t, leaf, 200)).unwrap();
            let publication = session.take_revision().unwrap();
            session.acknowledge(publication.epoch).unwrap();
            assert!(session.take_revision().is_none());
            let c = session.layout_counters();
            assert!(within(c), "{case} {n}: {c:?}");
            assert_eq!(
                session
                    .reader()
                    .get(leaf)
                    .unwrap()
                    .layout
                    .unwrap()
                    .rect
                    .height,
                200
            );
            println!("{case} {n} roots: {c:?}, {:?}", start.elapsed());
            let roots: Vec<_> = leaves
                .iter()
                .map(|&id| {
                    session
                        .reader()
                        .get(id)
                        .unwrap()
                        .layout
                        .unwrap()
                        .parent
                        .unwrap()
                })
                .collect();
            session
                .turn(|t| {
                    // Invalidate every formatting context while retaining exactly its
                    // original constraints. The only changed input is still one leaf.
                    for &root in &roots {
                        t.constrain_root(root, Constraints::new(6401, 6400))?;
                        t.constrain_root(root, Constraints::new(6400, 6400))?;
                    }
                    edit(t, leaf, 300)
                })
                .unwrap();
            let publication = session.take_revision().unwrap();
            session.acknowledge(publication.epoch).unwrap();
            let seeded = session.layout_counters();
            assert!(
                !within(seeded)
                    && seeded.child_visits > c.child_visits
                    && (!linked || seeded.solver_work > c.solver_work),
                "{seeded:?}"
            );
            println!("{case} {n} all-root seed: {seeded:?}");
        }
    }
}

/// A stale receipt following a valid placement must restore the first child's frame
/// and keep an earlier publication available. The next successful edit equals rebuild.
#[test]
fn stale_second_receipt_restores_the_first_frame_and_unpublished_revision() {
    use exact_core::{layout_seam::*, style_ir::*, CoreSession};
    fn make(height: i32) -> (CoreSession, Vec<exact_core::SlotId>) {
        let mut session = CoreSession::new(1);
        session.set_container_solver(Some(exact_core_layout::solve));
        let leaves = session
            .turn(|t| {
                let root = t.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Constraints::new(6400, 6400),
                    StyleSite::default(),
                )?;
                [height, 128]
                    .into_iter()
                    .map(|h| {
                        let id = t.layout_node(
                            "",
                            Some(root),
                            LayoutKind::Container,
                            Constraints::default(),
                            StyleSite::default(),
                        )?;
                        t.set_style_value(
                            id,
                            StylePropId::HEIGHT,
                            Some(StyleOperand::Value(StyleValue::Length(h))),
                        )?;
                        Ok(id)
                    })
                    .collect::<Result<Vec<_>, CoreFault>>()
            })
            .unwrap();
        (session, leaves)
    }
    let (mut session, leaves) = make(64);
    let snapshot = |s: &CoreSession| {
        leaves
            .iter()
            .map(|&id| s.reader().get(id).unwrap().layout.unwrap())
            .collect::<Vec<_>>()
    };
    let before = snapshot(&session);
    let (mut control, _) = make(64);
    let pending = control.take_revision().unwrap();
    session.set_container_solver(Some(|ctx| {
        ctx.run(|_, items| {
            assert_eq!(items.len(), 2);
            // The second receipt repeats the first item's slot and generation.
            let frames = items
                .iter()
                .map(|_| PlacedItem {
                    node: items[0].node,
                    rect: Rect {
                        x: 64,
                        y: 64,
                        width: 6400,
                        height: 320,
                    },
                    child: None,
                })
                .collect();
            Ok(ContainerReceipt {
                width: None,
                scroll: None,
                frames,
                #[cfg(debug_assertions)]
                work: 1,
                #[cfg(debug_assertions)]
                questions: 0,
            })
        })
    }));
    let edit = |t: &mut exact_core::Turn<'_>| {
        t.set_style_value(
            leaves[0],
            StylePropId::HEIGHT,
            Some(StyleOperand::Value(StyleValue::Length(256))),
        )
    };
    assert_eq!(
        session.turn(edit),
        Err(exact_core::CoreVerdict::Refused(
            exact_core::RefusalCause::Fault(CoreFault::StaleSlot)
        ))
    );
    assert_eq!(snapshot(&session), before);
    let held = session.take_revision().unwrap();
    assert_eq!(
        held.delta.encode().unwrap(),
        pending.delta.encode().unwrap()
    );
    session.acknowledge(held.epoch).unwrap();
    session.set_container_solver(Some(exact_core_layout::solve));
    session.turn(edit).unwrap();
    assert_eq!(snapshot(&session), snapshot(&make(256).0));
}
/// The job's scrollable overflow can reach past the last child's border box.
#[test]
fn scroll_motion_uses_the_extent_of_the_accepted_fragment() {
    use exact_core::{layout_seam::*, style_ir::*, CoreSession};
    let mut session = CoreSession::new(1);
    session.set_container_solver(Some(|ctx| {
        ctx.run(|container, items| {
            assert_eq!(items.len(), 1);
            assert_eq!(container.overflow, [0, 3]);
            let rect = Rect {
                x: 0,
                y: 0,
                width: 6400,
                height: 1280,
            };
            Ok(ContainerReceipt {
                width: None,
                frames: vec![PlacedItem {
                    node: items[0].node,
                    rect,
                    child: None,
                }],
                scroll: Some(Rect {
                    x: 0,
                    y: 0,
                    width: 6400,
                    height: 9600,
                }),
                #[cfg(debug_assertions)]
                work: 1,
                #[cfg(debug_assertions)]
                questions: 0,
            })
        })
    }));
    let root = session
        .turn(|t| {
            let root = t.layout_node(
                "",
                None,
                LayoutKind::Scroll,
                Constraints::new(6400, 6400),
                StyleSite::default(),
            )?;
            t.set_style_value(
                root,
                StylePropId::HEIGHT,
                Some(StyleOperand::Value(StyleValue::Length(6400))),
            )?;
            t.layout_node(
                "",
                Some(root),
                LayoutKind::Container,
                Default::default(),
                StyleSite::default(),
            )?;
            Ok(root)
        })
        .unwrap();
    assert_eq!(session.scroll_port(root).unwrap().maximum, 50.);
}

#[test]
fn a_single_measured_text_block_uses_the_selected_formatting_context() {
    let plan =
        contract::compile("component App\n  view\n    view width=100\n      text \"label\"\n")
            .unwrap();
    let mut links = exact_core_link::DYNAMIC;
    links.layout = Some(|candidate| candidate.run(|_, _| Err(CoreFault::StepBudgetExceeded)));
    let result =
        exact_core_plan::boot_selected(&plan, 1, Constraints::new(6400, 6400), "/", 0., links);
    assert!(result.err().unwrap().contains("StepBudgetExceeded"));
}

/// One item's font size edited in a line of 8 and of 64 measured texts. The job lays the
/// whole line out again; host questions are counted against the stated law.
#[cfg(debug_assertions)]
#[test]
fn one_item_edit_in_a_line_asks_the_host_within_the_law() {
    use exact_core::{layout_seam::LayoutKind, style_ir::*, CoreSession};
    // Seed: the adapter's job after one more receipt for every measured item.
    fn excess(
        ctx: exact_core::layout_seam::ContainerContext<'_>,
    ) -> exact_core::layout_seam::ContainerResult {
        ctx.run(|container, items| {
            for leaf in items.iter().filter_map(|i| i.leaf.as_ref()) {
                (leaf.at_width)(1)?;
            }
            exact_core_layout::job(container, items)
        })
    }
    let law = |n: u64, c: exact_core::layout_seam::LayoutCounters| {
        // Each item's unwrapped and minimum-content sizes and at most one receipt (a
        // text asked at its own width keeps its unwrapped lines unasked), and the edited
        // item's own receipt: 3n + 1.
        c.host_measurements <= 3 * n + 1 && c.solver_questions <= 3 * n && c.solver_work <= 16 * n
    };
    for (seeded, solver) in [
        (
            false,
            exact_core_layout::solve as exact_core::layout_seam::ContainerSolver,
        ),
        (true, excess),
    ] {
        let mut readings = Vec::new();
        for n in [8u64, 64] {
            let mut session = CoreSession::new(1);
            session.set_container_solver(Some(solver));
            let leaves = session
                .turn(|turn| {
                    let root = turn.layout_node(
                        "",
                        None,
                        LayoutKind::Container,
                        Constraints::new(64 * 8000, 6400),
                        StyleSite::default(),
                    )?;
                    for (prop, value) in [
                        (StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
                        (
                            StylePropId::FLEX_DIRECTION,
                            StyleValue::FlexDirection(FlexDirection::Row),
                        ),
                    ] {
                        turn.set_style_value(root, prop, Some(StyleOperand::Value(value)))?;
                    }
                    (0..n)
                        .map(|_| {
                            turn.layout_node(
                                "one word",
                                Some(root),
                                LayoutKind::Text,
                                Constraints::default(),
                                StyleSite::default(),
                            )
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .unwrap();
            let initial = session.take_revision().unwrap();
            session.acknowledge(initial.epoch).unwrap();
            let leaf = leaves[n as usize / 2];
            session
                .turn(|t| {
                    t.set_style_value(
                        leaf,
                        StylePropId::FONT_SIZE,
                        Some(StyleOperand::Value(StyleValue::Length(20 * 64))),
                    )
                })
                .unwrap();
            let c = session.layout_counters();
            println!("line of {n}, seeded {seeded}: {c:?}");
            readings.push((n, c));
        }
        for (n, c) in readings {
            assert_eq!(law(n, c), !seeded, "line of {n}, seeded {seeded}: {c:?}");
        }
    }
}
