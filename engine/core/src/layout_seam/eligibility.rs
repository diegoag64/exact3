//! Which solver questions an admitted tree can issue.
use crate::style_ir::{
    ComputedStyle, Display, FlexDirection, StyleOperand, StylePropId as P, StyleRule,
    StyleValue as V,
};

#[derive(Default)]
pub struct BoxStyle {
    style: ComputedStyle,
    inset: bool,
    pub text: bool,
    pub button: bool,
    leaf: bool,
}

pub struct BindingUse<'a> {
    pub name: &'a str,
    pub style: Option<(P, Option<V>)>,
    pub edge: Option<(P, usize)>,
    pub text: bool,
}
pub struct BoxKind {
    pub text: bool,
    pub button: bool,
    pub control: bool,
    pub image: bool,
}
impl BoxStyle {
    /// Check declarations in wire order, before constructing the retained layout.
    pub fn inspect<'a>(
        kind: BoxKind,
        direct_child: bool,
        bindings: impl Iterator<Item = BindingUse<'a>>,
        mut gap: impl FnMut(alloc::string::String),
    ) -> Self {
        let mut result = Self {
            leaf: kind.text || kind.image,
            text: kind.text,
            button: kind.button,
            ..Self::default()
        };
        // A node starts from the rule translation installs before its declarations.
        let initial = StyleRule::initial_content_box();
        if let StyleOperand::Implied(v) = initial.operand {
            result.apply(initial.property, v);
        }
        let mut edges = Edges::default();
        let mut styles = alloc::collections::BTreeMap::new();
        for b in bindings {
            let value = b.style.and_then(|(_, v)| v);
            if let Some((p, v)) = b.style {
                // A dynamic duplicate needs the last declaration to keep precedence
                // even on turns when only the earlier declaration is invalidated.
                if styles
                    .insert(b.name, v.is_none())
                    .is_some_and(|dynamic| dynamic || v.is_none())
                {
                    gap("style-binding.duplicate-computed".into());
                }
                if let Some(v) = v {
                    result.apply(p, v);
                    if let Some(key) =
                        p.admission_gap(v, kind.control && !kind.button, direct_child)
                    {
                        gap(key.into());
                    }
                }
            }
            if b.text && !kind.text {
                gap("prop.text.non-text-node".into());
            }
            if b.name == "prop.imageSource" {
                if !kind.image {
                    gap("prop.imageSource.non-image-node".into());
                }
                if !direct_child && kind.image {
                    gap("layout.image-paint-order".into());
                }
            }
            if let Some((p, side)) = b.edge {
                edges.set(p, side, b.name, value);
            }
        }
        if kind.image && !result.sized_image() {
            gap("layout.image-intrinsics".into());
        }
        for key in edges.nonuniform() {
            gap(alloc::format!("nonuniform.{key}"));
        }
        result
    }
}
impl BoxStyle {
    pub fn apply(&mut self, property: P, value: V) {
        match (property, value) {
            (P::SHRINK, V::Factor(bits)) => self.style.shrink_bits = bits,
            (P::WIDTH, v) => self.style.width = v,
            (P::HEIGHT, v) => self.style.height = v,
            (P::DISPLAY, V::Display(v)) => self.style.display = v,
            (P::FLEX_DIRECTION, V::FlexDirection(v)) => self.style.flex_direction = v,
            (P::ALIGN, V::Align(v)) => self.style.align = v,
            (P::GAP, v) => self.style.gap = v,
            (P::BOX_SIZING, V::Keyword(k)) => self.style.border_box = k == 1,
            (P::PADDING, v) => {
                self.inset |= v != V::Length(0);
                self.style.padding = v;
            }
            (P::BORDER, v) => {
                self.inset |= v != V::Length(0);
                self.style.border = v;
            }
            _ => {}
        }
    }

    fn axis(&self, horizontal: bool) -> V {
        if horizontal {
            self.style.width
        } else {
            self.style.height
        }
    }

    fn content_size(&self, horizontal: bool) -> Option<i32> {
        let V::Length(n) = self.axis(horizontal) else {
            return None;
        };
        if !self.style.border_box {
            return Some(n);
        }
        let (V::Length(p), V::Length(b)) = (self.style.padding, self.style.border) else {
            return None;
        };
        Some(n.saturating_sub(p.checked_add(b)?.checked_mul(2)?).max(0))
    }

