//! Scroll geometry across the registered solvers.
mod common;

use common::*;
use exact_layout::*;

fn rect(x: i32, y: i32, width: i32, height: i32) -> LayoutRect {
    LayoutRect {
        x: px(x),
        y: px(y),
        width: px(width),
        height: px(height),
    }
}

#[test]
fn posted_gutters_leave_the_border_box_and_resize_the_scrollport() {
    for (display, solver) in [
        (Display::Block, Solver::Block),
        (Display::Flex, Solver::Flex),
        (Display::Grid, Solver::Grid),
    ] {
        let mut tree = SimpleTree::default();
        let style = BoxStyle {
            display,
            overflow: [Overflow::Visible, Overflow::Auto],
            padding: [5., 8., 10., 7.].map(LengthValue::Px),
            border: LayoutSides {
                top: px(2),
                right: px(4),
                bottom: px(6),
                left: px(3),
            },
            ..sized(120., 100.)
        };
        let root = tree.insert(None, style.clone());
        let item = tree.insert(
            Some(root),
            BoxStyle {
                size: [LengthValue::Percent(1.), LengthValue::Px(160.)],
                margin: [0., 0., 12., 0.].map(LengthValue::Px),
                ..block()
            },
        );
        let mut job = session(tree);
        job.start(root, space(500), solver).unwrap();
        let accepted = finish(&mut job, 1);
        let before = job.arena().get(accepted.root);
        assert_eq!(before.scroll.unwrap().port, rect(3, 2, 135, 115));

        let guttered = BoxStyle {
            scrollbar_gutter: LayoutSides {
                top: px(1),
                right: px(11),
                bottom: px(9),
                left: px(2),
            },
            ..style
        };
        job.write(move |tree| tree.set_style(root, guttered));
        job.start(root, space(500), solver).unwrap();
        assert!(matches!(job.step(&mut Budget::new(1)), Poll::Yielded));
        job.cancel();
        assert_eq!(job.accepted_root(), Some(accepted.root));

        job.start(root, space(500), solver).unwrap();
        let settled = finish(&mut job, 1);
        let after = job.arena().get(settled.root);
        let scroll = after.scroll.unwrap();
        assert_eq!(after.size, before.size, "{display:?}");
        assert_eq!(after.border, before.border);
        assert_eq!(scroll.port, rect(5, 3, 122, 105), "{display:?}");
        assert_eq!(scroll.overflow, rect(0, 0, 122, 187), "{display:?}");
        let child = after.children.get(0).unwrap();
        let fragment = job.arena().get(child.fragment);
        assert_eq!(fragment.node, item);
        assert_eq!(fragment.size.width, px(107), "{display:?}");
        assert_eq!([child.offset.x, child.offset.y], [px(12), px(8)]);
        assert!(settled.receipt.ops.iter().any(|op| matches!(
            op, ReceiptOp::Update { key: (node, 0), geometry }
                if *node == root && geometry.scroll == Some(scroll)
        )));
    }
}

#[test]
fn a_scroll_items_automatic_minimum_is_zero_and_clip_keeps_content_minimum() {
    for (display, solver) in [(Display::Flex, Solver::Flex), (Display::Grid, Solver::Grid)] {
        for (overflow, width) in [(Overflow::Hidden, 80), (Overflow::Clip, 180)] {
            let mut tree = SimpleTree::default();
            let parent = tree.insert(
                None,
                BoxStyle {
                    display,
                    ..sized(80., 60.)
                },
            );
            let item = tree.insert(
                Some(parent),
                BoxStyle {
                    overflow: [overflow, Overflow::Visible],
                    ..block()
                },
            );
            tree.insert(Some(item), sized(180., 20.));
            let mut job = session(tree);
            job.start(parent, space(80), solver).unwrap();
            let placed = finish(&mut job, 1);
            let parent = job.arena().get(placed.root);
            let item = job.arena().get(parent.children.get(0).unwrap().fragment);
            assert_eq!(item.size.width, px(width), "{display:?} {overflow:?}");
            if overflow == Overflow::Hidden {
                assert_eq!(item.scroll.unwrap().overflow.width, px(180));
                assert_eq!(parent.overflow.width, px(80));
            } else {
                assert!(item.scroll.is_none());
            }
        }
    }
}

