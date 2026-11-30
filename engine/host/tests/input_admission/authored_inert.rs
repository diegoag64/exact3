use super::*;

#[test]
fn authored_inert_drops_a_shown_target_after_a_live_change() {
    #[cfg(debug_assertions)]
    let work = std::cell::Cell::new([0; 3]);
    let facts = Facts {
        #[cfg(debug_assertions)]
        work: Some(&work),
        ..Facts::default()
    };
    #[cfg(debug_assertions)]
    let mut small = None;
    for rows in [10, 10_000] {
        let mut kernel = scene(rows);
        let [ancestor, sibling] = [4 + rows, 5 + rows];
        kernel
            .apply(
                0,
                2,
                &[
                    create(ancestor, NodeType::View),
                    create(sibling, NodeType::View),
                    children(1, [ancestor, sibling]),
                    children(ancestor, [BUTTON, FIELD]),
                    children(sibling, 4..ancestor),
                ],
            )
            .unwrap();
        let mut subject = Subject::new(kernel, &facts);
        let inputs = |s: &Subject| {
            let shown = |node, generation, input| {
                s.host
                    .shown(s.stamp.revision, generation, input, &s.kernel, &facts)
                    .map(|_| node)
            };
            [
                shown(BUTTON, s.button.generation, Event::Press { node: BUTTON }),
                shown(
                    FIELD,
                    s.field.generation,
                    Event::Text {
                        node: FIELD,
                        text: "edit".into(),
                    },
                ),
            ]
        };
        #[cfg(debug_assertions)]
        let mut counts = [0; 3];
        for (pass, change) in [
            None,
            Some(prop(ancestor, PropId::Inert, true)),
            Some(Op::ClearProp {
                id: ancestor,
                prop: PropId::Inert,
            }),
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(change) = change {
                subject.apply(2 + pass as u64, &[change]);
            }
            #[cfg(debug_assertions)]
            let start = {
                work.set([0; 3]);
                std::time::Instant::now()
            };
            let verdicts = inputs(&subject);
            assert_eq!(
                verdicts,
                if pass == 1 {
                    [Err(Verdict::Dropped); 2]
                } else {
                    [Ok(BUTTON), Ok(FIELD)]
                }
            );
            #[cfg(debug_assertions)]
            {
                let [reads, records, _] = work.get();
                assert_eq!(records, 0, "shown admission builds no records");
                assert!(
                    reads <= 24,
                    "two targets at depth three read at most 24 facts, got {reads}"
                );
                counts[pass] = reads;
                eprintln!(
                    "{rows} rows, phase {pass}: {reads} reads in {:?}",
                    start.elapsed()
                );
            }
        }
        #[cfg(debug_assertions)]
        assert_eq!(
            *small.get_or_insert(counts),
            counts,
            "work follows the target depth"
        );
    }
}

#[test]
fn recovering_the_stamp_keeps_repeated_shown_input_inert() {
    stale_authored_inert(Facts::default(), [false, false]);
}

fn stale_authored_inert(facts: Facts, expected: [bool; 2]) {
    let mut subject = Subject::new(scene(8), &facts);
    assert!(subject.press(&facts).is_ok());
    subject
        .kernel
        .apply(0, 2, &[prop(1, PropId::Inert, true)])
        .unwrap();
    assert_eq!(
        [subject.press(&facts).is_ok(), subject.press(&facts).is_ok()],
        expected,
        "both shown presses after the stale stamp",
    );
}

