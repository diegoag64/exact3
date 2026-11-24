use super::*;
#[test]
fn synchronous_resource_boot_uses_the_release_and_deliver_path() {
    let mut case = crate::explore(
        "boot-answer",
        include_str!("../../corpus/shell/boot-answer.contract"),
        None,
    )
    .case;
    case.events.clear();
    let plan = crate::compile(&case).unwrap();
    let (runner, _) = observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
    let shell = execute(&plan, &case).unwrap();
    assert!(differing_fields(&runner, &shell).is_empty());
    let mut missing_delivery = shell.clone();
    let answer = missing_delivery
        .iter_mut()
        .find(|l| l.starts_with("resource answer "))
        .unwrap();
    *answer = "resource answer {n0000000000000000}".into();
    assert!(!differing_fields(&runner, &missing_delivery).is_empty());
}

#[test]
fn formatting_uses_the_runner_capability() {
    let source =
        "component App\n  derive fixed = (1).toFixed(2)\n  view\n    text fixed testId=\"fixed\"\n";
    let case = crate::explore("format", source, None).case;
    let plan = crate::compile(&case).unwrap();
    let (runner, _) = observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
    let shell = execute(&plan, &case).unwrap();
    assert!(differing_fields(&runner, &shell).is_empty());
    let mut absent = shell.clone();
    absent.retain(|l| !l.starts_with("derive fixed "));
    assert!(!differing_fields(&runner, &absent).is_empty());
}

#[test]
fn change_input_uses_the_runner_control_payload() {
    let source = "component App\n  state n = 0\n  action set(v: number)\n    n = v\n  view\n    input type=\"range\" min=0 max=10 step=2 value=n change=set testId=\"range\" aria-label=\"Range\"\n";
    let mut case = crate::explore("control", source, None).case;
    case.events = vec![Event::Type("range".into(), "5".into())];
    let plan = crate::compile(&case).unwrap();
    let (runner, _) = observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
    let shell = execute(&plan, &case).unwrap();
    assert!(differing_fields(&runner, &shell).is_empty());
    let mut unsanitized = shell.clone();
    *unsanitized
        .iter_mut()
        .rev()
        .find(|l| l.starts_with("slot n "))
        .unwrap() = "slot n n4014000000000000".into();
    assert!(!differing_fields(&runner, &unsanitized).is_empty());
}

#[test]
fn observation_keeps_instance_derives_in_their_scope() {
    let case = crate::explore(
        "instance",
        include_str!("../../corpus/components/deep-derive.contract"),
        None,
    )
    .case;
    let plan = crate::compile(&case).unwrap();
    let (runner, _) = observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
    let shell = execute(&plan, &case).unwrap();
    assert!(differing_fields(&runner, &shell).is_empty());
    let mut leaked = shell.clone();
    leaked.push("derive instance n0000000000000000".into());
    assert!(!differing_fields(&runner, &leaked).is_empty());
}

#[test]
fn assigned_send_agrees_and_a_late_answer_is_refused() {
    let scripts =
        crate::corpus(&[crate::leanrun::project().join("corpus/shell/assigned-send.contract")])
            .unwrap()
            .0;
    for script in scripts {
        let case = script.case;
        let plan = crate::compile(&case).unwrap();
        let (runner, _) = observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
        let shell = execute(&plan, &case).unwrap();
        assert!(differing_fields(&runner, &shell).is_empty());
        let mut late = shell.clone();
        *late
            .iter_mut()
            .rev()
            .find(|l| l.starts_with("slot answer "))
            .unwrap() = "slot answer some(n0000000000000000)".into();
        assert!(!differing_fields(&runner, &late).is_empty());
    }
}

#[test]
fn comparison_refuses_reordered_observations() {
    let original: Vec<String> = vec!["slot a 1".into(), "slot b 2".into()];
    let swapped = vec![original[1].clone(), original[0].clone()];
    assert_eq!(differing_fields(&original, &swapped), ["order"]);
}

#[test]
fn acceptance_compares_every_observation_field() {
    let source = "component App\n  state n = 0\n  action inc\n    n = n + 1\n  view\n    button `${n}` press=inc testId=\"inc\"\n";
    let case = crate::explore("counter", source, None).case;
    let plan = crate::compile(&case).unwrap();
    let (expected, _) = observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
    let actual = execute(&plan, &case).unwrap();
    assert!(differing_fields(&actual, &expected).is_empty());
    for i in 0..actual.len() {
        let mut seeded = actual.clone();
        seeded[i].push_str(" wrong");
        assert!(
            !differing_fields(&seeded, &expected).is_empty(),
            "field {i} escaped comparison"
        );
    }
}

