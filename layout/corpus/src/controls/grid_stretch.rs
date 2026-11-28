use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{Breadth, Floor, Line, Property as P, Size, Template, Track},
};
use exact_layout::{AlignContent, Direction, Display, JustifyContent};

const FAMILY: &str = "grid-auto-track-stretch";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for count in [2u16, 3, 5, 17, 48] {
        for free in [0u16, 1, 2, 7, 73, 4097, 49153] {
            for (inline_axis, direction) in [
                (false, Direction::Ltr),
                (true, Direction::Ltr),
                (true, Direction::Rtl),
            ] {
                for fixed in [false, true] {
                    let tracks = Template::tracks(
                        (0..count)
                            .map(|track| {
                                if fixed && track % 3 == 1 {
                                    Track::fixed(1)
                                } else {
                                    Track::Breadth(Breadth::Floor(Floor::Auto))
                                }
                            })
                            .collect(),
                    );
                    let size = Size::Units(free + if fixed { (count + 1) / 3 * 64 } else { 0 });
                    let root = Node::default()
                        .with(P::Display(Display::Grid))
                        .with(P::Direction(direction));
                    let root = if inline_axis {
                        root.with(P::GridColumns(tracks))
                            .with(P::Width(size))
                            .with(P::JustifyContent(JustifyContent::Stretch))
                    } else {
                        root.with(P::GridRows(tracks))
                            .with(P::Height(size))
                            .with(P::AlignContent(AlignContent::Stretch))
                    };
                    for sparse in [false, true] {
                        if sparse && (count < 5 || free < 2) {
                            continue;
                        }
                        let mut root = root.clone();
                        root.children = (1..=count)
                            .filter(|&track| !sparse || [1, count - 1, count].contains(&track))
                            .map(|track| {
                                let line = Line::line(track as i16);
                                let node = Node::default();
                                if inline_axis {
                                    node.with(P::GridColumnStart(line))
                                } else {
                                    node.with(P::GridRowStart(line))
                                }
                            })
                            .collect();
                        cases.push((format!("{count} tracks free {free}u fixed {fixed} inline {inline_axis} {direction:?} sparse {sparse}"), root));
                    }
                }
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_grid_auto_track_stretch_matches_its_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn grid_auto_track_stretch_matches_the_browser() {
    matches_browser(FAMILY, &controls());
}

#[test]
fn seeded_grid_auto_track_stretch_is_refused() {
    let cases = controls();
    let differences = compare(FAMILY, &cases, |frames| {
        frames[1].as_mut().unwrap().rect[1] += 1;
    });
    assert_eq!(differences.len(), cases.len());
    assert!(differences.iter().all(|(_, result)| {
        result
            .difference
            .is_some_and(|d| d.node == 1 && d.edge == "y")
    }));
}
