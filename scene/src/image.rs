//! Image sources are resolved once; styles keep authored absence distinct from fill.
use crate::walk::{row, Sink};
use crate::*;
use exact_kernel::{generated::StyleId, NodeRef, NodeType, PropId};

pub(crate) fn record<S: Sink>(n: &NodeRef<'_>, sink: &mut S) -> Refusal {
    if n.node_type != NodeType::Image {
        return Ok(());
    }
    if n.props.str(PropId::AccessibilityLabel).is_none_or(str::is_empty)
        && n.props.str(PropId::AccessibilityRole).is_none_or(|r| r == "image")
    {
        row(sink, Authored::new(n.id, Role::None as u32, 0, 0), String::new)?;
    }
    if let Some(source) = n.props.str(PropId::ImageSource) {
        let (kind, value) = if let Some(role) = source.strip_prefix("symbol:") {
            (2, exact_kernel::apple_symbol_name(role))
        } else if source.starts_with("https://") || source.starts_with("http://") {
            (0, source)
        } else {
            (1, source)
        };
        row(sink, ImageSource::new(n.id, kind), || value.to_string())?;
    }
    let symbol = n.props.str(PropId::ImageSource).is_some_and(|s| s.starts_with("symbol:"));
    let s = n.style;
    let fit = if s.mask.has(StyleId::ObjectFit) { s.object_fit as u32 + 1 } else { 0 };
    // Symbol lowering writes currentcolor for the web even when the author wrote no ink.
    let tint = if symbol { n.symbol_color_said() } else { s.mask.has(StyleId::TintColor) };
    if fit != 0 || tint {
        let (light, dark) = if tint {
            crate::native_paint::pair(if symbol {
                n.text_color()
            } else {
                s.tint_color.unwrap_or_else(|| n.text_color())
            })?
        } else {
            (0, 0)
        };
        row(sink, ImageStyle::new(n.id, fit, tint.into(), light, dark), String::new)?;
    }
    Ok(())
}
