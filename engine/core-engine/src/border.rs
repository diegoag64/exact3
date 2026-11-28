//! A painted side uses the same current colour and inset shade as the scene producer.
use exact_core::style_ir::ComputedStyle;
use exact_kernel::{BorderStyle as B, Color, ColorValue, StyleProps};

pub(super) fn paint(
    node: u32,
    style: &ComputedStyle,
) -> Result<Option<exact_scene::Paint>, String> {
    let widths = style.painted_border();
    if widths == [0.; 4] {
        return Ok(None);
    }
    let mut source = StyleProps::default();
    let styles = style
        .border_style
        .map(|k| [B::None, B::Hidden, B::Solid, B::Inset, B::Dotted, B::Dashed][usize::from(k)]);
    [
        source.border_style_top,
        source.border_style_right,
        source.border_style_bottom,
        source.border_style_left,
    ] = styles;
    let current = if style.text.colour {
        ColorValue::Fixed(Color(style.color))
    } else {
        source.text_color
    };
    let mut pairs = [(0, 0); 4];
    for (i, c) in source.border_colors(current).into_iter().enumerate() {
        if widths[i] != 0. {
            pairs[i] = match c {
                ColorValue::Fixed(c) => (c.0, c.0),
                ColorValue::LightDark(l, d) => (l.0, d.0),
                _ => return Err("border needs a scene colour role".into()),
            };
        }
    }
    let [t, r, b, l] = widths;
    let [(tl, td), (rl, rd), (bl, bd), (ll, ld)] = pairs;
    Ok(Some(exact_scene::Paint::new(
        node, 0, 0, t, tl, td, r, rl, rd, b, bl, bd, l, ll, ld, 0., 0., 0., 0., 0., 0., 0., 0.,
    )))
}
