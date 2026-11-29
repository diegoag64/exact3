//! Placement in and across the columns of a single row.
use super::{column_short::differing, inline::browser_matches_capture_for};
use crate::property::{BreakInside, Ratio};
use crate::{
    document::Node,
    property::{ColumnCount, ColumnFill, Extent, Length, Property as P, Size},
    ranges::selected,
};
use exact_layout::{AlignContent, Direction, Overflow, Position};

const FAMILY: &str = "column-context";

fn leaf(height: u16) -> Node {
    Node::default().with(P::Height(Size::Px(height)))
}

fn cases() -> Vec<(String, Node)> {
    let mut out = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        let base = Node::default()
            .with(P::Width(Size::Px(212)))
            .with(P::Height(Size::Px(60)))
            .with(P::ColumnGap(Extent::Px(4)))
            .with(P::ColumnCount(ColumnCount(3.try_into().unwrap())))
            .with(P::Position(Position::Relative))
            .with(P::Direction(direction));
        for align in [AlignContent::Start, AlignContent::Center, AlignContent::End] {
            let mut root = base.clone().with(P::AlignContent(align));
            root.children = vec![leaf(20), leaf(20), leaf(20)];
            out.push((format!("aligned {direction:?} {align:?}"), root));
        }
        for limited in [false, true] {
            for fill in [ColumnFill::Balance, ColumnFill::Auto] {
                for forced in [false, true] {
                    let mut root = base
                        .clone()
                        .with(P::AlignContent(AlignContent::Center))
                        .with(P::ColumnFill(fill));
                    if limited {
                        root.set(P::Height(Size::Auto));
                        root.set(P::MinHeight(Size::Px(60)));
                    }
                    root.children = vec![leaf(12), leaf(18)];
                    if forced {
                        root.children[1].set(P::BreakBefore(crate::property::BreakBetween::Column));
                    }
                    out.push((
                        format!("space {direction:?} minimum {limited} {fill:?} force {forced}"),
                        root,
                    ));
                }
            }
        }
        for tall in [21, 79] {
            for avoid in [true, false] {
                let mut inner = base
                    .clone()
                    .with(P::Width(Size::Px(51)))
                    .with(P::Height(Size::Px(tall)));
                if avoid {
                    inner.set(P::BreakInside(BreakInside::Avoid));
                } else {
                    inner.set(P::Overflow(Overflow::Hidden));
                }
                inner.children = vec![leaf(8), leaf(5)];
                let mut root = base.clone();
                root.children = vec![leaf(12), inner, leaf(9)];
                out.push((format!("nested {direction:?} {tall} avoid {avoid}"), root));
            }
        }
        for fill in [ColumnFill::Auto, ColumnFill::Balance] {
            for height in [0, 25, 83] {
                for automatic in [true, false] {
                    let mut root = base.clone().with(P::ColumnFill(fill));
                    if automatic {
                        root.set(P::Height(Size::Auto));
                    }
                    let inner =
                        leaf(height).with(P::ColumnCount(ColumnCount(2.try_into().unwrap())));
                    root.children = vec![leaf(12), inner, leaf(9)];
                    out.push((
                        format!("empty nested {direction:?} {fill:?} {height} auto {automatic}"),
                        root,
                    ));
                }
            }
        }
        for count in [1, 2] {
            for clipped in [false, true] {
                for flex in [false, true] {
                    for fill in [ColumnFill::Auto, ColumnFill::Balance] {
                        for top in [3, 51] {
                            let mut parent = Node::default().with(P::Position(Position::Relative));
                            parent.children = vec![
                                leaf(38),
                                leaf(25)
                                    .with(P::Position(Position::Absolute))
                                    .with(P::Top(Length::Px(top)))
                                    .with(P::Width(Size::Px(8))),
                            ];
                            let mut scroller = Node::default()
                                .with(P::ColumnCount(ColumnCount(count.try_into().unwrap())))
                                .with(P::Width(Size::Px(75)))
                                .with(P::ColumnFill(fill))
                                .with(P::Overflow(if clipped {
                                    Overflow::Auto
                                } else {
                                    Overflow::Visible
                                }));
                            scroller.children = vec![parent];
                            let mut root = Node::default()
                                .with(P::Width(Size::Px(160)))
                                .with(P::Direction(direction));
                            if flex {
                                root.set(P::Display(exact_layout::Display::Flex));
                            }
                            root.children = vec![scroller];
                            out.push((
                        format!("scroller height {direction:?} tracks {count} clip {clipped} flex {flex} {fill:?} top {top}"),
                        root,
                    ));
                        }
                    }
                }
            }
        }
        for ratio in [2, 4] {
            let mut root = base
                .clone()
                .with(P::Height(Size::Auto))
                .with(P::AspectRatio(Ratio::new(ratio, 1)));
            root.children = vec![leaf(9), leaf(12)];
            out.push((format!("ratio {direction:?} {ratio}"), root));
        }
        for align in [AlignContent::Start, AlignContent::Center, AlignContent::End] {
            for clipped in [false, true] {
                for inset in [2, 23] {
                    let mut relative = leaf(22).with(P::Position(Position::Relative));
                    if clipped {
                        relative.set(P::Overflow(Overflow::Hidden));
                    }
                    relative.children.push(
                        leaf(5)
                            .with(P::Width(Size::Px(6)))
                            .with(P::Position(Position::Absolute))
                            .with(P::Top(Length::Px(inset)))
                            .with(P::Left(Length::Px(4))),
                    );
                    let mut root = base.clone().with(P::AlignContent(align));
                    root.children = vec![leaf(22), relative, leaf(22)];
                    out.push((format!("aligned descendant {direction:?} {align:?} clip {clipped} inset {inset}"), root));
                }
            }
        }
        for width in [Size::Auto, Size::Px(92)] {
            for count in [2, 3] {
                let mut subject = Node {
                    element: crate::document::Element::Button,
                    children: vec![leaf(12).with(P::Width(Size::Px(16))); 3],
                    ..Node::default()
                }
                .with(P::Display(exact_layout::Display::Block))
                .with(P::Width(width))
                .with(P::ColumnCount(ColumnCount(count.try_into().unwrap())))
                .with(P::ColumnGap(Extent::Px(4)))
                .with(P::PaddingLeft(Extent::Px(3)));
                subject.set(P::Direction(direction));
                let mut root = Node::default().with(P::Width(Size::Px(200)));
                root.children.push(subject);
                out.push((format!("button {direction:?} {width:?} {count}"), root));
            }
        }
        for (prior, height) in [(3, 12), (61, 18), (19, 83)] {
            let mut relative = leaf(height).with(P::Position(Position::Relative));
            relative.children.push(
                leaf(5)
                    .with(P::Width(Size::Px(6)))
                    .with(P::Position(Position::Absolute))
                    .with(P::Top(Length::Px(2)))
                    .with(P::Left(Length::Px(4))),
            );
            let mut root = base.clone().with(P::ColumnFill(ColumnFill::Auto));
            root.children = vec![leaf(prior), relative, leaf(6)];
            out.push((format!("contained {direction:?} {prior} {height}"), root));
        }
        for (inset, size) in [(2, 7), (41, 5), (56, 7), (0, 79)] {
            let mut relative = leaf(82).with(P::Position(Position::Relative));
            relative.children.push(
                leaf(size)
                    .with(P::Width(Size::Px(5)))
                    .with(P::Position(Position::Absolute))
                    .with(P::Top(Length::Px(inset)))
                    .with(P::Left(Length::Px(3))),
            );
            let mut root = base.clone().with(P::ColumnFill(ColumnFill::Auto));
            root.children = vec![leaf(19), relative, leaf(15)];
            out.push((
                format!("positioned {direction:?} inset {inset} size {size}"),
                root,
            ));
        }
        for align in [AlignContent::Start, AlignContent::Center, AlignContent::End] {
            for (inset, height) in [(16, 5), (60, 8), (90, 5), (11, 79)] {
                let mut relative = leaf(82).with(P::Position(Position::Relative));
                relative.children.push(
                    leaf(height)
                        .with(P::Width(Size::Px(5)))
                        .with(P::Position(Position::Absolute))
                        .with(P::Top(Length::Px(inset)))
                        .with(P::Left(Length::Px(3))),
                );
                let mut root = base.clone().with(P::AlignContent(align));
                root.children = vec![leaf(20), relative, leaf(15)];
                out.push((format!("positioned continuation {direction:?} {align:?} inset {inset} size {height}"),root));
            }
        }
        for align in [AlignContent::Center, AlignContent::End] {
            let mut root = base.clone().with(P::AlignContent(align));
            root.children = vec![
                leaf(12),
                leaf(4)
                    .with(P::Width(Size::Px(5)))
                    .with(P::Position(Position::Absolute)),
                leaf(24),
            ];
            out.push((format!("aligned static {direction:?} {align:?}"), root));
        }
        for prior in [23, 60, 79, 133] {
            for inset in ["auto", "left", "top"] {
                let mut child = leaf(7)
                    .with(P::Width(Size::Px(9)))
                    .with(P::Position(Position::Absolute));
                match inset {
                    "left" => child.set(P::Left(Length::Px(3))),
                    "top" => child.set(P::Top(Length::Px(5))),
                    _ => (),
                }
                let mut root = base.clone().with(P::ColumnFill(ColumnFill::Auto));
                root.children = vec![leaf(prior), child, leaf(14)];
                out.push((format!("static {direction:?} {prior} {inset}"), root));
            }
        }
    }
    out
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_column_contexts() {
    browser_matches_capture_for(selected("columns").unwrap(), FAMILY, &cases());
}

