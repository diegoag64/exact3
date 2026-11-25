//! Top-layer subtrees use the viewport, independently of a content region.
use super::support::*;
use exact_kernel::*;

/// The fixture with a popover (7, `width: 50%`, 30 points high) in the
/// content branch, and the owner static when `static_owner`.
fn with_popover(static_owner: bool) -> Kernel {
    let mut k = fixture();
    let mut popover = StyleProps::default();
    popover.mask = mask(&[StyleId::Width, StyleId::Height]);
    popover.width = Dimension::Percent(50.);
    popover.height = Dimension::Points(30.);
    let mut ops = vec![
        Op::CreateView {
            id: 7,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 7,
            patch: Box::new(popover),
        },
        Op::SetProp {
            id: 7,
            prop: PropId::Popover,
            value: "auto".into(),
        },
        Op::SetChildren {
            id: 3,
            children: vec![4, 7],
        },
    ];
    if static_owner {
        // The placeholder static too: nothing else absolute is under it.
        for id in [2, 5] {
            let mut s = StyleProps::default();
            s.mask = mask(&[StyleId::PositionType]);
            s.position_type = PositionType::Static;
            ops.push(Op::SetStyle {
                id,
                patch: Box::new(s),
            });
        }
    }
    k.apply(0, 0, &ops).unwrap();
    k
}

#[test]
fn a_popover_under_a_region_uses_the_viewport() {
    let mut k = with_popover(false);
    let mut owner = StyleProps::default();
    owner.mask = mask(&[StyleId::Width]);
    owner.width = Dimension::Points(400.);
    k.apply(
        1,
        1,
        &[Op::SetStyle {
            id: 2,
            patch: Box::new(owner),
        }],
    )
    .unwrap();
    register(&mut k);
    let r = ready(&mut k, 800., 1);
    let popover = key(&k, 7);
    assert!(k.host_block(7).is_some(), "a viewport block under a region");
    assert!(
        r.current_frame(popover).is_none(),
        "outside the region publication"
    );
    let f = k.node(7).unwrap().frame;
    assert_eq!((f.width, f.height), (400., 30.));
    for cover in [Some(HostCover::Whole), None] {
        k.set_host_cover(7, cover).unwrap();
        let r = ready(&mut k, 800., 1);
        assert!(r.current_frame(popover).is_none());
    }
    assert_eq!(k.node(7).unwrap().frame.width, 400.);
    // Removing the region preserves the same viewport-relative size.
    k.set_content_region(None).unwrap();
    k.compute_layout(1, Offer::definite(800., 300.)).unwrap();
    assert!(k.host_block(7).is_some());
    assert_eq!(k.node(7).unwrap().frame.width, 400.);
}

/// A top-layer box establishes its own containing block (LLP 1074 T1).
#[test]
fn a_static_owner_over_a_popover_registers() {
    let mut k = with_popover(true);
    register(&mut k);
    assert!(ready(&mut k, 800., 1).current);
    assert_eq!(k.node(7).unwrap().frame.width, 400.);
}

/// A region whose owner is in the top layer is refused: the owner is laid
/// out in its own block, after the shell, where no trial can place it.
#[test]
fn a_region_owner_in_a_popover_is_refused() {
    let mut k = fixture();
    k.apply(
        0,
        0,
        &[Op::SetProp {
            id: 2,
            prop: PropId::Popover,
            value: "manual".into(),
        }],
    )
    .unwrap();
    let b = binding(&k);
    assert!(k.set_content_region(Some(b)).is_err());
}

/// A popover in the region's shell is laid out in its block after the
/// region; a bad measurement there is recovered as the region's own is: the
/// next pass measures again, and nothing cached keeps the bad zero.
#[test]
fn a_shell_popovers_bad_measurement_is_recovered() {
    use std::cell::Cell;
    use std::rc::Rc;
    struct Toggle(Rc<Cell<bool>>);
    impl TextMeasurer for Toggle {
        fn measure(&mut self, r: &TextMeasureRequest<'_>) -> TextMetrics {
            if self.0.get() && r.runs.iter().any(|r| r.text.starts_with("Popped")) {
                TextMetrics {
                    width: f32::NAN,
                    ..Default::default()
                }
            } else {
                MonospaceMeasurer::default().measure(r)
            }
        }
    }
    let bad = Rc::new(Cell::new(false));
    let mut k = fixture_with(Box::new(Toggle(bad.clone())));
    k.apply(
        0,
        0,
        &[
            Op::CreateView {
                id: 8,
                node_type: NodeType::View,
            },
            Op::CreateView {
                id: 9,
                node_type: NodeType::Text,
            },
            Op::SetProp {
                id: 8,
                prop: PropId::Popover,
                value: "manual".into(),
            },
            Op::SetProp {
                id: 9,
                prop: PropId::Text,
                value: "Popped".into(),
            },
            Op::SetChildren {
                id: 8,
                children: vec![9],
            },
            Op::SetChildren {
                id: 1,
                children: vec![2, 6, 8],
            },
        ],
    )
    .unwrap();
    register(&mut k);
    ready(&mut k, 400., 1);
    let good = k.node(9).unwrap().frame.width;
    assert!(good > 0.);
    assert!(
        k.host_block(8).is_some(),
        "the shell's popover is in its block"
    );
    // The text changes, so the next pass measures it, badly.
    bad.set(true);
    k.apply(
        1,
        1,
        &[Op::SetProp {
            id: 9,
            prop: PropId::Text,
            value: "Popped again".into(),
        }],
    )
    .unwrap();
    let r = k.compute_region_layout(
        1,
        Offer::definite(300., 300.),
        RegionInputs {
            catalog: 1,
            consumer_revision: 1,
        },
    );
    assert!(r.is_err(), "the bad measurement is the pass's error");
    bad.set(false);
    pass(&mut k, 300., 1);
    assert!(k.node(9).unwrap().frame.width > good, "measured again");
}