#[cfg(exact_native)]
#[test]
fn current_unbound_observation_respects_the_active_sheet() {
    let visits = [(1, "/".into()), (2, "/modal".into())];
    let facts = Facts {
        visits: &visits,
        ..Facts::default()
    };
    let mut kernel = scene(8);
    kernel
        .apply(
            0,
            2,
            &[
                create(12, NodeType::View),
                create(13, NodeType::View),
                prop(1, PropId::NavigationBack, "back"),
                prop(12, PropId::NavigationKey, "1"),
                prop(12, PropId::NavigationBack, "back"),
                prop(12, PropId::Inert, true),
                prop(13, PropId::NavigationKey, "2"),
                prop(13, PropId::NavigationPresentation, "modal"),
                children(1, [12]),
                children(12, [13]),
                children(13, 2..12),
            ],
        )
        .unwrap();
    let mut subject = Subject::with_host(kernel, &facts, Host::new(1).unwrap());
    assert!(!subject.walk(&facts).unwrap().inert(FIELD));
    let reference = subject
        .host
        .shown(
            subject.stamp.revision,
            subject.field.generation,
            Event::Text {
                node: FIELD,
                text: "x".into(),
            },
            &subject.kernel,
            &facts,
        )
        .unwrap();
    for _ in 0..2 {
        assert_eq!(subject.observe(&facts), Ok(Some(reference.clone())));
    }
}

#[test]
fn refused_composition_completion_retires_only_its_interaction() {
    let facts = Facts::default();
    let mut subject = Subject::new(scene(8), &facts);
    let value = edit(subject.stamp, subject.field.generation);
    let composition = |phase| Observation {
        kind: Observed::Composition as u32,
        phase: phase as u32,
        ..value
    };
    let send = |subject: &mut Subject, record| {
        subject.host.observed(record, b"x", &subject.kernel, &facts)
    };
    assert_eq!(send(&mut subject, composition(Phase::Began)), Ok(None));
    subject.apply(2, &[prop(1, PropId::Inert, true)]);
    assert_eq!(
        send(
            &mut subject,
            Observation {
                interaction: 2,
                ..composition(Phase::Completed)
            }
        ),
        Err(Verdict::Dropped)
    );
    let second = Observation {
        interaction: 2,
        ..value
    };
    subject.apply(
        3,
        &[Op::ClearProp {
            id: 1,
            prop: PropId::Inert,
        }],
    );
    assert_eq!(send(&mut subject, second), Err(Verdict::Dropped));
    subject.apply(4, &[prop(1, PropId::Inert, true)]);
    assert_eq!(
        send(&mut subject, composition(Phase::Completed)),
        Err(Verdict::Dropped)
    );
    subject.apply(
        5,
        &[Op::ClearProp {
            id: 1,
            prop: PropId::Inert,
        }],
    );
    assert_eq!(
        send(
            &mut subject,
            Observation {
                interaction: 2,
                ..value
            }
        ),
        Ok(Some(Event::Text {
            node: FIELD,
            text: "x".into()
        })),
    );
}

#[cfg(debug_assertions)]
#[test]
fn stale_cached_authored_inert_seed_disagrees_on_the_second_press() {
    stale_authored_inert(
        Facts {
            input_seed: Facts::STALE_AUTHORED_INERT,
            ..Facts::default()
        },
        [false, true],
    );
}

