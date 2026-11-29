//! Absolutely positioned boxes, out of flow: linked by a plan that has one.
use super::*;
use crate::style_ir::StyleValue as V;

/// Lays out each absolutely positioned child of a box whose border box is `outer`:
/// out of flow, sized by its insets or its own size, and placed at its insets from the
/// box's edges, as the current engine places one in its containing block: by its left
/// inset where it has one and otherwise by its right, in either direction. A hidden
/// child keeps the empty frame at the origin the current engine gives it. Admission has
/// proved that block is this box's border box.
pub(super) fn place(
    seam: &mut LayoutSeam,
    id: SlotId,
    outer: [i32; 2],
    j: &mut TxnJournal,
    links: &LayoutLinks,
    depth: u16,
) -> Result<(), CoreFault> {
    let mut child = seam.row(id)?.first;
    while let Some(c) = child {
        let row = seam.row(c)?;
        child = row.next;
        if !row.style.absolute {
            continue;
        }
        let [top, right, bottom, left] = row.style.insets();
        let edge = box_edges(&row.style, outer[0])?;
        let edges = [add(edge[1], edge[3])?, add(edge[0], edge[2])?];
        let border_box = row.style.border_box;
        // A declared size is the content box's unless the box sizes its border box.
        let span = |a: Option<i32>, b: Option<i32>, size: StyleValue, axis: usize| {
            let extent = outer[axis];
            match (a, b, size) {
                (Some(a), Some(b), StyleValue::Auto) => {
                    Ok(extent.saturating_sub(a).saturating_sub(b).max(edges[axis]))
                }
                (Some(_), None, size) | (None, Some(_), size) => {
                    let n = size.length(extent)?.ok_or(CoreFault::InvalidPlan)?;
                    if border_box {
                        Ok(n.max(edges[axis]))
                    } else {
                        add(n.max(0), edges[axis])
                    }
                }
                _ => Err(CoreFault::InvalidPlan),
            }
        };
        let w = span(left, right, row.style.width, 0)?;
        let h = span(top, bottom, row.style.height, 1)?;
        let hidden = row.style.display == Display::None;
        let offer = Available {
            space: Constraints::new(outer[0], outer[1]),
            assigned: [Some(w), Some(h)],
            unwrapped: false,
            definite_height_basis: true,
            flex_item: false,
            fill_width: true,
            fill_height: true,
        };
        seam.solve(c, offer, j, links, depth + 1)?;
        if !hidden && top.is_some() && bottom.is_some() {
            refuse_shrink(seam, c)?;
        }
        let x = match (left, right) {
            _ if hidden => 0,
            (Some(left), _) => left,
            (None, Some(right)) => outer[0]
                .checked_sub(add(right, w)?)
                .ok_or(CoreFault::IntegerOverflow)?,
            (None, None) => return Err(CoreFault::InvalidPlan),
        };
        let y = if hidden {
            0
        } else {
            top.ok_or(CoreFault::InvalidPlan)?
        };
        let row = seam.row(c)?;
        if (row.rect.x, row.rect.y) != (x, y) {
            let row = seam.edit(c, j)?;
            let mut frame = row.points();
            frame[0] = points(x);
            frame[1] = points(y);
            row.rect.x = x;
            row.rect.y = y;
            row.precise = PointFrame::pack(frame, row.rect, row.baseline);
        }
    }
    Ok(())
}

