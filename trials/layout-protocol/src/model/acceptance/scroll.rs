use super::*;

#[test]
fn scroll_work_is_bounded_in_both_directions() {
    check_case(
        &fixture("scroll-viewport"),
        &decode(&fixture("scroll-viewport")["tree"], Direction::Ltr),
        Mode::Development,
    )
    .unwrap();
    for axis in Axis::ALL {
        for n in [8, 64] {
            let root = decode(
                &json!({
                    "id": "viewport", "kind": "scroll", "props": {"axis": axis_name(axis)},
                    "children": [stack_case(axis, n, 0, false)["tree"]]
                }),
                Direction::Ltr,
            );
            let offer = Offer {
                axis,
                definite: 20,
                cross: Range::up_to(Some(20)),
                context: context(&Value::Null, 0, &json!(1)),
            };
            for mode in [Mode::Development, Mode::Release] {
                let mut text = fixture_measurer();
                let mut pass = Pass::new(&root, &mut text, mode);
                let start = Instant::now();
                let fragment = pass.measure(offer).unwrap();
                assert_eq!(fragment.children[0].fragment.children.len(), n);
                assert_eq!(fragment.size[axis.index()], 20);
                assert_eq!(fragment.visible_overflow.end, fragment.size);
                #[cfg(debug_assertions)]
                {
                    let bound = if axis == Axis::Inline { 2 } else { 1 };
                    println!(
                        "scroll {axis:?} {mode:?} n={n} {:?}: {:?}",
                        start.elapsed(),
                        totals(pass.work())
                    );
                    check_scroll_work(&root, pass.work(), bound).unwrap();
                    let requests = if axis == Axis::Inline {
                        9 * n + 2
                    } else {
                        6 * n + 1
                    };
                    assert_eq!(totals(pass.work())[0], requests);
                    pass.repeat_child_question = true;
                    pass.measure(offer).unwrap();
                    let refusal = check_scroll_work(&root, pass.work(), bound).unwrap_err();
                    assert!(refusal.contains(&format!("requests, limit {bound}")));
                    println!("{refusal}");
                    pass.repeat_child_question = false;
                }
                #[cfg(not(debug_assertions))]
                let _ = start;
                let q = Question {
                    axis: Axis::Block,
                    kind: Kind::Ideal,
                    cross: None,
                    context: offer.context,
                };
                let height = pass.intrinsic(&root, q).unwrap().size;
                let dry = pass
                    .evaluate(
                        &root,
                        Evaluate {
                            inline: fragment.size[0],
                            block: BlockQuestion::Kind(Kind::Ideal),
                            selection: Selection::Intrinsic,
                            context: offer.context,
                        },
                    )
                    .unwrap();
                assert_eq!(dry.size[1], height);
                #[cfg(debug_assertions)]
                {
                    assert_eq!(totals(pass.work())[3], 0);
                    assert!(pass.work().at(&root.children[0]).requests <= 2);
                    check_work(&root, pass.work(), None, 9).unwrap();
                }
            }
        }
    }
}

#[cfg(debug_assertions)]
fn check_scroll_work(root: &Node, work: &Work, bound: usize) -> Check {
    let content = &root.children[0];
    let count = work.at(content);
    if count.requests > bound {
        return Err(format!(
            "scroll content: {} requests, limit {bound}",
            count.requests
        ));
    }
    assert_eq!(count.measurements, 1);
    for child in &content.children {
        assert_eq!(work.at(child).measurements, 1);
    }
    check_work(root, work, None, 9)
}

fn fixture_node<'a>(tree: &'a Value, id: &str) -> Option<&'a Value> {
    if tree["id"] == id {
        Some(tree)
    } else {
        tree["children"]
            .as_array()?
            .iter()
            .find_map(|node| fixture_node(node, id))
    }
}

fn placement<'a>(
    parent: &'a Fragment,
    origin: Size,
    id: &str,
) -> Option<(&'a Fragment, Size, Size)> {
    for child in &parent.children {
        let offset = [origin[0] + child.offset[0], origin[1] + child.offset[1]];
        if child.fragment.node == id {
            return Some((parent, origin, offset));
        }
        if let Some(result) = placement(&child.fragment, offset, id) {
            return Some(result);
        }
    }
    None
}