#[test]
fn dropped_composition_end_retires_active_interaction_across_admission_paths() {
    let facts = Facts::default();
    let composition =
        |stamp: Acknowledgement, generation: u32, phase: Phase, interaction: u32| Observation {
            kind: Observed::Composition as u32,
            phase: phase as u32,
            interaction,
            ..edit(stamp, generation)
        };
    let field_text = |subject: &Subject| {
        subject
            .walk(&facts)
            .unwrap()
            .tables()
            .sides
            .texts
            .get(&u64::from(FIELD))
            .map(|(_, text)| text.clone())
    };

    // (a) Prior revision drop retires the active composition; a future revision does not.
    {
        let mut kernel = scene(4);
        kernel
            .apply(0, 2, &[prop(FIELD, PropId::Value, "start")])
            .unwrap();
        let mut subject = Subject::new(kernel, &facts);
        assert_eq!(subject.host.acknowledge(subject.stamp), Verdict::Accepted);
        assert_eq!(
            subject.host.observed(
                composition(subject.stamp, subject.field.generation, Phase::Began, 1),
                b"x",
                &subject.kernel,
                &facts,
            ),
            Ok(None)
        );
        subject.apply(
            3,
            &[
                prop(FIELD, PropId::Value, "authored"),
                prop(4, PropId::AccessibilityLabel, "changed"),
            ],
        );
        let rev2 = publish(&mut subject.host, &subject.kernel, &facts);
        assert_eq!(subject.host.acknowledge(rev2), Verdict::Accepted);
        // A future revision does not retire the active composition.
        let future = Acknowledgement::new(rev2.session, rev2.revision + 1, rev2.generation);
        assert_eq!(
            subject.host.observed(
                composition(future, subject.field.generation, Phase::Completed, 1),
                b"x",
                &subject.kernel,
                &facts,
            ),
            Err(Verdict::Dropped)
        );
        assert_eq!(field_text(&subject).as_deref(), Some("start"));
        // Dropping the in-flight completion stamped with the prior revision retires it.
        assert_eq!(
            subject.host.observed(
                composition(subject.stamp, subject.field.generation, Phase::Completed, 1),
                b"x",
                &subject.kernel,
                &facts,
            ),
            Err(Verdict::Dropped)
        );
        assert_eq!(field_text(&subject).as_deref(), Some("authored"));
        let next = Observation {
            interaction: 2,
            ..edit(rev2, subject.field.generation)
        };
        assert_eq!(
            subject.host.observed(next, b"y", &subject.kernel, &facts),
            Ok(Some(Event::Text {
                node: FIELD,
                text: "y".into(),
            }))
        );
    }

    // (b) Disabled field drop retires the active composition.
    {
        let mut subject = Subject::new(scene(4), &facts);
        assert_eq!(subject.host.acknowledge(subject.stamp), Verdict::Accepted);
        assert_eq!(
            subject.host.observed(
                composition(subject.stamp, subject.field.generation, Phase::Began, 1),
                b"x",
                &subject.kernel,
                &facts,
            ),
            Ok(None)
        );
        subject.apply(2, &[prop(FIELD, PropId::Disabled, true)]);
        let rev2 = publish(&mut subject.host, &subject.kernel, &facts);
        assert_eq!(subject.host.acknowledge(rev2), Verdict::Accepted);
        assert_eq!(
            subject.host.observed(
                composition(rev2, subject.field.generation, Phase::Completed, 1),
                b"x",
                &subject.kernel,
                &facts,
            ),
            Err(Verdict::Dropped)
        );
        subject.apply(
            3,
            &[Op::ClearProp {
                id: FIELD,
                prop: PropId::Disabled,
            }],
        );
        let rev3 = publish(&mut subject.host, &subject.kernel, &facts);
        assert_eq!(subject.host.acknowledge(rev3), Verdict::Accepted);
        let next = Observation {
            interaction: 2,
            ..edit(rev3, subject.field.generation)
        };
        assert_eq!(
            subject.host.observed(next, b"y", &subject.kernel, &facts),
            Ok(Some(Event::Text {
                node: FIELD,
                text: "y".into(),
            }))
        );
    }

    // (c) pointer-events: none drop retires the active composition on native builds.
    #[cfg(exact_native)]
    {
        use exact_kernel::{StyleId, StyleProps, StyleValue};
        let mut subject = Subject::new(scene(4), &facts);
        assert_eq!(subject.host.acknowledge(subject.stamp), Verdict::Accepted);
        assert_eq!(
            subject.host.observed(
                composition(subject.stamp, subject.field.generation, Phase::Began, 1),
                b"x",
                &subject.kernel,
                &facts,
            ),
            Ok(None)
        );
        let set_pointer = |spelling: &str| {
            let mut style = StyleProps::default();
            style
                .set_dynamic(StyleId::PointerEvents, &StyleValue::Text(spelling.into()))
                .unwrap();
            style.written.set(StyleId::PointerEvents);
            Op::SetStyle {
                id: FIELD,
                patch: Box::new(style),
            }
        };
        subject.apply(2, &[set_pointer("none")]);
        let rev2 = publish(&mut subject.host, &subject.kernel, &facts);
        assert_eq!(subject.host.acknowledge(rev2), Verdict::Accepted);
        assert_eq!(
            subject.host.observed(
                Observation {
                    value_count: 0,
                    ..composition(rev2, subject.field.generation, Phase::Cancelled, 1)
                },
                b"",
                &subject.kernel,
                &facts,
            ),
            Err(Verdict::Dropped)
        );
        subject.apply(3, &[set_pointer("auto")]);
        let rev3 = publish(&mut subject.host, &subject.kernel, &facts);
        assert_eq!(subject.host.acknowledge(rev3), Verdict::Accepted);
        let next = Observation {
            interaction: 2,
            ..edit(rev3, subject.field.generation)
        };
        assert_eq!(
            subject.host.observed(next, b"y", &subject.kernel, &facts),
            Ok(Some(Event::Text {
                node: FIELD,
                text: "y".into(),
            }))
        );
    }

    // (d) Unpublishable sibling drop retires the active composition.
    {
        let mut subject = Subject::new(scene(4), &facts);
        assert_eq!(
            subject.host.observed(
                composition(subject.stamp, subject.field.generation, Phase::Began, 1),
                b"x",
                &subject.kernel,
                &facts,
            ),
            Ok(None)
        );
        subject.apply(
            2,
            &[prop(4, PropId::AccessibilityRole, "unknown-scene-role")],
        );
        assert_eq!(
            subject.host.observed(
                composition(subject.stamp, subject.field.generation, Phase::Completed, 1),
                b"x",
                &subject.kernel,
                &facts,
            ),
            Err(Verdict::Dropped)
        );
        subject.apply(
            3,
            &[Op::ClearProp {
                id: 4,
                prop: PropId::AccessibilityRole,
            }],
        );
        let next = Observation {
            interaction: 2,
            ..edit(subject.stamp, subject.field.generation)
        };
        assert_eq!(
            subject.host.observed(next, b"y", &subject.kernel, &facts),
            Ok(Some(Event::Text {
                node: FIELD,
                text: "y".into(),
            }))
        );
    }

    // (e) Temporary detachment without destruction retires the active composition.
    {
        let mut subject = Subject::new(scene(4), &facts);
        assert_eq!(
            subject.host.observed(
                composition(subject.stamp, subject.field.generation, Phase::Began, 1),
                b"x",
                &subject.kernel,
                &facts,
            ),
            Ok(None)
        );
        subject.apply(2, &[children(1, [BUTTON])]);
        assert_eq!(
            subject.host.observed(
                composition(subject.stamp, subject.field.generation, Phase::Cancelled, 1),
                b"x",
                &subject.kernel,
                &facts,
            ),
            Err(Verdict::Dropped)
        );
        subject.apply(3, &[children(1, [BUTTON, FIELD])]);
        let next = Observation {
            interaction: 2,
            ..edit(subject.stamp, subject.field.generation)
        };
        assert_eq!(
            subject.host.observed(next, b"y", &subject.kernel, &facts),
            Ok(Some(Event::Text {
                node: FIELD,
                text: "y".into(),
            }))
        );
    }

    // (f) Replay handoff clears stale composing state for the new presenter.
    {
        let mut subject = Subject::new(scene(4), &facts);
        assert_eq!(
            subject.host.observed(
                composition(subject.stamp, subject.field.generation, Phase::Began, 1),
                b"x",
                &subject.kernel,
                &facts,
            ),
            Ok(None)
        );
        subject.host.republish_after_replay();
        let rev2 = publish(&mut subject.host, &subject.kernel, &facts);
        let next = Observation {
            interaction: 2,
            ..edit(rev2, subject.field.generation)
        };
        assert_eq!(
            subject.host.observed(next, b"y", &subject.kernel, &facts),
            Ok(Some(Event::Text {
                node: FIELD,
                text: "y".into(),
            }))
        );
    }
}