/// A column whose height its insets give has a definite height admission cannot
/// read, so this is the one refusal known only once the viewport is. Its items keep
/// their sizes while they fit, and the core lays out fixed items and native buttons
/// that overflow it as the current engine does, without shrinking them. Where they
/// overflow it and an item with a declared height, a limit or scrolling overflow can
/// shrink, the current engine shrinks that item and the core refuses the layout rather
/// than publish a different one.
fn refuse_shrink(seam: &LayoutSeam, c: SlotId) -> Result<(), CoreFault> {
    use crate::style_ir::FlexDirection;
    let row = seam.row(c)?;
    let style = &row.style;
    if style.display != Display::Flex || style.flex_direction != FlexDirection::Column {
        return Ok(());
    }
    let edge = box_edges(style, row.rect.width)?;
    let inner = row.rect.height - edge[0] - edge[2];
    let gap = dimension(style.gap[0], row.rect.width)?;
    let (mut sum, mut items, mut shrinks) = (0i64, 0i64, false);
    let mut child = row.first;
    while let Some(id) = child {
        let item = seam.row(id)?;
        child = item.next;
        if item.style.absolute || !item.participates {
            continue;
        }
        let s = &item.style;
        sum += i64::from(item.rect.height);
        items += 1;
        // A native button keeps its size, as in the current engine; a box whose
        // overflow scrolls, declared or implied by a scroll view, can shrink.
        shrinks |= s.shrink() != 0.
            && (s.height != V::Auto
                || item.overflow() != [0; 2]
                || s.limits[0][1] != V::Auto
                || s.limits[1][1] != V::Auto);
    }
    let total = sum + i64::from(gap) * (items - 1).max(0);
    if shrinks && total > i64::from(inner) {
        return Err(CoreFault::ShrinkUnsupported);
    }
    Ok(())
}

/// The absolutely positioned boxes the core lays out, as admission checks them.
pub(super) fn admit(
    boxes: &[eligibility::BoxStyle],
    tree: &eligibility::Tree<'_>,
    gap: &mut dyn FnMut(&str),
) {
    // An absolutely positioned box is placed at its insets in its parent's box, out of
    // flow, as the current engine places it in its containing block. The core lays out
    // the case where the two agree and the box's size follows from its insets: the
    // parent is positioned or the document root, its size is definite and it has no
    // border; vertically both insets are lengths and the height automatic, or the top
    // and the height are lengths and the bottom automatic; horizontally the same with
    // the left inset, or the right inset and the width with the left automatic. The
    // current engine reads the left inset first in either direction, and so does the
    // core. Every box beside it in the parent is positioned too, so the tree order is
    // the paint order.
    for (node, b) in boxes.iter().enumerate() {
        if !b.style.absolute {
            continue;
        }
        let Some(p) = tree.layout_parent(node) else {
            gap("layout.absolute-containing-block");
            continue;
        };
        let at = &boxes[p];
        let root = tree.parent(p).is_none() && tree.document_root(p);
        let whole = |v: V| matches!(v, V::Length(_)) || root && v == V::Percent(100_00);
        if !(at.style.relative || root && !at.style.absolute)
            || at.leaf
            || at.scroll
            || at.style.painted_border() != [0.; 4]
            || at.style.border != V::Length(0)
            || !whole(at.style.width)
            || !whole(at.style.height)
        {
            gap("layout.absolute-containing-block");
        }
        let length = |v: Option<V>| matches!(v, Some(V::Length(_)));
        let axis = |start, end: Option<V>, size: V| {
            length(start) && length(end) && size == V::Auto
                || length(start) && end.is_none() && length(Some(size))
        };
        let [top, right, bottom, left] = b.insets;
        let from_right = left.is_none() && length(right) && length(Some(b.style.width));
        if !axis(top, bottom, b.style.height)
            || !(axis(left, right, b.style.width) || from_right)
            || b.style.limits.iter().flatten().any(|&v| v != V::Auto)
        {
            gap("layout.absolute-geometry");
        }
        // With both inline insets and an automatic width, the current engine places a
        // box under a right-to-left containing block from its right inset where the
        // width floors; the core reads the left. Such a box is refused under a
        // containing block whose direction is, or a run can make, right to left.
        if length(left)
            && length(right)
            && b.style.width == V::Auto
            && right_to_left(boxes, tree, p)
        {
            gap("layout.absolute-rtl-insets");
        }
        let beside = (0..boxes.len()).filter(|&i| i != node && tree.layout_parent(i) == Some(p));
        if beside.clone().any(|i| !boxes[i].style.absolute) {
            gap("layout.positioned-paint-order");
        }
    }
}

/// Whether the nearest declared direction of a box or its ancestors is, or a run can
/// make it, right to left.
fn right_to_left(
    boxes: &[eligibility::BoxStyle],
    tree: &eligibility::Tree<'_>,
    node: usize,
) -> bool {
    let mut at = Some(node);
    for _ in 0..=MAX_LAYOUT_DEPTH {
        let Some(j) = at else { break };
        if let Some(rtl) = boxes[j].rtl {
            return rtl;
        }
        at = tree.layout_parent(j);
    }
    false
}
