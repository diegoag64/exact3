use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{Extent, Line, Property as P, Size},
};
use exact_layout::{Direction, Display, JustifyContent};

const FAMILY: &str = "grid-single-track-limits";

fn cases() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for dir in [Direction::Ltr, Direction::Rtl] {
        for rows in [true, false] {
            for (spans, gap) in [(2, 0), (5, 3), (11, 9)] {
                for size in [0, 7, 51] {
                    let root = Node::default()
                        .with(P::Display(Display::Grid))
                        .with(P::Direction(dir))
                        .with(P::JustifyContent(JustifyContent::Start))
                        .with(P::Width(Size::Px(613)));
                    let single = Node::default();
                    let span = Node::default();
                    let (mut root, single, span) = if rows {
                        (
                            root.with(P::RowGap(Extent::Px(gap))),
                            single
                                .with(P::GridRowStart(Line::line(1)))
                                .with(P::GridColumnStart(Line::line(1)))
                                .with(P::MinHeight(Size::Px(size))),
                            span.with(P::GridRowStart(Line::line(1)))
                                .with(P::GridRowEnd(Line::line(1 + spans)))
                                .with(P::GridColumnStart(Line::line(2)))
                                .with(P::Height(Size::Px(313))),
                        )
                    } else {
                        (
                            root.with(P::ColumnGap(Extent::Px(gap))),
                            single
                                .with(P::GridColumnStart(Line::line(1)))
                                .with(P::GridRowStart(Line::line(1)))
                                .with(P::MinWidth(Size::Px(size))),
                            span.with(P::GridColumnStart(Line::line(1)))
                                .with(P::GridColumnEnd(Line::line(1 + spans)))
                                .with(P::GridRowStart(Line::line(2)))
                                .with(P::Width(Size::Px(313))),
                        )
                    };
                    root.children.extend([single, span]);
                    cases.push((
                        format!(
                            "{dir:?} rows {rows}, {spans} tracks, {gap}px gap, {size}px single"
                        ),
                        root,
                    ));
                }
            }
        }
        for (width, height, gap) in [(0, 13, 0), (89, 197, 3), (617, 401, 7)] {
            let single = |row, col| {
                Node::default()
                    .with(P::GridRowStart(Line::line(row)))
                    .with(P::GridColumnStart(Line::line(col)))
            };
            let root = Node {
                children: vec![
                    single(1, 1).with(P::MinHeight(Size::Px(1))),
                    single(2, 1)
                        .with(P::PaddingTop(Extent::Percent(10)))
                        .with(P::PaddingBottom(Extent::Px(2))),
                    single(2, 2).with(P::GridRowEnd(Line::line(4))),
                    single(1, 3)
                        .with(P::GridRowEnd(Line::line(4)))
                        .with(P::Height(Size::Px(height))),
                ],
                ..Node::default()
            }
            .with(P::Display(Display::Grid))
            .with(P::Direction(dir))
            .with(P::Width(Size::Px(width)))
            .with(P::RowGap(Extent::Px(gap)));
            cases.push((format!("{dir:?} {width}px wide, {height}px longer span, {gap}px gap, empty shorter span"), root));
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_grid_single_track_limits_match_capture() {
    browser_matches_capture(FAMILY, &cases());
}

#[test]
fn grid_single_track_limits_match_browser() {
    let cases = cases();
    matches_browser(FAMILY, &cases);
    let seed = compare(FAMILY, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[2] += 1
    });
    assert_eq!(seed.len(), cases.len());
}