#[test]
fn a_refused_update_leaves_the_accepted_scroll_geometry() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            overflow: [Overflow::Auto; 2],
            ..sized(70., 90.)
        },
    );
    let child = tree.insert(Some(root), sized(100., 120.));
    let mut job = LayoutJob::new(
        1,
        1,
        tree,
        SolverRegistry::new(exact_layout_block::block_factory),
    );
    let accepted = run(&mut job, root, 70, 1);
    let scroll = job.arena().get(accepted.root).scroll;
    job.write(move |tree| {
        let mut style = tree.style(root).clone();
        style.scrollbar_gutter.right = px(13);
        tree.set_style(root, style);
        tree.set_style(
            child,
            BoxStyle {
                display: Display::Flex,
                ..sized(100., 120.)
            },
        );
    });
    job.start(root, space(70), Solver::Block).unwrap();
    let mut budget = Budget::new(40);
    assert!(matches!(
        job.step(&mut budget),
        Poll::Refused(LayoutRefusal::UnlinkedSolver("flex"))
    ));
    assert_eq!(job.accepted_root(), Some(accepted.root));
    assert_eq!(job.arena().get(accepted.root).scroll, scroll);
}

#[test]
fn alignment_reaches_start_aligned_content_but_not_farther_positioned_boxes() {
    for (direction, child_x, beyond, extent_x) in [
        (FlexDirection::Row, -60, -150., -60),
        (FlexDirection::RowReverse, 0, 190., 0),
    ] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(
            None,
            BoxStyle {
                display: Display::Flex,
                overflow: [Overflow::Auto; 2],
                flex_direction: direction,
                justify_content: JustifyContent::FlexEnd,
                ..sized(100., 50.)
            },
        );
        tree.insert(
            Some(root),
            BoxStyle {
                flex_shrink: 0.,
                ..sized(160., 10.)
            },
        );
        tree.insert(
            Some(root),
            BoxStyle {
                position: Position::Absolute,
                inset: [
                    LengthValue::Auto,
                    LengthValue::Auto,
                    LengthValue::Auto,
                    LengthValue::Px(beyond),
                ],
                ..sized(20., 10.)
            },
        );
        let mut job = session(tree);
        job.start(root, space(100), Solver::Flex).unwrap();
        let placed = finish(&mut job, 1);
        let f = job.arena().get(placed.root);
        assert_eq!(f.children.get(0).unwrap().offset.x, px(child_x));
        assert_eq!(f.scroll.unwrap().overflow, rect(extent_x, 0, 160, 50));
    }
}

#[test]
fn a_positioned_box_before_block_start_cannot_extend_inline_scroll() {
    for (display, solver) in [
        (Display::Block, Solver::Block),
        (Display::Flex, Solver::Flex),
        (Display::Grid, Solver::Grid),
    ] {
        for (top, width) in [(-40., 100), (-5., 170)] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display,
                    position: Position::Relative,
                    overflow: [Overflow::Auto; 2],
                    ..sized(100., 70.)
                },
            );
            tree.insert(
                Some(root),
                BoxStyle {
                    position: Position::Absolute,
                    inset: [
                        LengthValue::Px(top),
                        LengthValue::Auto,
                        LengthValue::Auto,
                        LengthValue::Px(150.),
                    ],
                    ..sized(20., 20.)
                },
            );
            let mut job = session(tree);
            job.start(root, space(100), solver).unwrap();
            let placed = finish(&mut job, 1);
            let f = job.arena().get(placed.root);
            assert_eq!(f.children.get(0).unwrap().offset.y, px(top as i32));
            assert_eq!(
                f.scroll.unwrap().overflow,
                rect(0, 0, width, 70),
                "{display:?} {top}"
            );
        }
    }
}

