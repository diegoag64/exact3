//! The host's part in scrolling: which bars a scroll container shows, and
//! the gutters it posts for them (LLP 1186: the host posts each reserved
//! gutter's thickness; layout reduces the scrollport by it).
use crate::document::Node;
use exact_layout::{
    Direction, Display, LayoutSides, LayoutUnit, Overflow, ScrollGeometry, TextStyle,
};

/// Each authored box's computed overflow pair, `[x, y]`, in preorder.
pub fn policies(document: &Node) -> Vec<[Overflow; 2]> {
    fn visit(node: &Node, policies: &mut Vec<[Overflow; 2]>) {
        let (style, _) = node.computed(Direction::Ltr, &TextStyle::default(), Display::Block);
        policies.push(style.overflow);
        for child in &node.children {
            visit(child, policies);
        }
    }
    let mut policies = Vec::new();
    visit(document, &mut policies);
    policies
}

/// The bars before any layout, `[vertical, horizontal]`: those
/// `overflow: scroll` asks for. The original harness posts none.
pub fn initial(policies: &[[Overflow; 2]], current: bool) -> Vec<[bool; 2]> {
    policies
        .iter()
        .map(|&[x, y]| {
            [
                current && y == Overflow::Scroll,
                current && x == Overflow::Scroll,
            ]
        })
        .collect()
}

/// Whether published scrollable overflow of `extent` sixty-fourths needs a
/// bar on a scrollport of `port`. The pinned browser compares the two at
/// whole pixels, each rounded half up (its threshold controls one unit under,
/// at, and one unit over the scrollport, and at the half pixel).
pub fn overflows(extent: i32, port: i32) -> bool {
    (extent + 32).div_euclid(64) > (port + 32).div_euclid(64)
}

/// The bars after a layout: an `auto` axis gains one when its overflow
/// exceeds the scrollport. Bars are only added.
pub fn activate(
    policies: &[[Overflow; 2]],
    bars: &[[bool; 2]],
    published: impl Iterator<Item = (usize, Option<ScrollGeometry>)>,
) -> Vec<[bool; 2]> {
    let mut next = bars.to_vec();
    for (index, geometry) in published {
        let Some(g) = geometry else { continue };
        let [x, y] = policies[index];
        if y == Overflow::Auto && overflows(g.overflow.height.raw(), g.port.height.raw()) {
            next[index][0] = true;
        }
        if x == Overflow::Auto && overflows(g.overflow.width.raw(), g.port.width.raw()) {
            next[index][1] = true;
        }
    }
    next
}

/// The gutters posted for the bars: the vertical bar on the physical right,
/// or the left under `direction: rtl`, and the horizontal bar at the bottom.
pub fn gutters(
    [vertical, horizontal]: [bool; 2],
    direction: Direction,
    pixels: [u16; 2],
) -> LayoutSides {
    let [vertical, horizontal] = [(vertical, 0), (horizontal, 1)]
        .map(|(shown, i)| LayoutUnit::from_raw(if shown { i32::from(pixels[i]) * 64 } else { 0 }));
    let (left, right) = if direction == Direction::Rtl {
        (vertical, LayoutUnit::ZERO)
    } else {
        (LayoutUnit::ZERO, vertical)
    };
    LayoutSides {
        left,
        right,
        top: LayoutUnit::ZERO,
        bottom: horizontal,
    }
}

pub const OBSERVATION: &str = include_str!("../data/classic-scrollbars.json");

pub fn measured_gutters() -> [u16; 2] {
    serde_json::from_str(OBSERVATION).expect("the pinned browser's two observed gutter sizes")
}
