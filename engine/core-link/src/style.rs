//! The current engine's style parser, answering for one declaration. A generated
//! product never links it: the generator bakes its answers into the product's style
//! link, and only the dynamic loader calls it at run time.
use super::{Declaration, Direction, StyleValue};
use exact_plan::{BindingsRow, Plan, Value};

/// Parse the five inherited fields with the same row setter as the current engine.
/// A valid row with additional context or precision stays outside the admission domain.
pub fn parse(plan: &Plan, binding: &BindingsRow, value: &Value) -> Option<Declaration> {
    use exact_kernel::{style::relative::Unit, ColorValue, RowValue, StyleId as K, StyleProps};
    let id = K::from_bit(u32::from(binding.id))?;
    if id == K::BoxShadow {
        return exact_kernel::style::BoxShadows::parse(value.as_str()?)
            .filter(|set| set.shadows().is_empty())
            .map(|_| Declaration::EmptyShadow);
    }
    if !matches!(
        id,
        K::TextColor
            | K::FontSize
            | K::FontWeight
            | K::TextAlign
            | K::Direction
            | K::PlaceholderColor
    ) {
        return None;
    }
    if let Some(text) = value.as_str() {
        // Contextual lookups require a selected theme or a host colour receipt.
        if text.to_ascii_lowercase().contains("color(--")
            || text.contains("-exact-platform-color(")
            || exact_kernel::style::theme::names(text.trim())
        {
            return None;
        }
    }
    if exact_runner::bridge::unsets(binding.id, value) {
        return (id != K::PlaceholderColor).then_some(Declaration::Clear);
    }
    let mut patch = StyleProps::default();
    if exact_runner::bridge::set_binding_style(&mut patch, binding, value, plan).is_err() {
        if id == K::PlaceholderColor {
            return None;
        }
        let mut shown = String::new();
        exact_runner::agent::untyped_json(value, &mut shown);
        return Some(Declaration::Invalid(format!(
            "invalid {} value {shown}; unset",
            id.name().replace('_', "-")
        )));
    }
    if !patch.mask.has(id) {
        return None;
    }
    if id == K::PlaceholderColor {
        return match patch.get(id) {
            RowValue::ColorValue(ColorValue::Fixed(c)) => {
                Some(Declaration::PlaceholderColour([c.0, c.0]))
            }
            RowValue::ColorValue(ColorValue::LightDark(l, d)) => {
                Some(Declaration::PlaceholderColour([l.0, d.0]))
            }
            _ => None,
        };
    }
    let typed = match id {
        K::TextColor => match patch.text_color {
            ColorValue::Fixed(c) => StyleValue::Color(c.0),
            _ => return None,
        },
        K::FontSize => match patch.relative.get(id) {
            Some((Unit::Em, n)) if n >= 0. && n.is_finite() => StyleValue::Factor(n.to_bits()),
            Some((Unit::TextStyle(i), 1.)) => StyleValue::NamedFont(u16::from(i)),
            Some(_) => return None,
            None => {
                let units = f64::from(patch.font_size) * 64.;
                if units != f64::from(units as i32) || units < 0. {
                    return None;
                }
                StyleValue::Length(units as i32)
            }
        },
        K::FontWeight if (1..=1000).contains(&patch.font_weight) => {
            StyleValue::Keyword(patch.font_weight)
        }
        K::TextAlign => StyleValue::Keyword(patch.text_align as u16 + 1),
        K::Direction => StyleValue::Direction(match patch.direction {
            exact_kernel::Direction::Ltr => Direction::Ltr,
            exact_kernel::Direction::Rtl => Direction::Rtl,
        }),
        _ => return None,
    };
    Some(Declaration::Set(typed))
}
