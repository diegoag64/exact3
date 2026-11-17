//! Baked record references and live paint; geometry never crosses a turn again.
use crate::walk::{row, Sink};
use crate::*;
use exact_kernel::{ColorValue, NodeRef, NodeType, PropId, RowValue, StyleId};

fn colour(value: ColorValue) -> Refused<(u32, u32, u32)> {
    match value {
        ColorValue::Fixed(c) => Ok((1, c.0, c.0)),
        ColorValue::LightDark(l, d) => Ok((1, l.0, d.0)),
        ColorValue::Role(_) => Ok((0, 0, 0)),
        _ => Err("vector paint needs sRGB or light-dark colours; replace the platform or wide-gamut colour".into()),
    }
}
fn paint(n: &NodeRef<'_>, style: StyleId) -> Refused<(u32, u32, u32)> {
    use exact_kernel::svg::Paint;
    match n.computed(style) {
        RowValue::Paint(Paint::None) => Ok((1, 0, 0)),
        RowValue::Paint(Paint::CurrentColor) => colour(n.text_color()),
        RowValue::Paint(Paint::Color(c)) => colour(*c),
        _ => Err("vector paint server is not baked; replace url() with a colour".into()),
    }
}
pub(crate) fn record<S: Sink>(n: &NodeRef<'_>, facts: &Facts, sink: &mut S) -> Refusal {
    if !matches!(kind_of(n.node_type, None), Some(Kind::Svg | Kind::SvgPart)) {
        return Ok(());
    }
    let site = facts
        .vector_site
        .and_then(|f| f(n.id))
        .ok_or("vector has no baked plan site; publish through the vector catalogue")?;
    let (current, light, dark) = colour(n.text_color())?;
    let (fill, fill_light, fill_dark) = paint(n, StyleId::Fill)?;
    let (stroke, stroke_light, stroke_dark) = paint(n, StyleId::Stroke)?;
    row(
        sink,
        VectorPaint::new(
            n.id,
            site,
            current,
            light,
            dark,
            fill,
            fill_light,
            fill_dark,
            stroke,
            stroke_light,
            stroke_dark,
        ),
        String::new,
    )?;
    if n.node_type == NodeType::Svg
        && n.props.str(PropId::AccessibilityLabel).is_none_or(str::is_empty)
    {
        row(sink, Authored::new(n.id, Role::None as u32, 0, 0), String::new)?;
    }
    Ok(())
}
