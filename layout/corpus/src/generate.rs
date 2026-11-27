use crate::{
    document::Node,
    property::{
        Border, Breadth, Extent as E, Factor, Floor, Justify, JustifySelf as JS, Length, Line,
        Maximum, NonEmpty, Place, Property::*, Ratio, Size as S, Template, Track,
    },
};
use exact_layout::*;
use std::num::NonZeroU8;
use std::{fmt, ops::Range};

pub const SET_SIZE: u64 = 3000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Set {
    Development,
    HeldOut,
}

impl Set {
    pub fn seeds(self) -> Range<u64> {
        let start = match self {
            Self::Development => 0,
            Self::HeldOut => SET_SIZE,
        };
        start..start + SET_SIZE
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Development => "development",
            Self::HeldOut => "held-out",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Family {
    Block,
    Flex,
    Grid,
    Positioned,
    Mixed,
    Text,
}

impl Family {
    pub const ALL: [Self; 6] = [
        Self::Block,
        Self::Flex,
        Self::Grid,
        Self::Positioned,
        Self::Mixed,
        Self::Text,
    ];

    pub fn for_seed(seed: u64) -> Self {
        Self::ALL[(seed % Self::ALL.len() as u64) as usize]
    }
}

impl fmt::Display for Family {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(match self {
            Self::Block => "block",
            Self::Flex => "flex",
            Self::Grid => "grid",
            Self::Positioned => "positioned",
            Self::Mixed => "mixed",
            Self::Text => "text",
        })
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        // SplitMix64 with a fixed seed-to-stream mapping.
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        mix(self.0) % limit
    }

    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[self.below(values.len() as u64) as usize]
    }

    fn chance(&mut self, denominator: u64) -> bool {
        self.below(denominator) == 0
    }
}

trait Pair {
    fn ratio(self) -> Ratio;
}

impl Pair for [u16; 2] {
    fn ratio(self) -> Ratio {
        Ratio::new(self[0], self[1])
    }
}

fn mix(mut n: u64) -> u64 {
    n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
    n ^ (n >> 31)
}

use Length::{Auto, Percent, Px};

pub fn generate(seed: u64) -> Node {
    let mut random = Random(mix(seed ^ 0x2bc18f6d349faec3));
    match Family::for_seed(seed) {
        Family::Block => block(&mut random),
        Family::Flex => flex(&mut random),
        Family::Grid => grid(&mut random),
        Family::Positioned => positioned(&mut random),
        Family::Mixed => mixed(&mut random),
        Family::Text => text(&mut random),
    }
}

fn container(r: &mut Random) -> Node {
    let mut node = Node::default().with(Width(S::Px(r.pick(&[72, 96, 123, 161, 233]))));
    if r.chance(3) {
        node.set(Direction(exact_layout::Direction::Rtl));
    }
    if r.chance(3) {
        node.set(PaddingLeft(E::Px(r.pick(&[2, 5, 9]))));
        node.set(PaddingRight(E::Px(r.pick(&[2, 5, 9]))));
    }
    if r.chance(3) {
        node.set(PaddingTop(E::Px(r.pick(&[2, 3, 7]))));
        node.set(PaddingBottom(E::Px(r.pick(&[2, 3, 7]))));
    }
    if r.chance(5) {
        node.set(BorderLeft(Border(r.pick(&[1, 2, 3]))));
        node.set(BorderTop(Border(r.pick(&[1, 2, 3]))));
        node.set(BoxSizing(exact_layout::BoxSizing::BorderBox));
    }
    node
}

fn box_leaf(r: &mut Random) -> Node {
    let mut node = Node::default()
        .with(Width(r.pick(&[
            S::Auto,
            S::Px(0),
            S::Px(17),
            S::Px(49),
            S::Percent(37),
            S::Percent(75),
        ])))
        .with(Height(r.pick(&[
            S::Auto,
            S::Px(0),
            S::Px(13),
            S::Px(26),
            S::Px(41),
        ])));
    if r.chance(5) {
        node.set(BorderRight(Border(r.pick(&[1, 2, 3]))));
        node.set(BorderBottom(Border(r.pick(&[1, 2, 3]))));
    }
    if r.chance(5) {
        node.set(PaddingTop(E::Percent(r.pick(&[5, 10, 12]))));
        node.set(PaddingBottom(E::Px(2)));
    }
    node
}