#[cfg(test)]
#[test]
fn dispatch_record_names_the_selected_handler_and_payload_refusal() {
    let source = "component App\n  state value = \"\"\n  action edit(v: string)\n    value = v\n  view\n    input type=\"date\" input=edit testId=\"edit\" aria-label=\"Edit\"\n";
    let case = crate::explore("dispatch", source, None).case;
    let plan = crate::compile(&case).unwrap();
    let mut shell = Shell::with_sources(plan, 1, Box::new(|_, _| unreachable!())).unwrap();
    shell.open("/").unwrap();
    let Answered::Node(Some(node)) = shell
        .sync(Question::Find {
            test_id: "edit".into(),
        })
        .unwrap()
    else {
        panic!("input mounted")
    };
    shell.post(exact_engine_api::Event::Text {
        node,
        text: "bad".into(),
    });
    assert_eq!(shell.run(), Verdict::CommitRefused);
    let record = shell
        .input_at(shell.turns(0).last().unwrap().index)
        .unwrap();
    assert_eq!(record.handler.as_deref(), Some("edit"));
    assert_eq!(
        record.refused_at,
        Some(exact_engine_shell::InputStage::Payload)
    );
}

#[test]
fn refusing_payload_does_not_invent_a_handler_run() {
    let source = "component App\n  state value = \"\"\n  action edit(v: string)\n    value = v\n  view\n    input type=\"date\" input=edit testId=\"edit\" aria-label=\"Edit\"\n";
    let mut case = crate::explore("dispatch", source, None).case;
    case.events = vec![Event::Type("edit".into(), "bad".into())];
    let plan = crate::compile(&case).unwrap();
    let (expected, _) = observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
    let actual = execute(&plan, &case).unwrap();
    assert!(differing_fields(&expected, &actual).is_empty());
    let mut seed = actual.clone();
    seed.push("ran handler edit refused".into());
    assert!(!differing_fields(&expected, &seed).is_empty());
}

#[test]
fn census_refuses_a_shell_transition_mutation_and_accepts_improvement() {
    let source = "component App\n  state n = 0\n  action inc\n    n = n + 1\n  view\n    button `${n}` press=inc testId=\"inc\"\n";
    let case = crate::explore("floor", source, None).case;
    let plan = crate::compile(&case).unwrap();
    let (expected, _) = observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
    let floor = Census {
        agree: 1,
        ..Census::default()
    };
    let measure = |p: &Plan| {
        if differing_fields(&expected, &execute(p, &case).unwrap()).is_empty() {
            floor
        } else {
            Census {
                differ: 1,
                ..Census::default()
            }
        }
    };
    assert!(measure(&plan).failures(&floor).is_empty());
    let mut seed = plan.clone();
    seed.actions[0].body = seed.slots[0].init;
    assert!(!measure(&seed).failures(&floor).is_empty());
    assert!(floor
        .failures(&Census {
            differ: 1,
            ..Census::default()
        })
        .is_empty());
    assert_eq!(
        Census {
            outside: 1,
            refused: 1,
            ..Census::default()
        }
        .failures(&floor)
        .len(),
        3
    );
}

#[test]
fn command_intents_agree_in_order_and_only_after_acceptance() {
    for path in [
        "actions/commands.contract",
        "actions/play-sound.contract",
        "actions/send-midi.contract",
        "actions/set-mode/app.contract",
    ] {
        let scripts = crate::corpus(&[crate::leanrun::project().join("corpus").join(path)])
            .unwrap()
            .0;
        for script in scripts {
            let case = script.case;
            let plan = crate::compile(&case).unwrap();
            let (expected, _) =
                observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
            let actual = execute(&plan, &case).unwrap();
            assert!(
                differing_fields(&expected, &actual).is_empty(),
                "{}",
                case.name
            );
            let mut omitted = actual.clone();
            omitted.retain(|l| !l.starts_with("command "));
            if omitted != actual {
                assert!(!differing_fields(&expected, &omitted).is_empty());
            }
        }
    }
}

