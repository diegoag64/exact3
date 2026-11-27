//! Relative offsets (CSS Position 3 §3.3). The resumable positioning step
//! lives with block layout, which holds absolute positioning.
use crate::*;

type U = LayoutUnit;
const Z: U = U::ZERO;

/// CSS Position 3 §3.3 resolves over-constrained insets from the start edge.
pub fn relative_offset(
    inset: [LengthValue; 4],
    basis: [Option<U>; 2],
    writing: Writing,
    calc: &CalcTable,
) -> Result<LayoutPoint, UnitDiagnostic> {
    let [width, height] = if writing.mode == WritingMode::HorizontalTb {
        basis
    } else {
        [basis[1], basis[0]]
    };
    let [top, right, bottom, left] = resolve_lengths(inset, [height, width, height, width], calc)?;
    let reverse = writing.reversed_physical_axes();
    let shift = |reversed, near, far: Option<U>| {
        let far = far.map(|v| Z - v);
        if reversed { far.or(near) } else { near.or(far) }.unwrap_or(Z)
    };
    Ok(LayoutPoint {
        x: shift(reverse[0], left, right),
        y: shift(reverse[1], top, bottom),
    })
}