#[test]
fn projected_scroll_admission_respects_publishability_and_refreshes_stale_stamps() {
    let scroller: Node = 4;
    let sibling: Node = 5;
    let mut kernel = scene(0);
    kernel
        .apply(
            0,
            2,
            &[
                create(scroller, NodeType::ScrollView),
                create(sibling, NodeType::View),
                children(1, [BUTTON, FIELD, scroller, sibling]),
            ],
        )
        .unwrap();
    let facts = Facts::default();
    let mut host = Host::publishing(1, exact_engine_host::RECEIPTS).unwrap();
    host.select_scroll_admission(false);
    host.retain_with(&kernel, &facts);
    let stamp = publish(&mut host, &kernel, &facts);
    let generation = kernel.node(scroller).unwrap().key.generation;
    let mut scroll_obs = Observation::new(
        stamp.session,
        stamp.revision,
        stamp.generation,
        scroller,
        generation,
        1,
        Observed::Scroll as u32,
        Phase::Changed as u32,
    );
    scroll_obs.value_count = 2;

    // Unpublishable sibling drops projected Observed::Scroll.
    kernel
        .apply(
            0,
            3,
            &[prop(
                sibling,
                PropId::AccessibilityRole,
                "unknown-scene-role",
            )],
        )
        .unwrap();
    host.retain_with(&kernel, &facts);
    assert_eq!(
        host.observed(scroll_obs, b"10", &kernel, &facts),
        Err(Verdict::Dropped)
    );
    kernel
        .apply(
            0,
            4,
            &[Op::ClearProp {
                id: sibling,
                prop: PropId::AccessibilityRole,
            }],
        )
        .unwrap();
    host.retain_with(&kernel, &facts);
    assert!(matches!(
        host.observed(scroll_obs, b"10", &kernel, &facts),
        Ok(Some(Event::Scroll { .. }))
    ));

    // Unretained PropId::Inert and forget_input_stamp refresh both scroll_input and observed(Scroll).
    kernel.apply(0, 5, &[prop(1, PropId::Inert, true)]).unwrap();
    assert!(!host.scroll_input(scroller, &kernel, &facts));
    assert_eq!(
        host.observed(scroll_obs, b"10", &kernel, &facts),
        Err(Verdict::Dropped)
    );
    kernel
        .apply(
            0,
            6,
            &[Op::ClearProp {
                id: 1,
                prop: PropId::Inert,
            }],
        )
        .unwrap();
    host.retain_with(&kernel, &facts);
    assert!(host.scroll_input(scroller, &kernel, &facts));
    kernel.apply(0, 7, &[prop(1, PropId::Inert, true)]).unwrap();
    host.forget_input_stamp();
    assert_eq!(
        host.observed(scroll_obs, b"10", &kernel, &facts),
        Err(Verdict::Dropped)
    );
    host.forget_input_stamp();
    assert!(!host.scroll_input(scroller, &kernel, &facts));
}