/// A scrolling grid item's posted gutter belongs to its border-box floor, as
/// the item's own box counts it (CSS Overflow 3 §3, CSS Grid 2 §6.6).
#[test]
fn a_scrolling_grid_items_gutter_is_in_its_track_floor() {
    for (direction, gutter, padding) in [
        (Direction::Ltr, 15, 5),
        (Direction::Ltr, 0, 5),
        (Direction::Rtl, 15, 0),
    ] {
        for sizing in [BoxSizing::ContentBox, BoxSizing::BorderBox] {
            let mut tree = SimpleTree::default();
            let writing = Writing {
                direction,
                ..Default::default()
            };
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Grid,
                    writing,
                    grid: GridStyle {
                        columns: vec![GridTrackSize::Auto; 2],
                        rows: vec![GridTrackSize::Auto],
                    },
                    justify_content: JustifyContent::Start,
                    ..sized(4., 4.)
                },
            );
            let mut style = BoxStyle {
                overflow: [Overflow::Auto; 2],
                box_sizing: sizing,
                writing,
                padding: [0., padding as f32, 0., padding as f32].map(LengthValue::Px),
                ..block()
            };
            if direction == Direction::Rtl {
                style.scrollbar_gutter.left = px(gutter);
            } else {
                style.scrollbar_gutter.right = px(gutter);
            }
            let item = tree.insert(Some(root), style);
            tree.insert(Some(item), sized(30., 30.));
            tree.insert(Some(root), sized(0., 0.));
            let mut job = session(tree);
            let mut constraint = space(4);
            constraint.writing = writing;
            job.start(root, constraint, Solver::Grid).unwrap();
            let placed = finish(&mut job, 1);
            let f = job.arena().get(placed.root);
            let child = job.arena().get(f.children.get(0).unwrap().fragment);
            assert_eq!(child.node, item);
            let floor = px(gutter + 2 * padding);
            assert_eq!(child.size.width, floor, "{direction:?} {sizing:?} {gutter}");
            assert_eq!(child.scroll.unwrap().port.width, px(2 * padding));
            // The first track is as wide as the item's border-box floor.
            let next = f.children.get(1).unwrap().offset.x;
            let track_end = if direction == Direction::Rtl {
                px(4) - next
            } else {
                next
            };
            assert_eq!(track_end, floor, "{direction:?} {sizing:?} {gutter}");
        }
    }
}

/// A posted gutter changes no solver's transfer through a preferred aspect
/// ratio: a content-box length includes the gutter (CSS Sizing 4 §5).
#[test]
fn a_gutter_leaves_the_ratio_transfer_of_every_solver_unchanged() {
    for (display, solver) in [
        (Display::Block, Solver::Block),
        (Display::Flex, Solver::Flex),
        (Display::Grid, Solver::Grid),
    ] {
        for sizing in [BoxSizing::ContentBox, BoxSizing::BorderBox] {
            for (gutter, padding) in [(0, 0), (10, 0), (10, 6)] {
                let mut tree = SimpleTree::default();
                let mut style = BoxStyle {
                    display,
                    overflow: [Overflow::Auto; 2],
                    box_sizing: sizing,
                    aspect_ratio: Some(AspectRatio::new(1., 1.)),
                    size: [LengthValue::Px(100.), LengthValue::Auto],
                    padding: [padding as f32; 4].map(LengthValue::Px),
                    ..block()
                };
                style.scrollbar_gutter.right = px(gutter);
                let root = tree.insert(None, style);
                let mut job = session(tree);
                job.start(root, space(500), solver).unwrap();
                let placed = finish(&mut job, 1);
                let f = job.arena().get(placed.root);
                let (width, height) = match sizing {
                    BoxSizing::ContentBox => (100 + 2 * padding, 100 + 2 * padding),
                    BoxSizing::BorderBox => (100, 100),
                };
                assert_eq!(
                    (f.size.width, f.size.height),
                    (px(width), px(height)),
                    "{display:?} {sizing:?} {gutter} {padding}"
                );
            }
        }
    }
}

/// A scrolling grid item's ratio transfers its block size to the same
/// inline contribution with or without a gutter.
#[test]
fn a_scrolling_grid_items_ratio_includes_its_gutter() {
    for gutter in [0, 10] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(
            None,
            BoxStyle {
                display: Display::Grid,
                grid: GridStyle {
                    columns: vec![GridTrackSize::Auto, GridTrackSize::Auto],
                    rows: vec![GridTrackSize::Length(LengthValue::Px(50.))],
                },
                justify_content: JustifyContent::Start,
                ..sized(300., 50.)
            },
        );
        let mut style = BoxStyle {
            overflow: [Overflow::Auto; 2],
            aspect_ratio: Some(AspectRatio::new(1., 1.)),
            size: [LengthValue::Auto, LengthValue::Px(50.)],
            ..block()
        };
        style.scrollbar_gutter.right = px(gutter);
        tree.insert(Some(root), style);
        tree.insert(Some(root), sized(0., 0.));
        let mut job = session(tree);
        job.start(root, space(300), Solver::Grid).unwrap();
        let placed = finish(&mut job, 1);
        let f = job.arena().get(placed.root);
        let item = job.arena().get(f.children.get(0).unwrap().fragment);
        assert_eq!(item.size.width, px(50), "{gutter}");
        assert_eq!(f.children.get(1).unwrap().offset.x, px(50), "{gutter}");
    }
}