#[test]
fn clock_input_keeps_idle_views_and_reads_the_event_time() {
    for path in [
        "edge/action-body-now.contract",
        "edge/handler-arg-now.contract",
        "edge/body-reads-clock-derive.contract",
        "timers/derive-now.contract",
        "timers/view-now.contract",
        "components/prop-event-time.contract",
    ] {
        for script in crate::corpus(&[crate::leanrun::project().join("corpus").join(path)])
            .unwrap()
            .0
        {
            let case = script.case;
            let plan = crate::compile(&case).unwrap();
            let (expected, _) =
                observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
            let actual = execute(&plan, &case).unwrap();
            assert!(
                differing_fields(&expected, &actual).is_empty(),
                "{}",
                case.name
            );
            let mut stale = actual.clone();
            stale
                .iter_mut()
                .filter(|l| {
                    l.starts_with("slot ") || l.starts_with("derive ") || l.starts_with("view ")
                })
                .for_each(|l| l.push_str(" stale"));
            assert!(!differing_fields(&expected, &stale).is_empty());
        }
    }
}

#[test]
fn handler_arguments_use_the_runner_boundary_validation() {
    for script in
        crate::corpus(&[crate::leanrun::project().join("corpus/edge/argument-nonfinite.contract")])
            .unwrap()
            .0
    {
        let case = script.case;
        let plan = crate::compile(&case).unwrap();
        let (expected, _) =
            observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
        let actual = execute(&plan, &case).unwrap();
        assert!(differing_fields(&expected, &actual).is_empty());
        let mut seeded = actual.clone();
        if let Some(line) = seeded.iter_mut().find(|l| l.as_str() == "outcome refused") {
            *line = "outcome ok".into();
        }
        assert!(!differing_fields(&expected, &seeded).is_empty());
    }
}

#[test]
fn continuations_and_queue_heads_run_on_their_own_landing() {
    for path in [
        "mutations/then.contract",
        "mutations/then-chain.contract",
        "shell/queue.contract",
        "trace/queue.contract",
    ] {
        for script in crate::corpus(&[crate::leanrun::project().join("corpus").join(path)])
            .unwrap()
            .0
        {
            let case = script.case;
            let plan = crate::compile(&case).unwrap();
            let (expected, _) =
                observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
            let actual = execute(&plan, &case).unwrap();
            assert!(
                differing_fields(&expected, &actual).is_empty(),
                "{}",
                case.name
            );
            let mut seed = actual.clone();
            seed.retain(|l| !l.starts_with("ran then ") && !l.starts_with("ran queue "));
            assert!(!differing_fields(&expected, &seed).is_empty());
        }
    }
}

#[test]
fn a_refused_boot_reply_cannot_agree_with_its_placeholder() {
    let source = "component App\n  resource answer = read() as shape number else empty()\n  derive valid = pending(answer) ? 1 : 1 / answer\n  view\n    text `${valid}` testId=\"valid\"\n";
    let mut case = crate::explore("refused-boot", source, None).case;
    case.events.clear();
    let plan = crate::compile(&case).unwrap();
    // Pin the synchronous answer to the placeholder, independent of the oracle seed.
    case.seed = (0..1_000).find(|seed| {
        case.seed = Some(*seed);
        Oracle::for_case(&plan, &case).query("read", &[]).unwrap() == exact_plan::Value::Number(0.)
    });
    assert!(
        case.seed.is_some(),
        "the negative fixture needs a zero answer"
    );
    let mut shell = Shell::with_sources(
        plan.clone(),
        1,
        Box::new(|_, _| Ok(exact_runner::Request::get("oracle:0"))),
    )
    .unwrap();
    shell.open("/").unwrap();
    let mut placeholder = vec!["== boot".into(), "outcome ok".into()];
    state(&mut shell, &plan, &mut placeholder);
    let actual = execute(&plan, &case).unwrap();
    assert!(!differing_fields(&placeholder, &actual).is_empty());
    assert!(actual.iter().any(|l| l == "outcome refused"));
}

#[test]
fn nonfinite_owned_initializer_agrees_after_its_refusal() {
    let scripts =
        crate::corpus(&[crate::leanrun::project().join("corpus/edge/row-init-nonfinite.contract")])
            .unwrap()
            .0;
    for script in scripts {
        let case = script.case;
        let plan = crate::compile(&case).unwrap();
        let (expected, _) =
            observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
        let actual = execute(&plan, &case).unwrap();
        assert!(declared_law(&case.name).unwrap().is_none());
        assert!(actual.iter().any(|l| l == "outcome refused"));
        assert_eq!(differing_fields(&expected, &actual), Vec::<String>::new());
    }
}

