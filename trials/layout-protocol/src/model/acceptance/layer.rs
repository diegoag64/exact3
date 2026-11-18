use super::*;

#[test]
fn layer_measures_overlays_once_and_only_queries_sizing_for_intrinsics() {
    for n in [8, 64] {
        for stretch in [false, true] {
            let root = decode(
                &json!({
                    "id": "layer", "kind": "layer", "props": {"sizing": "sizing"},
                    "children": (0..n).map(|i| json!({
                        "id": if i == 1 { "sizing".to_owned() } else { format!("overlay-{i}") },
                        "kind": if i == 1 { "control" } else { "frame" },
                        "props": {
                            "size": [10, 6], "baselines": [2, null],
                            "min": [4, 4], "ideal": [10, 4], "max": [15, 5],
                            "align": if stretch { "stretch" } else { "start" }
                        },
                        "children": []
                    })).collect::<Vec<_>>()
                }),
                Direction::Ltr,
            );
            let offer = Offer {
                axis: Axis::Inline,
                definite: 20,
                cross: Range::up_to(Some(20)),
                context: context(&Value::Null, 0, &json!(1)),
            };
            for mode in [Mode::Development, Mode::Release] {
                let mut text = fixture_measurer();
                let mut pass = Pass::new(&root, &mut text, mode);
                let start = Instant::now();
                let fragment = pass.measure(offer).unwrap();
                assert_eq!(fragment.size, [20, 6]);
                assert_eq!(fragment.children.len(), n);
                for (child, placed) in root.children.iter().zip(&fragment.children) {
                    assert_eq!(placed.fragment.node, child.id);
                    assert_eq!(placed.offset, [0, 0]);
                    let expected = if child.id == "sizing" {
                        [20, 6]
                    } else if stretch {
                        [15, 5]
                    } else {
                        [10, 4]
                    };
                    assert_eq!(placed.fragment.size, expected);
                }
                #[cfg(debug_assertions)]
                {
                    println!(
                        "layer {mode:?} stretch={stretch} n={n} {:?}: {:?}",
                        start.elapsed(),
                        totals(pass.work())
                    );
                    let bound = if stretch { 4 } else { 3 };
                    check_layer_work(&root, pass.work(), bound).unwrap();
                    pass.repeat_child_question = true;
                    pass.measure(offer).unwrap();
                    let refusal = check_layer_work(&root, pass.work(), bound).unwrap_err();
                    assert!(refusal.contains(&format!("requests, limit {bound}")));
                    println!("{refusal}");
                    pass.repeat_child_question = false;
                }
                #[cfg(not(debug_assertions))]
                let _ = start;
                assert_eq!(
                    fragment.first,
                    Baseline {
                        distance: 2,
                        source: BaselineSource::Real
                    }
                );
                assert_eq!(fragment.last, synthetic(6));
                let q = Evaluate {
                    inline: offer.definite,
                    block: BlockQuestion::Range(offer.cross),
                    selection: Selection::Offered,
                    context: offer.context,
                };
                let dry = pass.evaluate(&root, q).unwrap();
                assert_eq!(dry.size, fragment.size.map(Some));
                assert_eq!(dry.first, Some(fragment.first));
                assert_eq!(dry.last, Some(fragment.last));
                #[cfg(debug_assertions)]
                {
                    assert_eq!(pass.work().at(&root).child_visits, n);
                    assert_eq!(totals(pass.work())[3], 0);
                    check_work(&root, pass.work(), None, 9).unwrap();
                }
                for cross in [Some(20), None] {
                    let answer = pass
                        .intrinsic(
                            &root,
                            Question {
                                axis: Axis::Block,
                                kind: Kind::Ideal,
                                cross,
                                context: offer.context,
                            },
                        )
                        .unwrap();
                    assert_eq!(answer.size, Some(6));
                    #[cfg(debug_assertions)]
                    for child in &root.children {
                        let work = pass.work().at(child);
                        let sizing = usize::from(child.id == "sizing");
                        assert_eq!(work.requests, sizing * (1 + usize::from(cross.is_none())));
                        assert_eq!(work.measurements, 0);
                    }
                }
            }
        }
    }
}

#[cfg(debug_assertions)]
fn check_layer_work(root: &Node, work: &Work, bound: usize) -> Check {
    assert_eq!(work.at(root).child_visits, root.children.len());
    for child in &root.children {
        let count = work.at(child);
        let limit = if child.id == "sizing" { 0 } else { bound };
        if count.requests > limit {
            return Err(format!(
                "layer {}: {} requests, limit {limit}",
                child.id, count.requests
            ));
        }
        assert_eq!(count.measurements, 1);
    }
    Ok(())
}

#[test]
fn a_layer_retries_after_an_overlay_refuses_its_offer() {
    let mut case = fixture("layer-center");
    let offer = offer(&case);
    for key in ["min", "ideal", "max"] {
        case["tree"]["children"][1]["props"][key][1] = json!("50%");
    }
    case["tree"]["children"][1]["source"] = json!("layout:2");
    let root = decode(&case["tree"], Direction::Ltr);
    for mode in [Mode::Development, Mode::Release] {
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&root, &mut text, mode);
        let refused = pass.measure(offer).unwrap_err();
        assert_eq!(refused.code, "percentage-needs-definite-base");
        assert_eq!(refused.node, "b");
        assert_eq!(refused.source.as_deref(), Some("layout:2"));
        #[cfg(debug_assertions)]
        assert_eq!(pass.work().at(&root.children[0]).measurements, 1);
        assert!(
            pass.answers.is_empty() && pass.evaluations.is_empty() && pass.text_metrics.is_empty()
        );
        assert!(!pass.provisional);
        let corrected = Offer {
            cross: Range::exact(20),
            ..offer
        };
        let retried = pass.measure(corrected).unwrap();
        let cold = Pass::new(&root, &mut text, mode)
            .measure(corrected)
            .unwrap();
        assert_eq!(retried, cold);
    }
}