/// Empty tracks are part of a scrolling grid's scrollable overflow, with
/// their alignment and the end padding (CSS Grid 2 §5.3).
#[test]
fn empty_grid_tracks_extend_scrollable_overflow() {
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (align, start) in [(JustifyContent::Start, 0), (JustifyContent::End, 1)] {
            let mut tree = SimpleTree::default();
            let writing = Writing {
                direction,
                ..Default::default()
            };
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Grid,
                    writing,
                    overflow: [Overflow::Auto; 2],
                    justify_content: align,
                    padding: [0., 7., 0., 7.].map(LengthValue::Px),
                    grid: GridStyle {
                        columns: vec![GridTrackSize::Length(LengthValue::Px(300.))],
                        rows: vec![GridTrackSize::Length(LengthValue::Px(150.))],
                    },
                    ..sized(100., 100.)
                },
            );
            let mut constraint = space(114);
            constraint.writing = writing;
            let mut job = session(tree);
            job.start(root, constraint, Solver::Grid).unwrap();
            let placed = finish(&mut job, 1);
            let scroll = job.arena().get(placed.root).scroll.unwrap();
            // End alignment overflows the start side, which stays unreachable
            // except as far as the alignment subject (CSS Align 3 §5.3).
            // The end padding follows the tracks on the end side only.
            let (x, width) = match (direction, start) {
                (Direction::Ltr, 0) => (0, 314),
                (Direction::Ltr, _) => (-193, 307),
                (_, 0) => (-200, 314),
                _ => (0, 307),
            };
            assert_eq!(
                (
                    scroll.overflow.x,
                    scroll.overflow.width,
                    scroll.overflow.height
                ),
                (px(x), px(width), px(150)),
                "{direction:?} {align:?}"
            );
        }
    }
}

/// A relatively positioned in-flow box wholly before the reachable start
/// edge of one axis extends neither axis; its flow box still places the end
/// padding (CSS Overflow 3 §2.2). The start side of a reversed axis is its end.
#[test]
fn an_unreachable_in_flow_box_extends_neither_axis() {
    for (display, solver) in [
        (Display::Block, Solver::Block),
        (Display::Flex, Solver::Flex),
        (Display::Grid, Solver::Grid),
    ] {
        for direction in [Direction::Ltr, Direction::Rtl] {
            for (shift, height) in [(-20., 104), (-5., 160), (20., 160)] {
                let rtl = direction == Direction::Rtl;
                // Toward the unreachable side: left in LTR, right in RTL.
                let left = if rtl { -shift } else { shift };
                let writing = Writing {
                    direction,
                    ..Default::default()
                };
                let mut tree = SimpleTree::default();
                let root = tree.insert(
                    None,
                    BoxStyle {
                        display,
                        writing,
                        overflow: [Overflow::Auto; 2],
                        padding: [0., 0., 4., 0.].map(LengthValue::Px),
                        ..sized(100., 100.)
                    },
                );
                tree.insert(
                    Some(root),
                    BoxStyle {
                        position: Position::Relative,
                        writing,
                        inset: [
                            LengthValue::Px(150.),
                            LengthValue::Auto,
                            LengthValue::Auto,
                            LengthValue::Px(left),
                        ],
                        flex_shrink: 0.,
                        ..sized(10., 10.)
                    },
                );
                let mut constraint = space(100);
                constraint.writing = writing;
                let mut job = session(tree);
                job.start(root, constraint, solver).unwrap();
                let placed = finish(&mut job, 1);
                let scroll = job.arena().get(placed.root).scroll.unwrap();
                assert_eq!(
                    (scroll.overflow.width, scroll.overflow.height),
                    (px(100), px(height)),
                    "{display:?} {direction:?} {shift}"
                );
            }
        }
    }
}
