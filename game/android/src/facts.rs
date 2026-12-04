//! Holder-pixel to `ViewFacts` conversion preserving exact `ViewFacts::pixels()`
//! round-trip across widths/heights `1..=8192` and dyadic + non-dyadic Android DPIs
//! (LLP 1183.014 N7, LLP 1183.026 A4).

use exact_game_host::{Refusal, ViewFacts};

/// Builds a [`ViewFacts`] from Android `SurfaceHolder` pixel extents, display
/// `density`, and pixel safe-area insets `[top, right, bottom, left]` such that
/// `facts.pixels()? == [width_px, height_px]` holds exactly.
pub fn facts_from_holder_pixels(
    width_px: u32,
    height_px: u32,
    density: f32,
    safe_px: [u32; 4],
) -> Result<ViewFacts, Refusal> {
    if !density.is_finite() || density <= 0.0 {
        return Err(Refusal(
            "Android display density must be finite and positive".into(),
        ));
    }
    if !(1..=8192).contains(&width_px) || !(1..=8192).contains(&height_px) {
        return Err(Refusal(
            "Android holder dimensions must lie within 1..=8192 pixels".into(),
        ));
    }
    let px_to_pt = |px: u32| -> f32 {
        let mut pt = (px as f32) / density;
        // Adjust by at most 1 ULP if f32 rounding in `(pt * density + 0.5) as u32` misses `px`.
        let check = (pt * density + 0.5) as u32;
        if check < px {
            pt = f32::from_bits(pt.to_bits() + 1);
        } else if check > px && pt.to_bits() > 0 {
            pt = f32::from_bits(pt.to_bits() - 1);
        }
        pt
    };
    let facts = ViewFacts {
        points: [px_to_pt(width_px), px_to_pt(height_px)],
        scale: density,
        safe: safe_px.map(|s| (s as f32) / density),
    };
    let roundtrip = facts.pixels()?;
    if roundtrip != [width_px, height_px] {
        return Err(Refusal(format!(
            "holder pixels [{width_px}, {height_px}] at density {density} rounded to {roundtrip:?}"
        )));
    }
    Ok(facts)
}
