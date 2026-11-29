use super::inline::{browser_matches_capture, matches_browser};
use crate::{
    document::Node,
    property::{Breadth, Extent, Floor, Property as P, Ratio, Size, Template, Track},
};
use exact_layout::{Display, FlexDirection, Position};

const FAMILY: &str = "grid-block-constraint";

fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for track in [
        Track::Breadth(Breadth::AUTO),
        Track::Breadth(Breadth::MIN_CONTENT),
        Track::Breadth(Breadth::MAX_CONTENT),
        Track::MinMax(Floor::Length(Extent::Px(0)), Breadth::MAX_CONTENT),
        Track::Breadth(Breadth::fr(1)),
    ] {
        for ratio in [false, true] {
            let item = if ratio {
                Node::default().with(P::AspectRatio(Ratio::new(2, 1)))
            } else {
                Node {
                    text: "aa aaa bbbb cc".into(),
                    ..Default::default()
                }
            };
            let grid = Node {
                children: vec![item, Node::default().with(P::Height(Size::Px(7)))],
                ..Default::default()
            }
            .with(P::FontSize(10))
            .with(P::Width(Size::Px(53)))
            .with(P::Display(Display::Grid))
            .with(P::GridRows(Template::tracks(vec![track, track])));
            for parent in ["column", "absolute", "minimum row", "maximum row"] {
                let mut root = Node::default();
                let mut child = grid.clone();
                match parent {
                    "column" => {
                        root = root
                            .with(P::Display(Display::Flex))
                            .with(P::FlexDirection(FlexDirection::Column))
                            .with(P::Height(Size::Px(5)));
                    }
                    "absolute" => {
                        root = root.with(P::Position(Position::Relative));
                        child = child.with(P::Position(Position::Absolute));
                    }
                    _ => {
                        let breadth = if parent == "minimum row" {
                            Breadth::MIN_CONTENT
                        } else {
                            Breadth::MAX_CONTENT
                        };
                        root = root
                            .with(P::Display(Display::Grid))
                            .with(P::GridRows(Template::tracks(vec![Track::Breadth(breadth)])));
                    }
                }
                root.children.push(child);
                cases.push((format!("{parent} {track:?} ratio {ratio}"), root));
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_grid_block_constraint() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn grid_block_constraint_matches() {
    matches_browser(FAMILY, &controls());
}