#[test]
fn column_contexts_match() {
    let differences = differing(FAMILY, &cases(), |_| ());
    let awaited = ["Ltr","Rtl"].map(|dir| format!("nested {dir} 79 avoid true: Refused(\"UnsupportedFragmentation(\\\"a nested multi-column container across a column boundary\\\")\")"));
    assert_eq!(differences, awaited);
    let forced_whole = super::column_short::compare_as(
        selected("columns").unwrap(),
        FAMILY,
        &cases(),
        |node| {
            let mut parent = node.clone();
            if let Some(inner) = parent.children.get_mut(1) {
                if inner.children.is_empty() {
                    inner.set(P::BreakInside(BreakInside::Avoid));
                }
            }
            parent
        },
        |_| {},
    );
    let wrongly_whole = forced_whole
        .iter()
        .filter(|d| d.starts_with("empty nested"))
        .count();
    assert!(wrongly_whole >= 4, "{wrongly_whole}");
    let omitted_positioned_extent = super::column_short::compare_as(
        selected("columns").unwrap(),
        FAMILY,
        &cases(),
        |node| {
            let mut node = node.clone();
            if let Some(relative) = node
                .children
                .first_mut()
                .and_then(|c| c.children.first_mut())
            {
                if let Some(absolute) = relative.children.get_mut(1) {
                    absolute.set(P::Top(Length::Px(3)));
                }
            }
            node
        },
        |_| {},
    );
    assert_eq!(
        omitted_positioned_extent
            .iter()
            .filter(|r| r.starts_with("scroller height"))
            .count(),
        32
    );
    let aligned: Vec<_> = cases()
        .into_iter()
        .filter(|(name, _)| name.starts_with("aligned ") && !name.starts_with("aligned descendant"))
        .collect();
    let unaligned = super::column_short::compare_as(
        selected("columns").unwrap(),
        FAMILY,
        &cases(),
        |node| {
            let mut n = node.clone();
            n.set(P::AlignContent(AlignContent::Normal));
            n
        },
        |_| (),
    );
    // Start is unchanged. Each of the two other alignments moves in both directions.
    assert_eq!(
        unaligned
            .iter()
            .filter(|d| aligned.iter().any(|(name, _)| d.starts_with(name)))
            .count(),
        8
    );
    let bad_alignment = unaligned
        .iter()
        .filter(|d| d.starts_with("aligned descendant"))
        .count();
    assert_eq!(bad_alignment, 16);
    let lost_piece = differing(FAMILY, &cases(), |frames| {
        if let Some(Some(f)) = frames.get_mut(3) {
            if let Some(parts) = &mut f.fragments {
                parts.truncate(1);
            }
        }
    });
    assert_eq!(
        lost_piece
            .iter()
            .filter(|s| s.starts_with("positioned ") && s.contains("fragments"))
            .count(),
        10
    );
    assert_eq!(
        lost_piece
            .iter()
            .filter(|s| s.starts_with("button "))
            .count(),
        4
    );
    let no_column_offset = differing(FAMILY, &cases(), |frames| {
        // A static absolute box stays in the unbroken flow at the previous
        // sibling's full height instead of resuming at the column break.
        if frames.len() == 4 {
            let height = frames[1].as_ref().unwrap().scroll[1] * 64;
            frames[2].as_mut().unwrap().rect[1] = height;
        }
    });
    assert!(
        no_column_offset
            .iter()
            .filter(|d| d.starts_with("static "))
            .count()
            >= 12
    );
}