#[test]
fn first_mount_initializers_match_separate_runner_deliveries() {
    let scripts =
        crate::corpus(&[crate::leanrun::project().join("corpus/rows/row-state.contract")])
            .unwrap()
            .0;
    for script in scripts {
        let case = script.case;
        let plan = crate::compile(&case).unwrap();
        let actual = execute(&plan, &case).unwrap();
        assert_eq!(initializers::check(&plan, &case, &actual), Ok(true));
        assert_eq!(
            declared_law(&case.name).unwrap().is_some(),
            case.name.ends_with("rows keep their own state")
        );
        for i in 0..actual.len() {
            if actual[i].starts_with('#') {
                continue;
            }
            let mut seed = actual.clone();
            seed[i].push_str(" wrong");
            assert!(
                initializers::check(&plan, &case, &seed).is_err(),
                "observation {i}"
            );
        }
    }
}

#[test]
fn url_regressions_follow_the_definition_and_refuse_transition_seeds() {
    for path in [
        "routes/fragment.contract",
        "routes/location-values.contract",
    ] {
        for script in crate::corpus(&[crate::leanrun::project().join("corpus").join(path)])
            .unwrap()
            .0
        {
            let case = script.case;
            let plan = crate::compile(&case).unwrap();
            let (expected, _) =
                observe::run(plan.clone(), Oracle::for_case(&plan, &case), &case.events);
            let actual = execute(&plan, &case).unwrap();
            assert!(
                differing_fields(&expected, &actual).is_empty(),
                "{}",
                case.name
            );
            let mut seed = plan.clone();
            seed.actions[0].body = seed.slot(seed.router.unwrap()).init;
            let wrong_transition = execute(&seed, &case).unwrap();
            assert!(
                !differing_fields(&expected, &wrong_transition).is_empty(),
                "{}: navigation transition seed escaped",
                case.name
            );
        }
    }
}

#[test]
fn url_typed_links_compare_declared_refusals_and_every_later_field() {
    let mut cases = Vec::new();
    for path in ["routes/params.contract", "routes/tabs.contract"] {
        cases.extend(
            crate::corpus(&[crate::leanrun::project().join("corpus").join(path)])
                .unwrap()
                .0
                .into_iter()
                .map(|s| s.case)
                .filter(|c| {
                    declared_law(&c.name).unwrap().as_deref() == Some("typed-link-admission")
                }),
        );
    }
    assert_eq!(cases.len(), 3);
    for case in cases {
        let plan = crate::compile(&case).unwrap();
        let actual = execute(&plan, &case).unwrap_or_else(|e| vec![format!("adapter error: {e}")]);
        assert_eq!(
            urls::check(&plan, &case, &actual),
            Ok(true),
            "{}",
            case.name
        );
        let mut fields = std::collections::BTreeSet::new();
        for i in (0..actual.len()).rev() {
            if actual[i].starts_with('#')
                || !fields.insert(actual[i].split_whitespace().next().unwrap())
            {
                continue;
            }
            let mut seed = actual.clone();
            seed[i].push_str(" wrong");
            assert!(
                urls::check(&plan, &case, &seed).is_err(),
                "{} field {i}",
                case.name
            );
        }
    }
}

#[test]
fn the_corpus_bounds_refuse_new_names_even_when_counts_shrink() {
    const DIFFER: &str =
        "corpus/routes/entry-negative-id.contract: an entry with a negative id refuses at boot";
    const OUTSIDE: &str = "corpus/timers/input-budget.contract: a press shares one firing budget across a change task and its replies";
    let floor: toml::Value =
        toml::from_str(include_str!("../../../engine/shell/census.toml")).unwrap();
    let row = &floor["corpus"];
    let bound = Census::read(row).unwrap();
    assert!(bound.failures(&bound).is_empty());
    let mut cases = CaseLists {
        differ: vec![(DIFFER.into(), vec!["view".into()])],
        outside: vec![(OUTSIDE.into(), "timers and sequences")],
    };
    assert!(cases.failures(row).unwrap().is_empty());
    cases.differ[0].0 = "a new difference".into();
    cases.outside[0].0 = "a new outside case".into();
    assert_eq!(
        cases.failures(row).unwrap(),
        [
            "DIFFER a new difference: view",
            "OUTSIDE-SHELL a new outside case: the shell has no timers and sequences",
        ]
    );
    cases.differ[0] = (DIFFER.into(), vec!["Lean/runner".into()]);
    cases.outside[0] = (OUTSIDE.into(), "persistent store");
    assert_eq!(
        cases.failures(row).unwrap(),
        [
            format!("DIFFER {DIFFER}: Lean/runner"),
            format!("OUTSIDE-SHELL {OUTSIDE}: the shell has no persistent store"),
        ]
    );
    assert!(CaseLists::default().failures(row).unwrap().is_empty());
}