fn block(r: &mut Random) -> Node {
    let mut node = container(r);
    // The scenario that only sets `max-*: none` is drawn at half the weight of
    // the others, so the easiest documents do not lift the block family.
    let scenario = [0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6][r.below(13) as usize];
    if r.chance(4) {
        node.set(Height(S::Px(r.pick(&[0, 37, 100]))));
    }
    for _ in 0..r.pick(&[1, 2, 2, 3, 4]) {
        let mut child = box_leaf(r);
        match scenario {
            0 => {
                child.set(MarginTop(Px(r.pick(&[-13, -3, 0, 7, 20]))));
                child.set(MarginBottom(Px(r.pick(&[-9, 0, 8, 20]))));
            }
            1 => {
                child.set(Height(S::Percent(r.pick(&[25, 50, 80]))));
                child.children.push(Node::default().with(Height(S::Px(11))));
            }
            2 => {
                child.set(MinWidth(S::Px(r.pick(&[33, 52, 65]))));
                child.set(MaxWidth(Maximum::Length(E::Px(r.pick(&[18, 42])))));
                child.set(MinHeight(S::Px(25)));
                child.set(MaxHeight(Maximum::Length(E::Px(9))));
            }
            3 => {
                child.set(MarginLeft(Auto));
                child.set(MarginRight(Auto));
                child.set(Width(S::Px(r.pick(&[19, 72, 150, 250]))));
            }
            4 => {
                child.set(AspectRatio(r.pick(&[[1, 1], [3, 2], [9, 4]]).ratio()));
                child.set(Height(S::Auto));
                if r.chance(2) {
                    child.children.push(Node::default().with(Height(S::Px(50))));
                }
            }
            5 => {
                child.set(MarginLeft(Px(r.pick(&[-8, 2, 13]))));
                child.set(MarginRight(Percent(10)));
                if r.chance(3) {
                    child.set(Width(S::Units(1971)));
                }
            }
            _ => {
                child.set(MaxWidth(Maximum::None));
                child.set(MaxHeight(Maximum::None));
            }
        }
        node.children.push(child);
    }
    node
}