/// An owner that was a popover and is no longer registers before the next
/// layout drops its old block: it is judged as it is now.
#[test]
fn a_former_popover_owner_registers_before_the_next_layout() {
    let mut k = fixture();
    let popover = Op::SetProp {
        id: 2,
        prop: PropId::Popover,
        value: "manual".into(),
    };
    k.apply(0, 0, &[popover]).unwrap();
    k.compute_layout(1, Offer::definite(400., 300.)).unwrap();
    assert!(k.host_block(2).is_some());
    let cleared = Op::ClearProp {
        id: 2,
        prop: PropId::Popover,
    };
    k.apply(1, 1, &[cleared]).unwrap();
    let b = binding(&k);
    assert!(k.set_content_region(Some(b)).is_ok());
    assert!(ready(&mut k, 400., 1).current);
}

/// An inline run that says `popover` is no top-layer box: it stays in its
/// paragraph, and the paragraph stays in the region's publication.
#[test]
fn an_inline_popover_run_stays_in_its_paragraph() {
    let mut k = fixture();
    k.apply(
        0,
        0,
        &[
            Op::CreateView {
                id: 8,
                node_type: NodeType::Text,
            },
            Op::CreateView {
                id: 9,
                node_type: NodeType::Text,
            },
            Op::SetProp {
                id: 9,
                prop: PropId::Text,
                value: "Keep me".into(),
            },
            Op::SetProp {
                id: 9,
                prop: PropId::Popover,
                value: "manual".into(),
            },
            Op::SetChildren {
                id: 8,
                children: vec![9],
            },
            Op::SetChildren {
                id: 3,
                children: vec![4, 8],
            },
        ],
    )
    .unwrap();
    register(&mut k);
    let r = ready(&mut k, 400., 1);
    assert_eq!(k.host_block(9), None);
    assert!(
        r.current_frame(key(&k, 9)).is_some(),
        "the run is in the publication"
    );
    let paragraph = r.current_frame(key(&k, 8)).expect("its paragraph");
    assert!(paragraph.width > 0. && paragraph.height > 0.);
}

/// A region pass publishes its layout as an ordinary one does, its shell's
/// blocks included, and only a pass that succeeds counts its stand-in chrome.
#[test]
fn a_region_pass_publishes_and_counts_only_when_it_succeeds() {
    use std::cell::Cell;
    use std::rc::Rc;
    struct Cold(Rc<Cell<bool>>);
    impl TextMeasurer for Cold {
        fn measure(&mut self, r: &TextMeasureRequest<'_>) -> TextMetrics {
            if self.0.get() && r.runs.iter().any(|r| r.text.starts_with("Popped")) {
                TextMetrics {
                    width: f32::NAN,
                    ..Default::default()
                }
            } else {
                MonospaceMeasurer::default().measure(r)
            }
        }
        fn field_chrome(&mut self, _: &FieldChromeRequest) -> FieldChrome {
            FieldChrome {
                minimum_height: 34.0,
                provisional: self.0.get(),
                ..Default::default()
            }
        }
    }
    let cold = Rc::new(Cell::new(true));
    let mut k = fixture_with(Box::new(Cold(cold.clone())));
    let view = |id, node_type| Op::CreateView { id, node_type };
    k.apply(
        0,
        0,
        &[
            view(7, NodeType::TextInput),
            view(8, NodeType::View),
            view(9, NodeType::Text),
            Op::SetProp {
                id: 8,
                prop: PropId::Popover,
                value: "manual".into(),
            },
            Op::SetProp {
                id: 9,
                prop: PropId::Text,
                value: "Popped".into(),
            },
            Op::SetChildren {
                id: 8,
                children: vec![9],
            },
            Op::SetChildren {
                id: 3,
                children: vec![4, 7],
            },
            Op::SetChildren {
                id: 1,
                children: vec![2, 6, 8],
            },
        ],
    )
    .unwrap();
    register(&mut k);
    let inputs = RegionInputs {
        catalog: 1,
        consumer_revision: 1,
    };
    let failed = k.compute_region_layout(1, Offer::definite(400., 300.), inputs);
    assert!(
        failed.is_err(),
        "the popover's bad measurement fails the pass"
    );
    assert_eq!(k.provisional_layouts(), 0, "a failed pass counts nothing");
    assert_eq!(k.publication_serial(), 0, "and publishes nothing");

    cold.set(false);
    pass(&mut k, 400., 1);
    assert_eq!(k.publication_serial(), 1);
    let published: Vec<_> = k.layouts_since(0).unwrap().collect();
    for id in [2, 9] {
        assert!(published.contains(&key(&k, id)), "{id}");
    }
}
