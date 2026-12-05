//! The range of a font size (LLP 1190), and the one function that answers it.
use crate::{layout_seam::LayoutRefusalKey, CoreFault};

/// The multiple the range's end is cut at: ten, the width in sizes of the field sample
/// on one line, twenty characters that the grid measurer advances half the size each.
/// It bounds nothing else made of a size: the sample wrapped to a character a line is
/// twenty sizes tall and a text area's forty, checked where the measurement returns.
const WIDEST: i32 = 10;
/// The range's end in sixty-fourths of a point. The layout's coordinates are
/// sixty-fourths in 32 bits, and the end is the largest whole number of points whose
/// tenfold is a coordinate: 3,355,443 points. The range is a rule of a size's producers,
/// whose results pass [`font_size`], and of nothing derived from a size. Of those only
/// an `em` length of a box is asked the coordinates, by [`em_length`]; a leading and an
/// `em` radius are asked nothing (the awaited `layout.difference.font-range`).
const END_UNITS: i32 = i32::MAX / 64 / WIDEST * 64;
/// The largest font size, in points.
pub const FONT_SIZE_END: f32 = (END_UNITS / 64) as f32;
const _: () = assert!(END_UNITS == 214_748_352 && FONT_SIZE_END == 3_355_443.);
const _: () = assert!(END_UNITS.checked_mul(WIDEST).is_some());
const _: () = assert!((END_UNITS + 64).checked_mul(WIDEST).is_none());

const REFUSED: CoreFault = CoreFault::LayoutRefused(LayoutRefusalKey::FontRange);

/// A font size inside the range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ranged {
    /// The size in sixty-fourths of a point, to the nearest.
    pub units: i32,
    /// The size's binary32 bits where the sixty-fourths are not the size, and zero
    /// where they are.
    pub precise: u32,
}

/// The one answer to a font size, whatever computed it: the size, where it is a number
/// from zero to [`FONT_SIZE_END`], and otherwise the range's refusal. A size that is not
/// finite, as a product that overflowed binary32 is, and one that is not a number are
/// outside the range like any other. The argument holds every binary32 size and every
/// count of sixty-fourths without rounding.
pub fn font_size(points: f64) -> Result<Ranged, CoreFault> {
    if !(points >= 0. && points <= f64::from(FONT_SIZE_END)) {
        return Err(REFUSED);
    }
    let units = (points * 64. + 0.5) as i32;
    let size = points as f32;
    let held = size == units as f32 / 64.;
    Ok(Ranged {
        units,
        precise: if held { 0 } else { size.to_bits() },
    })
}

pub(super) fn points(units: i32, precise: u32) -> f32 {
    if precise == 0 {
        units as f32 / 64.
    } else {
        f32::from_bits(precise)
    }
}

/// A length an `em` multiple makes of a font size, or the range's refusal where its
/// magnitude is past the greatest coordinate or the product overflowed binary32.
pub(super) fn em_length(size: f32, multiple: f32) -> Result<f32, CoreFault> {
    let length = size * multiple;
    match crate::layout_seam::point_units(length.abs()) {
        Ok(_) => Ok(length),
        Err(_) => Err(REFUSED),
    }
}