fn flex(r: &mut Random) -> Node {
    use exact_layout::{
        AlignContent as AC, AlignItems as AI, AlignSelf as AS, FlexDirection as FD, FlexWrap as FW,
        JustifyContent as JC,
    };
    let mut node = container(r).with(Display(exact_layout::Display::Flex));
    if !r.chance(3) {
        node.set(Height(S::Px(r.pick(&[32, 67, 90, 111]))));
    }
    node.set(FlexDirection(r.pick(&[
        FD::Row,
        FD::Row,
        FD::RowReverse,
        FD::Column,
        FD::ColumnReverse,
    ])));
    let scenario = r.below(6);
    if scenario == 0 || scenario == 1 {
        node.set(FlexWrap(r.pick(&[FW::Wrap, FW::Wrap, FW::WrapReverse])));
        node.set(AlignContent(r.pick(&[
            AC::Normal,
            AC::Center,
            AC::SpaceBetween,
            AC::SpaceEvenly,
            AC::End,
        ])));
        node.set(RowGap(E::Px(r.pick(&[2, 6, 12]))));
        node.set(ColumnGap(r.pick(&[E::Px(3), E::Px(8), E::Percent(7)])));
    }
    if r.chance(2) {
        node.set(AlignItems(r.pick(&[
            AI::Stretch,
            AI::Center,
            AI::Baseline,
            AI::End,
            AI::FlexStart,
        ])));
    }
    if r.chance(2) {
        node.set(JustifyContent(r.pick(&[
            JC::SpaceBetween,
            JC::SpaceAround,
            JC::SpaceEvenly,
            JC::Center,
            JC::End,
            JC::FlexEnd,
        ])));
    }
    for _ in 0..r.pick(&[2, 2, 3, 4, 5]) {
        let mut child = box_leaf(r);
        match scenario {
            0 => child.set(FlexBasis(S::Px(r.pick(&[31, 42, 68, 85])))),
            1 => child.set(FlexBasis(S::Percent(r.pick(&[25, 40, 50, 75])))),
            2 => {
                child.set(FlexBasis(S::Px(r.pick(&[75, 99, 132]))));
                child.set(FlexShrink(Factor(r.pick(&[0, 2, 4, 8]))));
                child.set(MinWidth(S::Px(r.pick(&[0, 40, 65]))));
            }
            3 => {
                child.set(FlexBasis(S::Px(r.pick(&[0, 8, 15]))));
                child.set(FlexGrow(Factor(r.pick(&[0, 1, 2, 4, 12]))));
                child.set(Order(r.pick(&[-2, -1, 0, 1, 2])));
            }
            4 => {
                child.set(MarginLeft(Auto));
                child.set(MarginTop(r.pick(&[Auto, Px(-4), Px(8)])));
                child.set(AlignSelf(r.pick(&[
                    AS::Start,
                    AS::End,
                    AS::Center,
                    AS::Stretch,
                ])));
            }
            _ => {
                child.set(AspectRatio(r.pick(&[[2, 1], [3, 2], [1, 2]]).ratio()));
                child.set(Height(S::Auto));
                if r.chance(2) {
                    child.text = "XXX XX".into();
                }
            }
        }
        node.children.push(child);
    }
    node
}

fn template(r: &mut Random) -> Template {
    match r.below(7) {
        0 => Template::tracks(vec![Track::fixed(r.pick(&[17, 31, 57])), Track::fixed(24)]),
        1 => Template::tracks(vec![
            Track::Breadth(Breadth::fr(1)),
            Track::Breadth(Breadth::fr(r.pick(&[1, 2, 3]))),
        ]),
        2 => Template::tracks(vec![
            Track::MinMax(Floor::Length(E::Px(r.pick(&[0, 13, 38]))), Breadth::fr(1)),
            Track::Breadth(Breadth::AUTO),
        ]),
        3 => Template::Repeat {
            before: vec![],
            count: NonZeroU8::new(r.pick(&[2, 3])).unwrap(),
            tracks: NonEmpty::one(Track::fixed(r.pick(&[19, 23, 40]))),
            after: vec![],
        },
        4 => Template::AutoRepeat {
            before: vec![E::Px(12)],
            fit: r.pick(&[true, false]),
            tracks: NonEmpty::one(E::Px(r.pick(&[25, 37, 49]))),
            after: vec![],
        },
        5 => Template::tracks(vec![
            Track::Breadth(Breadth::MIN_CONTENT),
            Track::MinMax(Floor::Auto, Breadth::MAX_CONTENT),
        ]),
        _ => Template::tracks(vec![
            Track::FitContent(E::Px(r.pick(&[20, 40, 70]))),
            Track::Breadth(Breadth::length(E::Percent(r.pick(&[20, 30, 75])))),
        ]),
    }
}