    // The host publishes binary32 points. An admitted definite percentage must give
    // precisely the same answer on the solver grid for this containing block.
    fn percentage(p: i32, basis: i32) -> Option<i32> {
        let css = (f64::from(p) / 100.) as f32;
        let px = (basis as f32 / 64.) * (css / 100.);
        let units = V::Percent(p).length(basis).ok()??;
        (f64::from(px) * 64. == f64::from(units)).then_some(units)
    }
    pub fn sized_image(&self) -> bool {
        matches!(self.style.width, V::Length(_)) && matches!(self.style.height, V::Length(_))
    }
    fn main_size(&self, direction: FlexDirection) -> Option<i32> {
        let size = match direction {
            FlexDirection::Row => self.style.width,
            FlexDirection::Column => self.style.height,
        };
        match size {
            V::Length(px) if !self.inset => Some(px),
            V::Auto if self.button && !self.inset => Some(
                crate::style_ir::named::BUTTON_SIZE
                    [usize::from(direction == FlexDirection::Column)],
            ),
            _ => None,
        }
    }
}

/// Uniform edge groups in the small solver. Absent sides have the initial zero length.
#[derive(Default)]
pub struct Edges<'a>(
    alloc::collections::BTreeMap<P, (alloc::vec::Vec<Option<V>>, alloc::vec::Vec<&'a str>)>,
);
impl<'a> Edges<'a> {
    pub fn set(&mut self, property: P, side: usize, key: &'a str, value: Option<V>) {
        let count = if property == P::GAP { 2 } else { 4 };
        let group = self
            .0
            .entry(property)
            .or_insert_with(|| (alloc::vec![Some(V::Length(0)); count], Default::default()));
        group.0[side] = value;
        group.1.push(key);
    }
    pub fn nonuniform(self) -> impl Iterator<Item = &'a str> {
        self.0
            .into_values()
            .filter_map(|(values, keys)| {
                let mut known = values.into_iter().flatten();
                known
                    .next()
                    .is_some_and(|v| known.any(|other| other != v))
                    .then_some(keys)
            })
            .flatten()
    }
}

#[derive(Default)]
pub struct Children {
    visible: i64,
    size: i64,
    unknown: bool,
    intrinsic_min: bool,
}

impl Children {
    pub fn add(&mut self, parent: &BoxStyle, child: &BoxStyle) {
        if child.style.display == Display::None {
            return;
        }

        self.visible += 1;
        let horizontal = parent.style.flex_direction == FlexDirection::Row;
        let main = match child.axis(horizontal) {
            V::Percent(p) if !child.inset => parent
                .content_size(horizontal)
                .and_then(|n| BoxStyle::percentage(p, n)),
            _ => child.main_size(parent.style.flex_direction),
        };
        match main {
            Some(size) => self.size += i64::from(size),
            None => self.unknown = true,
        }
    }
}
impl BoxStyle {
    /// `in_row`: the parent is a flex row, whose stretch can give an automatic height a
    /// definite size.
    pub fn gaps(&self, kids: &Children, repeated: bool, in_row: bool, mut gap: impl FnMut(&str)) {
        let style = &self.style;
        // A line whose main size is automatic and not stretched takes its content's size
        // and never shrinks.
        let indefinite =
            style.flex_direction == FlexDirection::Column && style.height == V::Auto && !in_row;
        // An automatic column adds its padding and gaps to its items' measured sizes and
        // takes them off again in binary32; a rounding loss shrinks the items there.
        if !self.button
            && indefinite
            && style.display == Display::Flex
            && (self.inset || style.gap != V::Length(0))
            && (kids.unknown || repeated)
        {
            gap("layout.flex-shrink");
        }
        if !self.button
            && !indefinite
            && style.display == Display::Flex
            && (kids.visible > 0 || repeated)
        {
            let fits = !repeated
                && match (self.main_size(style.flex_direction), style.gap) {
                    (Some(main), V::Length(spacing)) if !kids.unknown => {
                        kids.size + (kids.visible - 1) * i64::from(spacing) <= i64::from(main)
                    }
                    _ => false,
                };
            if !fits {
                gap("layout.flex-shrink");
                if style.flex_direction == FlexDirection::Row && (kids.intrinsic_min || repeated) {
                    gap("layout.flex-min-content");
                }
            }
        }
    }
}

