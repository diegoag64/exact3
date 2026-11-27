use super::{Random, *};
use crate::document::Element;
use exact_layout::{Direction as Dir, Display as D, Overflow as O};

/// Ahem text of `words` words of one to five glyphs.
fn words(r: &mut Random, low: u16, high: u16) -> String {
    let words = r.between(low, high);
    (0..words)
        .map(|_| "X".repeat(r.between(1, 5).into()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn fixed_box(width: u16, height: u16) -> Node {
    Node::default()
        .with(Width(S::Px(width)))
        .with(Height(S::Px(height)))
}

/// A sized block that only takes space.
fn filler(r: &mut Random) -> Node {
    fixed_box(r.between(4, 60), r.between(2, 24))
}

/// Puts up to `most` fillers among `children`, anywhere.
fn scatter(r: &mut Random, children: &mut Vec<Node>, most: u16) {
    for _ in 0..r.between(0, most) {
        let at = r.below(children.len() as u64 + 1) as usize;
        children.insert(at, filler(r));
    }
}

/// Wraps `node` in up to `most` block containers, each perhaps with padding
/// or a border and a sibling.
fn nest(r: &mut Random, mut node: Node, most: u16) -> Node {
    for _ in 0..r.between(0, most) {
        let mut parent = Node::default();
        if r.chance(3) {
            parent.set(PaddingTop(E::Px(r.between(1, 6))));
            parent.set(PaddingLeft(E::Px(r.between(1, 6))));
        }
        if r.chance(4) {
            parent.set(BorderLeft(Border(r.pick(&[1, 2, 3]))));
        }
        parent.children.push(node);
        if r.chance(3) {
            parent.children.push(filler(r));
        }
        node = parent;
    }
    node
}

/// A block of wrapped text: its words, width, font, line height and
/// alignment drawn.
fn paragraph(r: &mut Random) -> Node {
    use exact_layout::TextAlign as Align;
    let em = r.pick(&[8, 10, 13, 16, 20]);
    let mut node = Node::default()
        .with(Width(S::Px(r.between(3 * em, 12 * em))))
        .with(FontSize(em));
    node.text = words(r, 3, 14);
    if r.chance(2) {
        node.set(LineHeight(em + r.between(0, 12)));
    }
    node.set(TextAlign(r.pick(&[
        Align::Start,
        Align::End,
        Align::Left,
        Align::Right,
        Align::Center,
        Align::Justify,
    ])));
    node
}

pub(super) const WRAPPING: &[&str] = &[
    "two to six lines",
    "right-to-left alignment",
    "preserved or collapsed white space",
    "word wider than the line",
    "flex item cross size",
    "grid item cross size",
];

pub(super) fn wrapping(r: &mut Random, scenario: usize) -> Node {
    use exact_layout::WhiteSpace as Space;
    let mut items: Vec<Node> = (0..r.between(1, 3)).map(|_| paragraph(r)).collect();
    match scenario {
        1 => {
            for item in &mut items {
                if r.chance(3) {
                    item.set(Direction(Dir::Ltr));
                } else {
                    item.set(Direction(Dir::Rtl));
                }
            }
        }
        2 => {
            for item in &mut items {
                let mut text = String::new();
                for word in item.text.split(' ') {
                    text.push_str(word);
                    text.push_str(r.pick(&[" ", "  ", "\n", " \n ", "   "]));
                }
                item.text = text;
                item.set(WhiteSpace(r.pick(&[
                    Space::Normal,
                    Space::Nowrap,
                    Space::Pre,
                    Space::PreWrap,
                    Space::PreLine,
                    Space::BreakSpaces,
                ])));
            }
        }
        3 => {
            use exact_layout::{OverflowWrap as Wrap, WordBreak as Break};
            for item in &mut items {
                let long = "X".repeat(r.between(6, 14).into());
                let mut words: Vec<_> = item.text.split(' ').map(str::to_owned).collect();
                let at = r.below(words.len() as u64 + 1) as usize;
                words.insert(at, long);
                item.text = words.join(" ");
                // A word wider than the line, broken inside itself or not,
                // under each white-space mode.
                if r.chance(3) {
                    item.set(OverflowWrap(r.pick(&[
                        Wrap::Normal,
                        Wrap::BreakWord,
                        Wrap::Anywhere,
                    ])));
                }
                if r.chance(3) {
                    item.set(WordBreak(r.pick(&[
                        Break::Normal,
                        Break::BreakAll,
                        Break::KeepAll,
                        Break::BreakWord,
                    ])));
                }
                if r.chance(3) {
                    item.set(WhiteSpace(r.pick(&[
                        Space::Normal,
                        Space::Nowrap,
                        Space::Pre,
                        Space::PreWrap,
                        Space::PreLine,
                        Space::BreakSpaces,
                    ])));
                }
            }
        }
        _ => (),
    }
    let mut root = Node::default().with(Width(S::Px(r.between(120, 360))));
    match scenario {
        4 => {
            root.set(Display(D::Flex));
            for item in &mut items {
                item.set(FlexShrink(Factor(r.pick(&[0, 1]))));
            }
        }
        5 => {
            root.set(Display(D::Grid));
            let columns = items.len() + r.below(2) as usize;
            root.set(GridColumns(Template::tracks(
                (0..columns)
                    .map(|_| {
                        let fixed = Track::fixed(r.between(20, 120));
                        r.pick(&[fixed, Track::Breadth(Breadth::AUTO)])
                    })
                    .collect(),
            )));
        }
        _ => (),
    }
    if scenario == 1 && r.chance(2) {
        root.set(Direction(Dir::Rtl));
    }
    scatter(r, &mut items, 2);
    root.children = items;
    nest(r, root, 2)
}

pub(super) const INLINE: &[&str] = &[
    "decorated span beside text",
    "sized inline-block beside text",
    "span split across lines",
    "mixed fonts on one line",
    "vertical alignment",
];

fn span(r: &mut Random, low: u16, high: u16) -> Node {
    let mut node = Node {
        element: Element::Span,
        ..Node::default()
    };
    node.text = format!("{} ", words(r, low, high));
    node
}

fn decorate(r: &mut Random, node: &mut Node) {
    if r.chance(2) {
        node.set(PaddingLeft(E::Px(r.between(0, 6))));
    }
    if r.chance(2) {
        node.set(PaddingTop(E::Px(r.between(0, 4))));
    }
    if r.chance(2) {
        node.set(MarginLeft(Px(r.between(0, 7) as i16 - 1)));
    }
    if r.chance(2) {
        node.set(MarginRight(Px(r.between(0, 6) as i16 - 1)));
    }
    if r.chance(2) {
        node.set(BorderRight(Border(r.pick(&[1, 2, 3]))));
    }
    if r.chance(2) {
        node.set(BorderBottom(Border(2)));
    }
}

fn alignment(r: &mut Random) -> crate::property::Vertical {
    use crate::property::Vertical;
    r.pick(&[
        Vertical::Baseline,
        Vertical::Sub,
        Vertical::Super,
        Vertical::Top,
        Vertical::TextTop,
        Vertical::Middle,
        Vertical::Bottom,
        Vertical::TextBottom,
        Vertical::Offset(-3),
        Vertical::Offset(4),
    ])
}

fn inline_block(r: &mut Random) -> Node {
    fixed_box(r.between(5, 45), r.between(5, 36)).with(Display(D::InlineBlock))
}

pub(super) fn inline(r: &mut Random, scenario: usize) -> Node {
    let em = r.pick(&[8, 10, 13, 16, 20]);
    let mut line = Node::default()
        .with(Width(S::Px(r.between(60, 240))))
        .with(FontSize(em));
    line.text = format!("{} ", words(r, 0, 3));
    let count = r.between(1, 4);
    for i in 0..count {
        let mut item = match scenario {
            1 if i == 0 || r.chance(2) => inline_block(r),
            4 if r.chance(2) => inline_block(r),
            _ => span(r, 1, 4),
        };
        match scenario {
            0 | 2 if item.element == Element::Span && (i == 0 || r.chance(2)) => {
                decorate(r, &mut item);
                if scenario == 2 {
                    item.text = format!("{} ", words(r, 5, 12));
                }
            }
            3 => {
                item.set(FontSize(r.pick(&[8, 10, 13, 16, 20, 27])));
                if r.chance(2) {
                    item.set(LineHeight(r.between(6, 30)));
                }
            }
            4 => item.set(VerticalAlign(alignment(r))),
            _ => (),
        }
        if item.element == Element::Span && r.chance(4) {
            let mut inner = span(r, 1, 3);
            if r.chance(2) {
                decorate(r, &mut inner);
            }
            item.children.push(inner);
        }
        line.children.push(item);
    }
    if scenario == 2 {
        line.set(Width(S::Px(r.between(3 * em, 9 * em))));
    }
    if r.chance(3) {
        line.set(LineHeight(em + r.between(0, 10)));
    }
    if r.chance(4) {
        line.set(Direction(Dir::Rtl));
    }
    nest(r, line, 2)
}

pub(super) const FLOATS: &[&str] = &[
    "left float and text",
    "right float and a normal block",
    "clearance",
    "float taller than its container",
    "right-to-left float",
    "independent formatting context",
];

pub(super) fn floats(r: &mut Random, scenario: usize) -> Node {
    let mut root = Node::default().with(Width(S::Px(r.between(70, 220))));
    let mut children = Vec::new();
    for _ in 0..r.between(1, 3) {
        let left = match scenario {
            0 => true,
            1 => r.chance(4),
            _ => r.chance(2),
        };
        children.push(
            fixed_box(r.between(10, 60), r.between(12, 90))
                .with(Float(match (scenario, left) {
                    // Right-to-left draws logical sides too.
                    (4, true) => r.pick(&[FloatSide::Left, FloatSide::InlineEnd]),
                    (4, false) => r.pick(&[FloatSide::Right, FloatSide::InlineStart]),
                    (_, true) => FloatSide::Left,
                    (_, false) => FloatSide::Right,
                }))
                .with(MarginLeft(Px(r.between(0, 8) as i16)))
                .with(MarginRight(Px(r.between(0, 8) as i16)))
                .with(MarginTop(Px(r.between(0, 6) as i16 - 2)))
                .with(MarginBottom(Px(r.between(0, 7) as i16))),
        );
    }
    for _ in 0..r.between(1, 3) {
        let mut body = Node::default().with(FontSize(r.pick(&[8, 10, 13, 16])));
        if scenario == 1 && r.chance(2) {
            body.set(Height(S::Px(r.between(6, 30))));
            body.set(PaddingLeft(E::Px(r.between(0, 5))));
        }
        body.text = words(r, 2, 12);
        children.push(body);
    }
    match scenario {
        2 => {
            let at = r.between(1, children.len() as u16 - 1) as usize;
            let target = &mut children[at];
            target.set(Clear(r.pick(&[
                ClearSide::Left,
                ClearSide::Right,
                ClearSide::Both,
                ClearSide::InlineStart,
                ClearSide::InlineEnd,
            ])));
            target.set(MarginTop(Px(r.pick(&[-4, 0, 5, 12]))));
            if r.chance(3) {
                target.text.clear();
            }
        }
        3 => root.set(Height(S::Px(r.between(4, 30)))),
        4 => root.set(Direction(Dir::Rtl)),
        5 => {
            let at = r.below(children.len() as u64) as usize;
            if children[at].get(crate::property::Kind::Float).is_none() {
                children[at].set(Overflow(O::Hidden));
                if r.chance(2) {
                    children[at].set(Width(S::Px(r.between(30, 100))));
                }
            } else {
                let mut context = Node::default().with(Overflow(O::Hidden));
                context.text = words(r, 2, 8);
                children.push(context);
            }
        }
        _ => {}
    }
    let first = children.remove(0);
    r.shuffle(&mut children);
    children.insert(0, first);
    if r.chance(2) {
        children.push(fixed_box(r.between(4, 30), 8));
    }
    root.children = children;
    nest(r, root, 2)
}

pub(super) const SCROLL: &[&str] = &[
    "block-axis threshold",
    "inline-axis threshold",
    "a bar only because the other bar took space",
    "right-to-left gutter at a threshold",
    "nested scrollers at their thresholds",
    "flex and grid items, scroll and hidden",
];

/// Offsets from the scrollport, in sixty-fourths, at which a document puts
/// its content: one unit under, at and one over the scrollport, each side of
/// the half pixel at which the pinned browser shows a bar, and a pixel each
/// way.
pub const THRESHOLDS: [i32; 8] = [-64, -1, 0, 1, 31, 32, 64, 640];

fn units(n: i32) -> S {
    S::Units(u16::try_from(n).expect("a positive size under 1,024 px"))
}

/// A scroll container `size` pixels square with random borders, and the size
/// of its scrollport before any bar.
fn scroller(r: &mut Random, axes: [O; 2], size: [u16; 2]) -> (Node, [i32; 2]) {
    let mut node = Node::default()
        .with(OverflowX(axes[0]))
        .with(OverflowY(axes[1]))
        .with(Width(S::Px(size[0])))
        .with(Height(S::Px(size[1])));
    let mut port = size.map(|n| i32::from(n) * 64);
    for (side, axis) in [(0, 0), (1, 0), (2, 1), (3, 1)] {
        if r.chance(3) {
            let width = r.pick(&[1, 2, 3]);
            node.set(match side {
                0 => BorderLeft(Border(width)),
                1 => BorderRight(Border(width)),
                2 => BorderTop(Border(width)),
                _ => BorderBottom(Border(width)),
            });
            port[axis] -= i32::from(width) * 64;
        }
    }
    (node, port)
}

/// Content `extent` sixty-fourths wide and tall, in one to four stacked
/// boxes whose last edge reaches it, perhaps inside an unsized block.
fn content(r: &mut Random, extent: [i32; 2]) -> Vec<Node> {
    let mut stack = stacked(r, extent);
    if r.chance(3) {
        let at = r.below(stack.len() as u64) as usize;
        let mut wrapper = Node::default();
        wrapper.children = stack.split_off(at);
        stack.push(wrapper);
    }
    stack
}

fn stacked(r: &mut Random, extent: [i32; 2]) -> Vec<Node> {
    let count = r.between(1, 4) as i32;
    let mut used = 0;
    (0..count)
        .map(|i| {
            let height = if i == count - 1 {
                extent[1] - used
            } else {
                (extent[1] / count).min(extent[1] - used)
            };
            used += height;
            let width = if i == count - 1 {
                extent[0]
            } else {
                extent[0] - 64 * i32::from(r.between(0, 8))
            };
            Node::default()
                .with(Width(units(width.max(0))))
                .with(Height(units(height.max(0))))
        })
        .collect()
}

pub(super) fn scroll(r: &mut Random, scenario: usize) -> Node {
    let size = [r.between(60, 180), r.between(40, 130)];
    let gutter = [13 * 64, 11 * 64];
    let offset = r.pick(&THRESHOLDS);
    let auto = |r: &mut Random| r.pick(&[O::Auto, O::Auto, O::Auto, O::Scroll, O::Hidden]);
    match scenario {
        0..=3 => {
            let (mut node, port) = scroller(r, [O::Auto, O::Auto], size);
            let fits = |r: &mut Random, axis: usize| port[axis] - 64 * i32::from(r.between(20, 30));
            // The axis decided, and in the crossing case the axis whose bar
            // takes the space.
            let axis = if scenario == 1 || (scenario >= 2 && r.chance(2)) {
                0
            } else {
                1
            };
            let extent = match scenario {
                2 => {
                    let mut e = [0; 2];
                    e[1 - axis] = port[1 - axis] + 64 * i32::from(r.between(2, 20));
                    e[axis] = port[axis] - gutter[1 - axis] + offset;
                    e
                }
                3 => {
                    node.set(Direction(Dir::Rtl));
                    let mut e = [0; 2];
                    if r.chance(2) {
                        e[1 - axis] = fits(r, 1 - axis);
                        e[axis] = port[axis] + offset;
                    } else {
                        e[1] = port[1] + 64 * i32::from(r.between(2, 20));
                        e[0] = port[0] - gutter[0] + offset;
                    }
                    e
                }
                _ => {
                    let mut e = [0; 2];
                    e[1 - axis] = fits(r, 1 - axis);
                    e[axis] = port[axis] + offset;
                    e
                }
            };
            if r.chance(4) {
                node.set(OverflowX(auto(r)));
            }
            node.children = content(r, extent);
            let mut around = vec![node];
            scatter(r, &mut around, 2);
            let mut root = Node::default().with(Width(S::Px(size[0] + r.between(0, 60))));
            root.children = around;
            nest(r, root, 2)
        }
        4 => {
            let (mut outer, outer_port) =
                scroller(r, [O::Auto, O::Auto], [size[0] + 40, size[1] + 30]);
            let (mut inner, inner_port) = scroller(r, [O::Auto, O::Auto], size);
            let axis = r.below(2) as usize;
            let mut e = [inner_port[0] - 64 * 20, inner_port[1] - 64 * 20];
            e[axis] = inner_port[axis] + offset;
            inner.children = content(r, e);
            // The outer content: the inner box, then a block reaching the
            // outer threshold on its own axis.
            let other = r.pick(&THRESHOLDS);
            let sibling_height = outer_port[1] + other - i32::from(size[1]) * 64;
            outer.children = vec![nest(r, inner, 1)];
            if sibling_height > 0 {
                outer.children.push(
                    Node::default()
                        .with(Width(S::Px(r.between(10, 40))))
                        .with(Height(units(sibling_height))),
                );
            }
            outer
        }
        _ => {
            let mut item = Node::default()
                .with(OverflowX(r.pick(&[O::Auto, O::Scroll, O::Hidden])))
                .with(OverflowY(r.pick(&[O::Auto, O::Scroll, O::Hidden, O::Clip])))
                .with(Height(S::Px(size[1])));
            for _ in 0..r.between(1, 3) {
                item.children
                    .push(fixed_box(size[0] + r.between(0, 60), r.between(10, 40)));
            }
            let mut root = Node::default().with(Width(S::Px(size[0])));
            let mut children = vec![item];
            for _ in 0..r.between(1, 3) {
                children.push(fixed_box(r.between(10, 40), r.between(8, 30)));
            }
            r.shuffle(&mut children);
            match r.below(3) {
                0 => {
                    root.set(Display(D::Flex));
                    for child in &mut children {
                        child.set(FlexGrow(Factor(r.between(0, 4))));
                        child.set(FlexBasis(S::Px(0)));
                    }
                }
                1 => {
                    root.set(Display(D::Grid));
                    let columns = (0..children.len())
                        .map(|_| {
                            let fixed = Track::fixed(r.between(10, 40));
                            r.pick(&[Track::Breadth(Breadth::fr(1)), fixed])
                        })
                        .collect();
                    root.set(GridColumns(Template::tracks(columns)));
                }
                _ => (),
            }
            root.children = children;
            nest(r, root, 1)
        }
    }
}

pub(super) const MARGINS: &[&str] = &[
    "adjoining siblings",
    "first and last child's margins",
    "collapse through empty blocks",
    "negative adjoining margins",
    "padding or border separates margins",
    "formatting context separates margins",
    "clearance separates margins",
    "a minimum height ends a collapse",
];

fn margin(r: &mut Random, negative: bool) -> crate::property::Length {
    if negative && r.chance(2) {
        Px(-(r.between(1, 30) as i16))
    } else {
        Px(r.between(0, 25) as i16)
    }
}

/// A block whose margins may collapse with its neighbours': a sized leaf, an
/// empty block, or a parent of up to three such blocks.
fn collapsing(r: &mut Random, depth: u16, negative: bool, empty: bool) -> Node {
    let kind = if depth == 0 { r.below(2) } else { r.below(3) };
    let mut node = match kind {
        0 => fixed_box(r.between(20, 120), r.between(4, 30)),
        1 if empty => Node::default(),
        1 => fixed_box(r.between(20, 120), r.between(4, 30)),
        _ => {
            let mut parent = Node::default();
            for _ in 0..r.between(1, 3) {
                parent
                    .children
                    .push(collapsing(r, depth - 1, negative, empty));
            }
            parent
        }
    };
    if r.chance(4) {
        node.set(MarginTop(margin(r, negative)));
    } else {
        node.set(MarginTop(margin(r, negative)));
        node.set(MarginBottom(margin(r, negative)));
    }
    node
}

/// The number of parents in `node`'s subtree.
fn parent_count(node: &Node) -> u64 {
    u64::from(!node.children.is_empty()) + node.children.iter().map(parent_count).sum::<u64>()
}

/// The `k`th parent in `node`'s subtree, in preorder.
fn parent_at<'a>(node: &'a mut Node, k: &mut u64) -> Option<&'a mut Node> {
    if node.children.is_empty() {
        return None;
    }
    if *k == 0 {
        return Some(node);
    }
    *k -= 1;
    node.children
        .iter_mut()
        .find_map(|child| parent_at(child, k))
}

pub(super) fn margins(r: &mut Random, scenario: usize) -> Node {
    let negative = scenario == 3 || r.chance(5);
    let empty = scenario == 2 || r.chance(4);
    let mut root = Node::default().with(Width(S::Px(r.between(80, 200))));
    for _ in 0..r.between(2, 5) {
        let depth = r.between(0, 2);
        root.children.push(collapsing(r, depth, negative, empty));
    }
    if scenario == 1 {
        let inner = collapsing(r, 2, negative, empty);
        let at = r.below(root.children.len() as u64 + 1) as usize;
        root.children
            .insert(at, nest(r, inner, 1).with(MarginTop(margin(r, negative))));
    }
    if scenario == 2 {
        for _ in 0..r.between(1, 3) {
            let at = r.below(root.children.len() as u64 + 1) as usize;
            root.children.insert(
                at,
                Node::default()
                    .with(MarginTop(margin(r, negative)))
                    .with(MarginBottom(margin(r, negative))),
            );
        }
    }
    let count = root.children.len();
    match scenario {
        4 | 5 | 7 => {
            let mut k = r.below(parent_count(&root));
            let target = parent_at(&mut root, &mut k).expect("the root is a parent");
            match scenario {
                4 if r.chance(2) => {
                    target.set(PaddingTop(E::Px(r.between(1, 3))));
                    target.set(PaddingBottom(E::Px(r.between(1, 3))));
                }
                4 => {
                    target.set(BorderTop(Border(r.pick(&[1, 2]))));
                    target.set(BorderBottom(Border(r.pick(&[1, 2]))));
                }
                5 => target.set(Overflow(O::Hidden)),
                _ => target.set(MinHeight(S::Px(r.between(10, 120)))),
            }
        }
        6 => {
            let at = r.between(1, count as u16 - 1) as usize;
            root.children.insert(
                at,
                fixed_box(r.between(10, 40), r.between(20, 70))
                    .with(Float(r.pick(&[FloatSide::Left, FloatSide::Right])))
                    .with(MarginBottom(margin(r, false))),
            );
            let after = r.between(at as u16 + 1, count as u16) as usize;
            let side = r.pick(&[
                ClearSide::None,
                ClearSide::Left,
                ClearSide::Right,
                ClearSide::Both,
            ]);
            let target = &mut root.children[after];
            if side != ClearSide::None {
                target.set(Clear(side));
            }
            if r.chance(3) {
                target.children.clear();
                target.properties.retain(|p| {
                    !matches!(
                        p.kind(),
                        crate::property::Kind::Height | crate::property::Kind::Width
                    )
                });
            }
        }
        _ => (),
    }
    root
}

pub(super) const SIZING: &[&str] = &[
    "intrinsic column",
    "content-sized row in a definite grid",
    "ratio alone",
    "ratio with content",
    "ratio with conflicting limits",
    "definite percentage heights",
    "indefinite percentage heights",
];

fn sized_item(r: &mut Random) -> Node {
    use exact_layout::BoxSizing as BS;
    let mut item = Node::default().with(BoxSizing(r.pick(&[BS::ContentBox, BS::BorderBox])));
    if r.chance(2) {
        item.set(PaddingTop(E::Px(r.between(0, 9))));
    }
    if r.chance(2) {
        item.set(PaddingLeft(E::Px(r.between(0, 7))));
    }
    if r.chance(2) {
        item.set(BorderRight(Border(r.pick(&[1, 2, 3]))));
    }
    item
}

fn intrinsic(r: &mut Random) -> Track {
    let fit = Track::FitContent(E::Px(r.between(20, 90)));
    r.pick(&[
        Track::Breadth(Breadth::MIN_CONTENT),
        Track::Breadth(Breadth::MAX_CONTENT),
        fit,
        Track::Breadth(Breadth::AUTO),
    ])
}

pub(super) fn sizing(r: &mut Random, scenario: usize) -> Node {
    let width = r.between(80, 200);
    let mut root = Node::default().with(Width(S::Px(width + 19)));
    match scenario {
        0 | 1 => {
            root.set(Display(D::Grid));
            let tracks = r.between(1, 3);
            let template = |r: &mut Random| {
                let mut list: Vec<_> = (0..tracks).map(|_| intrinsic(r)).collect();
                if r.chance(2) {
                    list.push(Track::fixed(r.between(10, 30)));
                }
                Template::tracks(list)
            };
            if scenario == 0 {
                root.set(GridColumns(template(r)));
            } else {
                // A definite height leaves space an `auto` row takes and a
                // content-sized row does not.
                root.set(GridRows(template(r)));
                root.set(Height(S::Px(r.between(80, 200))));
            }
            for _ in 0..r.between(1, 4) {
                let mut item = sized_item(r);
                if r.chance(4) {
                    item = fixed_box(r.between(8, 40), r.between(8, 30));
                } else {
                    item.text = words(r, 1, 8);
                    if scenario == 1 && r.chance(2) {
                        item.set(Width(S::Px(r.between(30, 100))));
                    }
                }
                root.children.push(item);
            }
        }
        2..=4 => {
            for _ in 0..r.between(1, 3) {
                let mut item = sized_item(r);
                item.set(AspectRatio([r.between(1, 9), r.between(1, 9)].ratio()));
                if r.chance(2) {
                    item.set(Width(S::Px(r.between(20, width))));
                } else if r.chance(2) {
                    item.set(Height(S::Px(r.between(10, width / 2))));
                }
                if scenario == 3 {
                    item.text = words(r, 1, 8);
                    for _ in 0..r.between(0, 2) {
                        item.children
                            .push(fixed_box(r.between(5, 30), r.between(5, 80)));
                    }
                }
                if scenario == 4 {
                    item.set(MinWidth(S::Px(r.between(10, 120))));
                    item.set(MaxWidth(Maximum::Length(E::Px(r.between(30, 150)))));
                    item.set(MinHeight(S::Px(r.between(5, 60))));
                    item.set(MaxHeight(Maximum::Length(E::Px(r.between(20, 90)))));
                }
                root.children.push(item);
            }
            scatter(r, &mut root.children, 1);
        }
        5 | 6 => {
            if scenario == 5 {
                root.set(Height(S::Px(r.between(60, 220))));
            }
            let mut chain = fixed_box(r.between(10, 30), r.between(5, 30));
            for _ in 0..r.between(1, 4) {
                let mut parent = sized_item(r).with(Height(S::Percent(
                    r.pick(&[25, 29, 37, 48, 50, 75, 77, 80]),
                )));
                parent.children.push(chain);
                if r.chance(3) {
                    parent.children.push(filler(r));
                }
                chain = parent;
            }
            root.children.push(chain);
            scatter(r, &mut root.children, 1);
        }
        _ => unreachable!(),
    }
    root
}

pub(super) const REPLACED: &[&str] = &[
    "both dimensions automatic",
    "specified width",
    "specified height",
    "both dimensions specified",
    "authored preferred ratio",
    "minimum and maximum sizes",
    "flex item under space pressure",
    "grid item under space pressure",
];

fn image(r: &mut Random, scenario: usize) -> Node {
    use exact_layout::BoxSizing as BS;
    let mut leaf = Node {
        element: Element::image(r.between(8, 120), r.between(8, 90)),
        ..Node::default()
    };
    if r.chance(2) {
        leaf.set(Display(D::Block));
    }
    if r.chance(3) {
        leaf.set(BoxSizing(BS::BorderBox));
        leaf.set(PaddingTop(E::Px(r.between(1, 5))));
        leaf.set(BorderLeft(Border(r.pick(&[1, 2, 3]))));
    }
    match scenario {
        0 => {}
        1 => leaf.set(Width(S::Px(r.between(10, 120)))),
        2 => leaf.set(Height(S::Px(r.between(10, 90)))),
        3 => {
            leaf.set(Width(S::Px(r.between(10, 110))));
            leaf.set(Height(S::Px(r.between(10, 70))));
        }
        4 => {
            leaf.set(AspectRatio([r.between(1, 9), r.between(1, 9)].ratio()));
            if r.chance(2) {
                leaf.set(Width(S::Px(r.between(20, 100))));
            } else if r.chance(2) {
                leaf.set(Height(S::Px(r.between(10, 60))));
            }
        }
        5 => {
            leaf.set(MinWidth(S::Px(r.between(10, 90))));
            leaf.set(MaxWidth(Maximum::Length(E::Px(r.between(20, 100)))));
            leaf.set(MinHeight(S::Px(r.between(5, 40))));
            leaf.set(MaxHeight(Maximum::Length(E::Px(r.between(10, 60)))));
        }
        _ => {
            leaf.set(Width(S::Percent(r.pick(&[37, 53, 75, 100]))));
            if r.chance(2) {
                leaf.set(MaxHeight(Maximum::Length(E::Px(r.between(10, 50)))));
            }
        }
    }
    leaf
}

pub(super) fn replaced(r: &mut Random, scenario: usize) -> Node {
    let context = match scenario {
        6 => D::Flex,
        7 => D::Grid,
        _ => r.pick(&[D::Block, D::Flex, D::Grid]),
    };
    let width = if scenario < 6 {
        r.between(80, 200)
    } else {
        r.between(30, 70)
    };
    let mut root = Node::default()
        .with(Width(S::Px(width)))
        .with(Display(context));
    let mut children: Vec<Node> = (0..r.between(1, 3)).map(|_| image(r, scenario)).collect();
    for _ in 0..r.between(0, 2) {
        children.push(fixed_box(r.between(8, 30), r.between(8, 30)));
    }
    r.shuffle(&mut children);
    if context == D::Grid {
        let columns = (0..r.between(1, 3))
            .map(|_| {
                let fixed = Track::fixed(r.between(10, 40));
                r.pick(&[
                    Track::Breadth(Breadth::fr(1)),
                    fixed,
                    Track::Breadth(Breadth::AUTO),
                ])
            })
            .collect();
        root.set(GridColumns(Template::tracks(columns)));
    }
    if context == D::Block && r.chance(2) {
        root.text = words(r, 1, 4);
    }
    if r.chance(3) {
        // Some of the children sit in a block of their own.
        let at = r.below(children.len() as u64) as usize;
        let mut group = Node::default();
        group.children = children.split_off(at);
        if r.chance(2) {
            group.text = words(r, 1, 3);
        }
        children.push(group);
    }
    root.children = children;
    nest(r, root, 2)
}

pub(super) const DEEP: &[&str] = &[
    "a block root over a flex column and a grid",
    "a grid inside flex, one level deeper",
    "alternating grid and flex, two levels deeper",
];

pub(super) fn deep(r: &mut Random, scenario: usize) -> Node {
    use exact_layout::FlexDirection as F;
    let text_case = r.pick(&[4, 5]);
    let inline_case = r.below(INLINE.len() as u64) as usize;
    let float_case = r.below(FLOATS.len() as u64) as usize;
    let scroll_case = r.below(4) as usize;
    let margin_case = r.pick(&[0, 2, 3, 6]);
    let sizing_case = if scenario == 0 {
        r.pick(&[0, 1, 2, 4])
    } else {
        r.below(5) as usize
    };
    let replaced_case = r.below(REPLACED.len() as u64) as usize;

    let mut flow = Node::default()
        .with(Width(S::Px(r.between(200, 250))))
        .with(Display(D::Flex))
        .with(FlexDirection(F::Column));
    flow.children = vec![
        wrapping(r, text_case),
        inline(r, inline_case),
        floats(r, float_case),
        sizing(r, sizing_case),
    ];
    r.shuffle(&mut flow.children);

    let mut grid = Node::default()
        .with(Width(S::Px(r.between(190, 240))))
        .with(Display(D::Grid))
        .with(GridColumns(Template::tracks(vec![Track::Breadth(
            Breadth::fr(1),
        )])));
    grid.children = vec![
        scroll(r, scroll_case),
        margins(r, margin_case),
        replaced(r, replaced_case),
    ];
    r.shuffle(&mut grid.children);
    for _ in 0..r.below(4) {
        let section = if r.chance(2) { &mut flow } else { &mut grid };
        let index = r.below(section.children.len() as u64 + 1) as usize;
        section.children.insert(
            index,
            fixed_box(r.between(10, 70), r.between(4, 12)).with(MarginTop(Px(r.pick(&[-2, 0, 4])))),
        );
    }
    for level in 0..scenario {
        let mut parent = Node::default()
            .with(Display(if level == 0 { D::Grid } else { D::Flex }))
            .with(Width(S::Px(256)));
        parent.children.push(grid);
        grid = parent;
    }
    let mut root = Node::default()
        .with(Width(S::Px(r.between(510, 620))))
        .with(Display(if scenario == 0 { D::Block } else { D::Flex }));
    root.children = vec![flow, grid];
    if r.chance(2) {
        root.children.reverse();
    }
    root
}