fn grid(r: &mut Random) -> Node {
    let mut node = container(r).with(Display(exact_layout::Display::Grid));
    node.set(GridColumns(template(r)));
    if r.chance(2) {
        node.set(GridRows(Template::tracks(vec![
            Track::fixed(r.pick(&[13, 27])),
            Track::Breadth(Breadth::AUTO),
        ])));
    }
    if r.chance(2) {
        node.set(Height(S::Px(r.pick(&[42, 69, 108]))));
    }
    if r.chance(2) {
        node.set(RowGap(r.pick(&[E::Px(2), E::Px(7), E::Percent(10)])));
        node.set(ColumnGap(r.pick(&[E::Px(3), E::Px(5), E::Percent(8)])));
    }
    if r.chance(3) {
        node.set(GridAutoRows(NonEmpty(
            Track::fixed(16),
            vec![Track::fixed(27)],
        )));
        node.set(GridAutoColumns(NonEmpty::one(Track::fixed(13))));
    }
    if r.chance(3) {
        node.set(GridAutoFlow(exact_layout::GridAutoFlow {
            axis: r.pick(&[GridFlowAxis::Row, GridFlowAxis::Column]),
            packing: r.pick(&[GridPacking::Sparse, GridPacking::Dense]),
        }));
    }
    if r.chance(3) {
        node.set(JustifyItems(r.pick(&[
            Justify::Stretch,
            Justify::Position {
                place: Place::Center,
                safe: false,
            },
            Justify::Position {
                place: Place::End,
                safe: false,
            },
        ])));
    }
    if r.chance(4) {
        node.set(AlignItems(r.pick(&[
            exact_layout::AlignItems::Center,
            exact_layout::AlignItems::End,
        ])));
        node.set(AlignContent(r.pick(&[
            exact_layout::AlignContent::Center,
            exact_layout::AlignContent::SpaceAround,
        ])));
    }
    let explicit = r.chance(2);
    for _ in 0..r.pick(&[2, 2, 3, 4]) {
        let mut child = box_leaf(r);
        if explicit && r.chance(2) {
            child.set(GridColumnStart(r.pick(&[
                Line::Auto,
                Line::line(1),
                Line::line(-2),
            ])));
            child.set(GridColumnEnd(r.pick(&[Line::line(3), Line::span(2)])));
            child.set(GridRowStart(r.pick(&[
                Line::line(1),
                Line::line(2),
                Line::span(2),
            ])));
            child.set(GridRowEnd(r.pick(&[
                Line::Auto,
                Line::span(1),
                Line::line(4),
            ])));
        }
        if r.chance(4) {
            child.set(JustifySelf(JS::Justify(Justify::Position {
                place: r.pick(&[Place::Center, Place::End]),
                safe: true,
            })));
        }
        node.children.push(child);
    }
    node
}

fn positioned(r: &mut Random) -> Node {
    let mut node = container(r);
    match r.below(3) {
        1 => node.set(Display(exact_layout::Display::Flex)),
        2 => {
            node.set(Display(exact_layout::Display::Grid));
            node.set(GridColumns(template(r)));
        }
        _ => (),
    }
    node.set(Position(exact_layout::Position::Relative));
    if r.chance(2) {
        node.set(Height(S::Px(r.pick(&[32, 64, 97]))));
    }
    if r.chance(3) {
        node.set(Overflow(exact_layout::Overflow::Hidden));
    }
    let mut anchor = box_leaf(r).with(Position(exact_layout::Position::Relative));
    anchor.set(Top(r.pick(&[Px(-4), Px(5), Percent(20)])));
    anchor.set(Left(r.pick(&[Px(-13), Px(7), Percent(15)])));
    let mut absolute = box_leaf(r).with(Position(exact_layout::Position::Absolute));
    match r.below(5) {
        0 => (),
        1 => {
            absolute.set(Right(r.pick(&[Px(-9), Px(0), Percent(15)])));
            absolute.set(Bottom(r.pick(&[Px(-7), Px(0), Percent(25)])));
        }
        2 => {
            absolute.set(Top(Percent(50)));
            absolute.set(Left(Percent(50)));
        }
        3 => {
            absolute.set(Right(Px(7)));
            absolute.set(Left(Px(5)));
            absolute.set(Bottom(Px(5)));
            absolute.set(Top(Px(6)));
            absolute.set(Height(S::Auto));
            absolute.set(Width(S::Auto));
        }
        _ => {
            absolute.set(Top(Px(-9)));
            absolute.set(Left(Px(-18)));
            absolute.set(MarginLeft(Auto));
            absolute.set(MarginRight(Auto));
            absolute.set(AspectRatio(Ratio::new(5, 3)));
        }
    }
    if r.chance(3) {
        anchor.children.push(absolute);
        node.children.push(anchor);
    } else {
        node.children.extend([anchor, absolute]);
    }
    node
}