#[cfg(exact_native)]
#[test]
fn mounted_scroll_bindings_admits_observed_edits_in_active_modal_sheet() {
    let visits = [(1, "/".into()), (2, "/modal".into())];
    let facts = Facts {
        visits: &visits,
        ..Facts::default()
    };
    let mut kernel = scene(8);
    kernel
        .apply(
            0,
            2,
            &[
                create(12, NodeType::View),
                create(13, NodeType::View),
                prop(1, PropId::NavigationBack, "back"),
                prop(12, PropId::NavigationKey, "1"),
                prop(12, PropId::NavigationBack, "back"),
                prop(12, PropId::Inert, true),
                prop(13, PropId::NavigationKey, "2"),
                prop(13, PropId::NavigationPresentation, "modal"),
                children(1, [12]),
                children(12, [13]),
                children(13, 2..12),
            ],
        )
        .unwrap();
    let mut host = Host::unrouted(1, exact_engine_host::RECEIPTS).unwrap();
    host.select_scroll_bindings();
    host.select_scroll_admission(false);
    let mut subject = Subject::with_host(kernel, &facts, host);
    assert!(!subject.walk(&facts).unwrap().inert(FIELD));
    assert_eq!(
        subject.observe(&facts),
        Ok(Some(Event::Text {
            node: FIELD,
            text: "x".into(),
        }))
    );
}
