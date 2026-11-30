//! A painted side is the width and colours the core's published row resolved.
use exact_core::style_ir::BorderPaint;

pub(super) fn paint(node: u32, border: BorderPaint) -> Result<Option<exact_scene::Paint>, String> {
    let Some([(t, tl, td), (r, rl, rd), (b, bl, bd), (l, ll, ld)]) = border.sides()? else {
        return Ok(None);
    };
    Ok(Some(exact_scene::Paint::new(
        node, 0, 0, t, tl, td, r, rl, rd, b, bl, bd, l, ll, ld, 0., 0., 0., 0., 0., 0., 0., 0.,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A product host paints a border by the core's rule alone: a side in a written colour
    /// paints its exact width, a side whose colour is a role refuses the row, and a border
    /// with no painted side paints nothing.
    #[test]
    fn a_border_paints_its_width_and_refuses_a_role() {
        let mut border = BorderPaint::default();
        border.widths[3] = 1.001f32.to_bits();
        border.colours[3] = (0x336699ff, 0x112233ff);
        let painted = paint(7, border).unwrap().unwrap();
        let left = (painted.left, painted.left_light, painted.left_dark);
        assert_eq!((painted.node, left), (7, (1.001, 0x336699ff, 0x112233ff)));
        border.roles = 1 << 3;
        let refused = paint(7, border).err();
        assert_eq!(refused.as_deref(), Some("border needs a scene colour role"));
        assert!(paint(7, BorderPaint::default()).unwrap().is_none());
    }
}