fn mixed(r: &mut Random) -> Node {
    let mut parent = match r.below(3) {
        0 => container(r),
        1 => container(r).with(Display(exact_layout::Display::Flex)),
        _ => container(r)
            .with(Display(exact_layout::Display::Grid))
            .with(GridColumns(Template::tracks(vec![
                Track::Breadth(Breadth::fr(1)),
                Track::fixed(27),
            ]))),
    };
    let mut nested = match parent.display() {
        exact_layout::Display::Block => {
            if r.chance(2) {
                flex(r)
            } else {
                grid(r)
            }
        }
        exact_layout::Display::Grid => flex(r),
        _ => grid(r),
    };
    nested.set(Width(r.pick(&[
        S::Auto,
        S::Percent(75),
        S::Px(72),
        S::Px(0),
    ])));
    if r.chance(3) {
        let display = r.pick(&[exact_layout::Display::None, exact_layout::Display::Contents]);
        let mut intermediary = Node::default().with(Display(display));
        intermediary.children.push(nested);
        parent.children.push(intermediary);
    } else {
        parent.children.push(nested);
    }
    if r.chance(2) {
        let mut sibling = box_leaf(r);
        sibling.set(Display(r.pick(&[
            exact_layout::Display::Block,
            exact_layout::Display::None,
            exact_layout::Display::Contents,
        ])));
        parent.children.push(sibling);
    }
    parent
}

fn text(r: &mut Random) -> Node {
    let mut node = container(r);
    for _ in 0..r.pick(&[1, 1, 2, 3]) {
        let mut child = Node::default();
        child.text = r
            .pick(&[
                "XXXX XX X",
                "XX XX XXX XX",
                "XXXXXXX X",
                "XX X XX",
                "pX  XX  pX",
            ])
            .into();
        child.set(Width(r.pick(&[
            S::Auto,
            S::Px(0),
            S::Px(23),
            S::Px(41),
            S::Px(61),
            S::Percent(50),
        ])));
        child.set(FontSize(r.pick(&[8, 10, 13, 16, 20])));
        if r.chance(2) {
            child.set(LineHeight(r.pick(&[9, 16, 19, 27])));
        }
        if r.chance(3) {
            child.set(AspectRatio(r.pick(&[[1, 1], [2, 1], [3, 2]]).ratio()));
        }
        if r.chance(3) {
            child.set(WhiteSpace(r.pick(&[
                exact_layout::WhiteSpace::PreWrap,
                exact_layout::WhiteSpace::Nowrap,
                exact_layout::WhiteSpace::BreakSpaces,
            ])));
        }
        if r.chance(3) {
            child.set(TextAlign(r.pick(&[
                exact_layout::TextAlign::Center,
                exact_layout::TextAlign::End,
                exact_layout::TextAlign::Justify,
            ])));
        }
        node.children.push(child);
    }
    node
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::property::{Kind, Property};
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn generator_has_balanced_bounded_sets_and_uses_every_property() {
        fn collect(node: &Node, kinds: &mut BTreeSet<Kind>) {
            kinds.extend(node.properties.iter().map(Property::kind));
            for child in &node.children {
                collect(child, kinds);
            }
        }
        for set in [Set::Development, Set::HeldOut] {
            let mut families = BTreeMap::new();
            let mut kinds = BTreeSet::new();
            for seed in set.seeds() {
                *families.entry(Family::for_seed(seed)).or_insert(0) += 1;
                let document = generate(seed);
                assert!(
                    (2..=10).contains(&document.count()),
                    "seed {seed} has {} boxes",
                    document.count()
                );
                assert_eq!(document, generate(seed));
                collect(&document, &mut kinds);
            }
            assert_eq!(families, BTreeMap::from(Family::ALL.map(|f| (f, 500))));
            let unused: Vec<_> = Property::samples()
                .iter()
                .map(Property::kind)
                .filter(|kind| !kinds.contains(kind))
                .collect();
            assert!(
                unused.is_empty(),
                "{} did not exercise {unused:?}",
                set.name()
            );
        }
    }
}
