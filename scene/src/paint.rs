//! Sparse authored paint facts. Colours retain both appearances; unsupported colour
//! spaces refuse rather than losing their gamut. Raster geometry is a later consumer.
use crate::walk::{row, takes, Sink};
use crate::*;
use exact_kernel::{generated::StyleId, ColorValue, Kernel, NodeRef};

fn pair(c: ColorValue) -> Refused<(u32, u32)> {
    match c {
        ColorValue::Fixed(c) => Ok((c.0, c.0)),
        ColorValue::LightDark(l, d) => Ok((l.0, d.0)),
        _ => Err("the scene cannot carry this colour space or platform role; add its colour record before painting it".into()),
    }
}

fn authored(kernel: &Kernel, id: u32, style: StyleId) -> bool {
    let mut at = kernel.node(id);
    while let Some(n) = at.filter(|n| !n.style.mask.has(style)) {
        at = n.parent.and_then(|p| kernel.node(p));
    }
    at.is_some()
}

pub(crate) fn record<S: Sink>(kernel: &Kernel, n: &NodeRef<'_>, sink: &mut S) -> Refusal {
    let (s, node) = (n.style, n.id);
    if !takes::<S, PaintOrder>() && !n.is_root {
        let slot =
            kernel.arena().slot_of(node).ok_or("node disappeared; publish after the commit")?;
        let own = exact_kernel::paint_order::own(kernel.arena(), slot);
        if own.positioned || own.stacks || own.z.is_some() {
            return Err(format!("node {node} needs PaintOrder, which these tables leave out; publish through a producer"));
        }
    }
    if !takes::<S, Paint>() {
        if s.mask.has(StyleId::BackgroundColor)
            | s.mask.has(StyleId::BorderWidthTop)
            | s.mask.has(StyleId::BorderWidthRight)
            | s.mask.has(StyleId::BorderWidthBottom)
            | s.mask.has(StyleId::BorderWidthLeft)
            | s.mask.has(StyleId::BorderStyleTop)
            | s.mask.has(StyleId::BorderStyleRight)
            | s.mask.has(StyleId::BorderStyleBottom)
            | s.mask.has(StyleId::BorderStyleLeft)
            | s.mask.has(StyleId::BorderRadiusTopLeft)
            | s.mask.has(StyleId::BorderRadiusTopRight)
            | s.mask.has(StyleId::BorderRadiusBottomRight)
            | s.mask.has(StyleId::BorderRadiusBottomLeft)
            | s.mask.has(StyleId::TextColor)
            | s.mask.has(StyleId::PositionType)
            | s.mask.has(StyleId::ZIndex)
            | s.mask.has(StyleId::Opacity)
            | s.mask.has(StyleId::Isolation)
            | s.mask.has(StyleId::Transform)
            | s.mask.has(StyleId::Translate)
            | s.mask.has(StyleId::Scale)
            | s.mask.has(StyleId::Rotate)
        {
            return Err("paint facts need their tables; publish through a producer".into());
        }
        return Ok(());
    }
    let env = kernel.env_of(n.id);
    let env = &env;
    let current = || n.text_color();
    if matches!(
        kind_of(n.node_type, n.props.str(exact_kernel::PropId::Type)),
        Some(Kind::Text | Kind::Field)
    ) && authored(kernel, node, StyleId::TextColor)
    {
        let (light, dark) = pair(current())?;
        row(sink, TextColour::new(node, light, dark), String::new)?;
    }
    let widths = s.border_widths_in(env);
    let dimensions = [
        &s.border_radius_top_left,
        &s.border_radius_top_right,
        &s.border_radius_bottom_right,
        &s.border_radius_bottom_left,
    ];
    let radii = dimensions
        .map(|d| (d.at_basis(env, n.frame.width).max(0.), d.at_basis(env, n.frame.height).max(0.)));
    let background = s.background_color.unwrap_or_else(current);
    let background = if s.background_color.is_some() || s.mask.has(StyleId::BackgroundColor) {
        pair(background)?
    } else {
        (0, 0)
    };
    if (background.0 | background.1) & 0xff == 0 && widths == [0.; 4] && radii == [(0., 0.); 4] {
        return Ok(());
    }
    let mut colours = [(0, 0); 4];
    for (i, c) in s.border_colors(current()).into_iter().enumerate() {
        if widths[i] != 0. {
            colours[i] = pair(c)?;
        }
    }
    let [(tlx, tly), (trx, try_), (brx, bry), (blx, bly)] = radii;
    let [(tl, td), (rl, rd), (bl, bd), (ll, ld)] = colours;
    let [top, right, bottom, left] = widths;
    let paint = Paint::new(
        node,
        background.0,
        background.1,
        top,
        tl,
        td,
        right,
        rl,
        rd,
        bottom,
        bl,
        bd,
        left,
        ll,
        ld,
        tlx,
        tly,
        trx,
        try_,
        brx,
        bry,
        blx,
        bly,
    );
    row(sink, paint, String::new)
}

pub(crate) fn order<S: Sink>(kernel: &Kernel, sink: &mut S) -> Refusal {
    if !takes::<S, PaintOrder>() {
        return Ok(());
    }
    for (node, p) in kernel.paint_order() {
        let n = kernel.node(node).ok_or("node disappeared; publish after the commit")?;
        if !n.is_root && !n.is_inline_run() && (p.rank != 0 || p.isolated || p.policy) {
            row(
                sink,
                PaintOrder::new(node, p.rank, p.isolated.into(), p.policy.into()),
                String::new,
            )?;
        }
    }
    Ok(())
}