pub(super) fn check_presentation(case: &Value, tree: &Node, fragment: &Fragment) -> Check {
    let Builtin::Scroll { axis, .. } = tree.builtin else {
        return Ok(());
    };
    let mut failures = Vec::new();
    if let Some(expected) = case.get("scroll_range") {
        equal(
            "scroll range",
            &json!(fragment.scroll_range(axis)),
            expected,
            &mut failures,
        );
    }
    let i = axis.index();
    for (id, expected) in case["presented"].as_object().into_iter().flatten() {
        let (parent, origin, offset) = placement(fragment, [0; 2], id).unwrap();
        let child = parent
            .children
            .iter()
            .find(|child| child.fragment.node == *id)
            .unwrap();
        let node = lookup(tree, id).unwrap();
        let props = &fixture_node(&case["tree"], id).unwrap()["props"]["sticky"];
        let scroll_offset = case["scroll_offset"]
            .as_i64()
            .or_else(|| case["tree"]["props"]["scroll_offset"].as_i64())
            .unwrap();
        let sticky = Sticky {
            viewport: fragment.size[i],
            scroll_offset,
            containing: [origin[i], origin[i] + parent.size[i]],
            normal: offset[i],
            size: child.fragment.size[i],
            insets: [
                props["start"]
                    .as_i64()
                    .or_else(|| props[format!("{}_start", axis_name(axis))].as_i64()),
                props["end"]
                    .as_i64()
                    .or_else(|| props[format!("{}_end", axis_name(axis))].as_i64()),
            ],
        }
        .present(node)
        .map_err(|error| error.detail)?;
        let mut shown = offset;
        shown[i] = sticky.start;
        equal(
            &format!("presented {id}"),
            &json!([
                shown[0],
                shown[1],
                child.fragment.size[0],
                child.fragment.size[1]
            ]),
            expected,
            &mut failures,
        );
        if let Some(expected) = case.get("sticky_view_rectangle") {
            equal(
                "sticky view rectangle",
                &json!(sticky.view),
                expected,
                &mut failures,
            );
        }
        if let Some(expected) = case.get("effective_sticky_insets") {
            equal(
                "effective sticky insets",
                &json!(sticky.insets),
                expected,
                &mut failures,
            );
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

#[test]
fn scroll_keeps_grow_on_the_viewport_separate_from_content_growth() {
    for axis in Axis::ALL {
        let mut case = fixture("scroll-viewport");
        case["tree"]["props"]["axis"] = json!(axis_name(axis));
        case["tree"]["props"]["grow"] = json!(1);
        case["tree"]["children"][0]["props"]["grow"] = json!(1);
        let root = decode(&case["tree"], Direction::Ltr);
        let offer = offer(&case);
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&root, &mut text, Mode::Development);
        let refusal = pass.measure(offer).unwrap_err();
        assert_eq!(refusal.code, "unbounded-grow");
        assert_eq!(refusal.node, "a");
        let mut pass = Pass::new(&root, &mut text, Mode::Release);
        let fragment = pass.measure(offer).unwrap();
        let content = &fragment.children[0].fragment;
        assert_eq!(content.offer.axis, axis.other());
        assert_eq!(
            content.offer.cross,
            Range::exact(content.size[axis.index()])
        );
        assert_eq!(fragment.visible_overflow.end, fragment.size);
    }
}

#[test]
fn sticky_presentation_clamps_to_the_containing_block_without_changing_layout() {
    let case = fixture("scroll-sticky");
    let root = decode(&case["tree"], Direction::Ltr);
    for mode in [Mode::Development, Mode::Release] {
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&root, &mut text, mode);
        let offer = offer(&case);
        let fragment = pass.measure(offer).unwrap();
        let content = &fragment.children[0].fragment;
        let header = &content.children[0];
        let sticky = Sticky {
            viewport: fragment.size[1],
            scroll_offset: 55,
            containing: [0, content.size[1]],
            normal: header.offset[1],
            size: header.fragment.size[1],
            insets: [Some(0), None],
        }
        .present(&root.children[0].children[0])
        .unwrap();
        assert_eq!(sticky.start, 50);
        assert_eq!(pass.measure(offer).unwrap(), fragment);
    }
}
