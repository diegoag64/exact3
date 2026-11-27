//! Static box constraints that can be solved without flex shrink or line measurement.
use crate::style_ir::{
    Align, ComputedStyle, Display, FlexDirection, StylePropId as P, StyleValue as V,
};

#[derive(Default)]
pub struct BoxStyle {
    style: ComputedStyle,
    inset: bool,
}

impl BoxStyle {
    pub fn apply(&mut self, property: P, value: V) {
        match (property, value) {
            (P::WIDTH, v) => self.style.width = v,
            (P::HEIGHT, v) => self.style.height = v,
            (P::DISPLAY, V::Display(v)) => self.style.display = v,
            (P::FLEX_DIRECTION, V::FlexDirection(v)) => self.style.flex_direction = v,
            (P::ALIGN, V::Align(v)) => self.style.align = v,
            (P::GAP, v) => self.style.gap = v,
            (P::PADDING | P::BORDER, v) => self.inset |= v != V::Length(0),
            _ => {}
        }
    }

    fn main_size(&self, direction: FlexDirection) -> Option<i32> {
        let size = match direction {
            FlexDirection::Row => self.style.width,
            FlexDirection::Column => self.style.height,
        };
        match size {
            V::Length(px) if !self.inset => Some(px),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct Children {
    visible: i64,
    size: i64,
    unknown: bool,
    first_height: Option<i32>,
    different_heights: bool,
    indefinite_height: bool,
}

impl Children {
    pub fn add(&mut self, parent: &BoxStyle, child: &BoxStyle) {
        if child.style.display == Display::None {
            return;
        }

        self.visible += 1;
        match child.main_size(parent.style.flex_direction) {
            Some(size) => self.size += i64::from(size),
            None => self.unknown = true,
        }
        let height = match child.style.height {
            V::Length(px) => Some(px),
            _ => None,
        };
        if self.visible == 1 {
            self.first_height = height;
        } else {
            self.different_heights |= height != self.first_height;
        }
        self.indefinite_height |= height.is_none();
    }
}
impl BoxStyle {
    pub fn gaps(&self, kids: &Children, repeated: bool, mut gap: impl FnMut(&str)) {
        let style = &self.style;
        if style.display != Display::None
            && self.inset
            && (style.width != V::Auto || style.height != V::Auto)
        {
            gap("layout.content-box");
        }
        if style.display == Display::Flex && (kids.visible > 0 || repeated) {
            let fits = !repeated
                && match (self.main_size(style.flex_direction), style.gap) {
                    (Some(main), V::Length(spacing)) if !kids.unknown => {
                        kids.size + (kids.visible - 1) * i64::from(spacing) <= i64::from(main)
                    }
                    _ => false,
                };
            if !fits {
                gap("layout.flex-shrink");
            }
            // An intrinsic line can offset shorter children or stretch an
            // auto-height child to a taller sibling's height.
            if style.flex_direction == FlexDirection::Row
                && !matches!(style.height, V::Length(_))
                && (kids.visible > 1 || repeated)
                && match style.align {
                    Align::Start => false,
                    Align::Center | Align::End => {
                        repeated || kids.different_heights || kids.indefinite_height
                    }
                    Align::Stretch => repeated || kids.indefinite_height,
                }
            {
                gap("layout.flex-line-cross-size");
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
    for (node, child) in boxes.iter().enumerate() {
        if let Some(i) = parent(node) {
            children[i].add(&boxes[i], child);
        }
    }
    let mut repeated = vec![false; boxes.len()];
    for id in repeated_parents {
        repeated[id] = true;
    }
    let mut depths = vec![0; boxes.len()];
    let mut path = Vec::new();
    for (i, (style, kids)) in boxes.iter().zip(children).enumerate() {
        style.gaps(&kids, repeated[i], &mut gap);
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
