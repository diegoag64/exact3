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
