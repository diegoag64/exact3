use super::*;

#[cfg(debug_assertions)]
pub(super) fn children(axis: Axis, count: usize, stretch: bool) -> Node {
    let mut case = stack_case(axis, count, 0, stretch);
    for child in case["tree"]["children"].as_array_mut().unwrap() {
        child["kind"] = json!("text");
        child["props"] = json!({"text": "aa aa", "face": "mono-10"});
    }
    decode(&case["tree"], Direction::Ltr)
}

#[cfg(debug_assertions)]
#[test]
fn height_for_width_text_work_is_bounded() {
    let context = offer(&fixture("text-wrap")).context;
    for count in [8, 64] {
        for axis in Axis::ALL {
            for stretch in [false, true] {
                let root = children(axis, count, stretch);
                let inline = if axis == Axis::Inline {
                    20 * count as Length
                } else {
                    20
                };
                let input = if axis == Axis::Inline {
                    Offer {
                        axis,
                        definite: inline,
                        cross: Range::up_to(Some(30)),
                        context,
                    }
                } else {
                    Offer {
                        axis,
                        definite: 20 * count as Length,
                        cross: Range::up_to(Some(inline)),
                        context,
                    }
                };
                for mode in [Mode::Development, Mode::Release] {
                    let mut text = fixture_measurer();
                    let mut pass = Pass::new(&root, &mut text, mode);
                    let start = Instant::now();
                    let f = pass.measure(input).unwrap();
                    assert_eq!(f.children.len(), count);
                    let work = pass.work();
                    check_work(&root, work, None, 6).unwrap();
                    for child in &root.children {
                        let w = work.at(child);
                        assert_eq!(w.measurements, 1);
                        assert_eq!(w.text_calls, 4);
                    }
                    println!("text measure {axis:?} {mode:?} stretch={stretch} n={count} {:?}: {:?}, {} text calls",
                        start.elapsed(), totals(work), count * 4);
                }

                let mut text = fixture_measurer();
                let mut pass = Pass::new(&root, &mut text, Mode::Development);
                let start = Instant::now();
                let q = Question {
                    axis: Axis::Block,
                    kind: Kind::Ideal,
                    cross: Some(inline),
                    context,
                };
                let answer = pass.intrinsic(&root, q).unwrap();
                let expected = if axis == Axis::Inline {
                    20
                } else {
                    20 * count as Length
                };
                assert_eq!(answer.size, Some(expected));
                let work = pass.work();
                let limit = if axis == Axis::Inline { 4 } else { 2 };
                let mut calls = 0;
                for child in &root.children {
                    let w = work.at(child);
                    assert_eq!(w.requests, limit);
                    assert_eq!(w.measurements, 0);
                    assert!(w.text_calls <= 3);
                    calls += w.text_calls;
                }
                println!(
                    "text dry {axis:?} stretch={stretch} n={count} {:?}: {:?}, {calls} text calls",
                    start.elapsed(),
                    totals(work)
                );
            }
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn text_work_check_refuses_one_extra_parent_question_and_measurement() {
    let root = children(Axis::Block, 8, false);
    let input = Offer {
        axis: Axis::Block,
        definite: 160,
        cross: Range::up_to(Some(20)),
        context: offer(&fixture("text-wrap")).context,
    };
    for measure_twice in [false, true] {
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&root, &mut text, Mode::Development);
        pass.repeat_text_question = !measure_twice;
        pass.double_child_measurement = measure_twice;
        pass.measure(input).unwrap();
        let refusal = check_work(&root, pass.work(), None, 6).unwrap_err();
        println!("{refusal}");
        if measure_twice {
            assert!(refusal.ends_with("final measurements 2, limit 1 per selected node"));
        } else {
            assert!(refusal.contains("requests: 7") && refusal.ends_with("request limit 6"));
        }
    }
}

#[test]
fn provisional_text_reaches_ancestors_and_clears_on_the_next_pass() {
    struct Provisional {
        inner: exact_kernel::MonospaceMeasurer,
        pending: bool,
    }
    impl TextMeasurer for Provisional {
        fn measure(
            &mut self,
            q: &exact_kernel::TextMeasureRequest<'_>,
        ) -> exact_kernel::TextMetrics {
            exact_kernel::TextMetrics {
                pending: self.pending,
                ..self.inner.measure(q)
            }
        }
    }

    let case = fixture("alternating-height-for-width");
    let root = decode(&case["tree"], Direction::Ltr);
    let input = offer(&case);
    let question = Question {
        axis: Axis::Block,
        kind: Kind::Ideal,
        cross: Some(input.definite),
        context: input.context,
    };
    let mut text = Provisional {
        inner: fixture_measurer(),
        pending: true,
    };
    let mut pass = Pass::new(&root, &mut text, Mode::Development);
    assert!(pass.intrinsic(&root, question).unwrap().provisional);
    assert!(pass.measure(input).unwrap().provisional);
    let proposed = &mut Provisional {
        inner: fixture_measurer(),
        pending: false,
    };
    pass.text = proposed;
    let next = Context {
        environment: input.context.environment + 1,
        ..input.context
    };
    let settled = pass
        .measure(Offer {
            context: next,
            ..input
        })
        .unwrap();
    assert!(!settled.provisional);
    drop(pass);
    assert_eq!(
        settled,
        Pass::new(&root, &mut fixture_measurer(), Mode::Development)
            .measure(Offer {
                context: next,
                ..input
            })
            .unwrap()
    );
}

#[test]
fn fixture_check_refuses_using_emergency_breaks_for_min_content() {
    let case = fixture("text-break-word");
    let mut root = decode(&case["tree"], Direction::Ltr);
    for mode in [Mode::Development, Mode::Release] {
        check_case(&case, &root, mode).unwrap();
    }
    let Builtin::Text(text) = &mut root.builtin else {
        unreachable!()
    };
    text.paragraph.overflow_wrap = exact_kernel::OverflowWrap::Anywhere;
    for mode in [Mode::Development, Mode::Release] {
        let refusal = check_case(&case, &root, mode).unwrap_err();
        assert!(
            refusal.contains("inline minimum r: actual 10, expected 40"),
            "{refusal}"
        );
        println!("{refusal}");
    }
}

#[test]
fn text_measures_in_the_pass_quantum_and_keeps_clamped_baselines() {
    let case = fixture("text-wrap");
    let root = decode(&case["tree"], Direction::Ltr);
    let input = Offer {
        axis: Axis::Inline,
        definite: 20 * 64,
        cross: Range::up_to(Some(5 * 64)),
        context: Context {
            quantum: Ratio {
                numerator: 1,
                denominator: 64,
            },
            ..offer(&case).context
        },
    };
    for mode in [Mode::Development, Mode::Release] {
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&root, &mut text, mode);
        let f = pass.measure(input).unwrap();
        assert_eq!(f.size, [20 * 64, 5 * 64]);
        assert_eq!(f.visible_overflow.end, [20 * 64, 20 * 64]);
        assert_eq!([f.first.distance, f.last.distance], [8 * 64, 18 * 64]);
        super::baselines::check_range(&mut pass, &root, &f).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn frames_reuse_the_inline_triple_for_text_without_an_assigned_width() {
    let case = fixture("text-wrap");
    let input = Offer {
        axis: Axis::Block,
        definite: 20,
        cross: Range::up_to(Some(70)),
        context: offer(&case).context,
    };
    let question = Question {
        axis: Axis::Block,
        kind: Kind::Ideal,
        cross: None,
        context: input.context,
    };
    for count in [8, 64] {
        let frames: Vec<_> = (0..count)
            .map(|index| {
                let frame = json!({
                    "id": format!("frame-{index}"), "kind": "frame", "props": {},
                    "children": [case["tree"]],
                });
                decode(&frame, Direction::Ltr)
            })
            .collect();
        for mode in [Mode::Development, Mode::Release] {
            for seeded in [false, true] {
                let start = Instant::now();
                let mut counts = [0; 4];
                let mut final_work = [0; 4];
                for frame in &frames {
                    let child = &frame.children[0];
                    let mut text = fixture_measurer();
                    let mut pass = Pass::new(frame, &mut text, mode);
                    pass.repeat_text_question = seeded;
                    let f = pass.measure(input).unwrap();
                    assert_eq!(f.size, [50, 20]);
                    assert_eq!(f.children[0].fragment.size, [50, 10]);
                    let work = pass.work().at(child);
                    assert_eq!(work.measurements, 1);
                    counts[0] += work.requests;
                    counts[1] += work.text_calls;
                    for (sum, count) in final_work.iter_mut().zip(totals(pass.work())) {
                        *sum += count;
                    }
                    assert_frame_text_limit(frame, &pass, seeded);
                    let dry = pass.intrinsic(frame, question).unwrap();
                    assert_eq!(dry.size, Some(10));
                    let work = pass.work().at(child);
                    assert_eq!(work.measurements, 0);
                    counts[2] += work.requests;
                    counts[3] += work.text_calls;
                    assert_frame_text_limit(frame, &pass, seeded);
                }
                assert_eq!(
                    counts,
                    [
                        if seeded { 9 } else { 6 } * count,
                        4 * count,
                        if seeded { 9 } else { 6 } * count,
                        3 * count
                    ]
                );
                let questions = if seeded { 9 } else { 6 } * count;
                assert_eq!(final_work, [questions, questions, 0, 2 * count]);
                println!(
                    "frame text {mode:?} n={count} seeded={seeded} {:?}: final {final_work:?}, probes {counts:?}",
                    start.elapsed()
                );
            }
        }
    }
}

#[cfg(debug_assertions)]
fn assert_frame_text_limit(frame: &Node, pass: &Pass<'_, '_>, seeded: bool) {
    let checked = check_work(frame, pass.work(), None, 6);
    if seeded {
        let refusal = checked.unwrap_err();
        assert!(refusal.contains("requests: 9") && refusal.ends_with("request limit 6"));
    } else {
        checked.unwrap();
    }
}
