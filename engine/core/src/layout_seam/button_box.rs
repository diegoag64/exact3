//! A block button box's safe centring: linked by a plan that has a button box.
use super::*;
use crate::style_ir::{FlexDirection, StyleValue as V};

/// Moves a block button box's children down by half the space its definite inner
/// height leaves below its content, and never up: the safe centring the current
/// engine gives a button's anonymous content box, in binary32 points. An absolutely
/// positioned child is outside that box and stays at its insets.
pub(super) fn centre(
    seam: &mut LayoutSeam,
    id: SlotId,
    inner: Option<i32>,
    measured: Measurement,
    precise: Option<[f32; 3]>,
    j: &mut TxnJournal,
) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
    let Some(inner) = inner else {
        return Ok((measured, precise));
    };
    let content = precise.map_or(points(measured.height), |p| p[1]);
    // Under a unit, the space is the grid's rounding of an extent the content set.
    let offset = ((points(inner) - content) / 2.).max(0.);
    if offset < 1. / 64. {
        return Ok((measured, precise));
    }
    let units = point_units(offset)?;
    let mut child = seam.row(id)?.first;
    while let Some(c) = child {
        if seam.row(c)?.style.absolute {
            child = seam.row(c)?.next;
            continue;
        }
        let row = seam.edit(c, j)?;
        let mut frame = row.points();
        frame[1] += offset;
        row.rect.y = add(row.rect.y, units)?;
        row.precise = PointFrame::pack(frame, row.rect, row.baseline);
        child = row.next;
    }
    let measured = Measurement {
        baseline: add(measured.baseline, units)?,
        ..measured
    };
    Ok((measured, precise.map(|[w, h, b]| [w, h, b + offset])))
}

/// The button boxes the core lays out, as admission checks them.
pub(super) fn admit(
    boxes: &[eligibility::BoxStyle],
    tree: &eligibility::Tree<'_>,
    gap: &mut dyn FnMut(&str),
) {
    // A button box with an automatic width that its parent does not stretch takes its
    // fit-content width, which needs its content's intrinsic widths in points; the core
    // lays out a button box whose width is definite or stretched.
    for (node, b) in boxes.iter().enumerate() {
        if !b.button_box || b.style.width != V::Auto || b.style.display == Display::None {
            continue;
        }
        let stretched = tree.layout_parent(node).is_some_and(|p| {
            let s = &boxes[p].style;
            s.display == Display::Flex
                && s.flex_direction == FlexDirection::Column
                && s.align == crate::style_ir::Align::Stretch
                && matches!(b.style.align_self, 0 | 1 | 7)
        });
        if !stretched {
            gap("layout.button-box-fit");
        }
    }
}
