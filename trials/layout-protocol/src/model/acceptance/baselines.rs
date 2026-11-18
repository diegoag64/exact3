use super::*;

pub(super) fn check_query<'a>(pass: &mut Pass<'a, '_>, node: &'a Node, record: &Value) -> Check {
    let request = Evaluate {
        inline: integer(&record["inline"]),
        block: BlockQuestion::Kind(kind(string(&record["block"]))),
        context: context(
            &record["percent"],
            record["environment"].as_u64().unwrap(),
            &record["quantum"],
        ),
        selection: match string(&record["selection"]) {
            "intrinsic" => Selection::Intrinsic,
            "offered" => Selection::Offered,
            other => panic!("unknown selection {other}"),
        },
    };
    let start = Instant::now();
    let value = pass
        .evaluate(node, request)
        .map_err(|error| format!("{error:?}"))?;
    let mut errors = compare_query(&value, record);
    #[cfg(debug_assertions)]
    {
        let work = pass.work();
        println!(
            "dry {request:?} {} {:?}: {:?}",
            node.id,
            start.elapsed(),
            work.0
        );
        equal(
            "dry measurements",
            &json!(totals(work)[3]),
            &record["measurements"],
            &mut errors,
        );
        if let Err(error) = check_work(node, work, None, 9) {
            errors.push(error);
        }
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = start;
        let _ = &mut errors;
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!("{} {request:?}: {}", node.id, errors.join("; ")))
    }
}

fn compare_query(value: &Evaluation, expected: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    equal(
        "dry size",
        &json!(value.size),
        &expected["size"],
        &mut errors,
    );
    let baselines = value
        .first
        .zip(value.last)
        .map(|(first, last)| baseline_pair(first, last));
    equal(
        "dry baselines",
        &json!(baselines),
        &expected["baselines"],
        &mut errors,
    );
    errors
}

pub(super) fn check_range<'a>(
    pass: &mut Pass<'a, '_>,
    root: &'a Node,
    fragment: &Fragment,
) -> Check {
    let request = Evaluate {
        inline: fragment.offer.definite,
        block: BlockQuestion::Range(fragment.offer.cross),
        context: fragment.offer.context,
        selection: Selection::Offered,
    };
    let dry = pass
        .evaluate(root, request)
        .map_err(|error| format!("{error:?}"))?;
    let actual = (
        dry.size,
        dry.first,
        dry.last,
        dry.provisional,
        dry.diagnostics,
    );
    let expected = (
        fragment.size.map(Some),
        Some(fragment.first),
        Some(fragment.last),
        fragment.provisional,
        fragment.diagnostics.clone(),
    );
    if actual != expected {
        return Err(format!(
            "dry range {request:?}: actual {actual:?}, expected {expected:?}"
        ));
    }
    #[cfg(debug_assertions)]
    check_work(root, pass.work(), None, 9)?;
    Ok(())
}

#[test]
fn fixture_check_refuses_losing_the_real_last_baseline() {
    let case = fixture("frame-nested-height-for-width");
    let root = decode(&case["tree"], Direction::Ltr);
    let a = lookup(&root, "a").unwrap();
    let query = &case["queries"][0];
    let request = Evaluate {
        inline: 10,
        block: BlockQuestion::Kind(Kind::Ideal),
        context: context(&query["percent"], 1, &query["quantum"]),
        selection: Selection::Intrinsic,
    };
    for mode in [Mode::Development, Mode::Release] {
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&root, &mut text, mode);
        let mut dry = pass.evaluate(a, request).unwrap();
        assert!(compare_query(&dry, query).is_empty());
        dry.last = dry.first;
        let errors = compare_query(&dry, query);
        assert_eq!(
            errors,
            ["dry baselines: actual [8,8,\"real\"], expected [8,18,\"real\"]"]
        );
        println!("{errors:?}");
    }
}

#[cfg(debug_assertions)]
#[test]
fn baseline_group_work_at_two_child_counts() {
    for count in [8, 64] {
        for mixed in [false, true] {
            let mut root = super::text::children(Axis::Inline, count, false);
            let Builtin::Row(style) = &mut root.builtin else {
                unreachable!()
            };
            style.align = Align::FirstBaseline;
            if mixed {
                for (i, child) in root.children.iter_mut().enumerate() {
                    child.align_self =
                        [None, Some(Align::LastBaseline), Some(Align::Stretch)][i % 3];
                }
            }
            let input = Offer {
                axis: Axis::Inline,
                definite: 20 * count as Length,
                cross: Range::up_to(None),
                context: offer(&fixture("text-wrap")).context,
            };
            for mode in [Mode::Development, Mode::Release] {
                let mut text = fixture_measurer();
                let mut pass = Pass::new(&root, &mut text, mode);
                let start = Instant::now();
                let f = pass.measure(input).unwrap();
                assert_eq!(f.size[1], 20);
                check_work(&root, pass.work(), None, 6).unwrap();
                for child in &root.children {
                    let w = pass.work().at(child);
                    let stretch = child.align_self == Some(Align::Stretch);
                    assert_eq!(w.evaluations, if stretch { 0 } else { 2 });
                    assert_eq!(w.requests, if stretch { 6 } else { 5 });
                    assert_eq!(w.text_calls, 4);
                }
                println!(
                    "baseline final {mode:?} n={count} mixed={mixed} {:?}, {:?}, {} text calls",
                    start.elapsed(),
                    totals(pass.work()),
                    count * 4
                );
                let start = Instant::now();
                check_range(&mut pass, &root, &f).unwrap();
                for child in &root.children {
                    let w = pass.work().at(child);
                    let stretch = child.align_self == Some(Align::Stretch);
                    assert_eq!(w.evaluations, if stretch { 1 } else { 3 });
                    assert_eq!(w.requests, if stretch { 7 } else { 6 });
                    assert_eq!(w.measurements, 0);
                    assert_eq!(w.text_calls, 4);
                }
                println!(
                    "baseline dry {mode:?} n={count} mixed={mixed} {:?}, {:?}, {} text calls",
                    start.elapsed(),
                    totals(pass.work()),
                    count * 4
                );
            }
        }
    }
}

#[test]
fn invalid_dry_range_refuses_without_affecting_the_next_layout() {
    let case = fixture("baseline-row");
    let root = decode(&case["tree"], Direction::Ltr);
    let input = offer(&case);
    let invalid = Evaluate {
        inline: input.definite,
        block: BlockQuestion::Range(Range {
            lower: 20,
            upper: Some(10),
        }),
        context: input.context,
        selection: Selection::Offered,
    };
    for mode in [Mode::Development, Mode::Release] {
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&root, &mut text, mode);
        assert_eq!(
            pass.evaluate(&root, invalid).unwrap_err().code,
            "invalid-range"
        );
        #[cfg(debug_assertions)]
        assert!(pass.work().0.is_empty());
        let f = pass.measure(input).unwrap();
        assert_eq!(
            f,
            Pass::new(&root, &mut fixture_measurer(), mode)
                .measure(input)
                .unwrap()
        );
        check_range(&mut pass, &root, &f).unwrap();
    }
}