/// Check a validated acyclic tree, including parents with repeated children.
pub fn tree_gaps(
    boxes: &[BoxStyle],
    parent: impl Fn(usize) -> Option<usize>,
    repeated_parents: impl Iterator<Item = usize>,
    mut gap: impl FnMut(&str),
) {
    use super::MAX_LAYOUT_DEPTH;
    use alloc::{vec, vec::Vec};
    let mut children: Vec<_> = (0..boxes.len()).map(|_| Children::default()).collect();
    let mut contains = vec![false; boxes.len()];
    for i in (0..boxes.len()).filter_map(&parent) {
        contains[i] = true;
    }
    let mut repeated = vec![false; boxes.len()];
    for id in repeated_parents {
        repeated[id] = true;
        if boxes[id].leaf {
            gap("regions.container");
        }
    }
    for (node, child) in boxes.iter().enumerate() {
        if let V::Percent(p) = child.style.padding {
            if parent(node)
                .and_then(|i| boxes[i].content_size(true))
                .and_then(|size| BoxStyle::percentage(p, size))
                .is_none()
            {
                gap("layout.percentage");
            }
        }
        for horizontal in [true, false] {
            if let V::Percent(p) = child.axis(horizontal) {
                let safe = parent(node).is_some_and(|i| {
                    let container = &boxes[i];
                    if let Some(size) = container.content_size(horizontal) {
                        return BoxStyle::percentage(p, size).is_some();
                    }
                    // An automatic column or block height is indefinite unless its row
                    // parent can stretch it. The child's percentage then behaves as auto.
                    !horizontal
                        && container.style.height == V::Auto
                        && !container.button
                        && parent(i).is_none_or(|g| {
                            boxes[g].style.display != Display::Flex
                                || boxes[g].style.flex_direction != FlexDirection::Row
                        })
                });
                if !safe {
                    gap("layout.percentage");
                }
            }
        }
        if let Some(i) = parent(node) {
            if boxes[i].leaf {
                gap("nodes.parent.non-container");
            }
            // The current engine gives a hidden box's descendants empty frames.
            if boxes[i].style.display == Display::None {
                gap("layout.hidden-subtree");
            }
            children[i].add(&boxes[i], child);
            if child.style.display != Display::None && child.style.shrink() != 0. {
                children[i].intrinsic_min |=
                    !child.button && (child.text || contains[node] || repeated[node]);
            }
        }
    }
    let mut depths = vec![0; boxes.len()];
    let mut path = Vec::new();
    for (i, (style, kids)) in boxes.iter().zip(children).enumerate() {
        let in_row = parent(i).is_some_and(|p| {
            let s = &boxes[p].style;
            s.display == Display::Flex && s.flex_direction == FlexDirection::Row
        });
        style.gaps(&kids, repeated[i], in_row, &mut gap);
        // Validation has already established an acyclic parent chain. Cache
        // each depth once, including when parents follow children on the wire.
        let mut at = Some(i);
        while let Some(j) = at.filter(|&j| depths[j] == 0) {
            path.push(j);
            at = parent(j);
        }
        let mut depth = at.map_or(0, |j| depths[j]);
        while let Some(j) = path.pop() {
            depth += 1;
            depths[j] = depth;
        }
        if depths[i] > MAX_LAYOUT_DEPTH {
            gap("layout.depth");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether an admitted box and the solver's box, built from the rules translation
    /// installs on every node, size padding and borders alike.
    fn one_box(admitted: &ComputedStyle) -> bool {
        let mut solved = ComputedStyle::default();
        let initial = StyleRule::initial_content_box();
        let StyleOperand::Implied(v) = initial.operand else {
            return false;
        };
        solved.apply(initial.property, v, 16 * 64).unwrap();
        admitted.border_box == solved.border_box && !solved.border_box
    }

    fn admitted() -> ComputedStyle {
        let kind = BoxKind {
            text: false,
            button: false,
            control: false,
            image: false,
        };
        BoxStyle::inspect(kind, true, core::iter::empty(), |_| {}).style
    }

    #[test]
    fn admission_and_translation_start_from_one_box() {
        assert!(one_box(&admitted()));
    }

    /// Seed: the solver's own default (border-box) standing in for admission's box.
    #[test]
    fn a_box_other_than_the_translated_one_is_refused() {
        assert!(!one_box(&ComputedStyle::default()));
    }
}
