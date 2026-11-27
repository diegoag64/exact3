//! Compiles a literal operand to the exact fixed-point representation of its style row.
pub enum Literal<'a> {
    Number(f64),
    Str(&'a str),
}
use super::{Align, Direction, Display, FlexDirection, StylePropId as P, StyleValue as V};

fn fixed(n: f64, scale: f64) -> Option<i32> {
    let v = n * scale;
    (v == f64::from(v as i32) && v >= 0. && v <= i32::MAX as f64).then_some(v as i32)
}

fn basis_points(s: &str) -> Option<i32> {
    let negative = s.starts_with('-');
    let s = s.strip_prefix(['+', '-']).unwrap_or(s);
    let (mantissa, exponent) = match s.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i64>().ok()?),
        None => (s, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = || whole.bytes().chain(fraction.bytes());
    if (whole.is_empty() && fraction.is_empty()) || !digits().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let tail = digits().rev().take_while(|&b| b == b'0').count();
    let significant = whole.len() + fraction.len() - tail;
    if significant == 0 {
        return Some(0);
    }
    if negative {
        return None;
    }
    let shift = exponent
        .checked_add(2)?
        .checked_sub(i64::try_from(fraction.len()).ok()?)?
        .checked_add(i64::try_from(tail).ok()?)?;
    let scale = 10i32.checked_pow(u32::try_from(shift).ok()?)?;
    let base = digits().take(significant).try_fold(0i32, |n, b| {
        n.checked_mul(10)?.checked_add(i32::from(b - b'0'))
    })?;
    base.checked_mul(scale)
}

pub fn value(property: P, value: Literal<'_>) -> Option<V> {
    match (property, value) {
        (
            P::WIDTH | P::HEIGHT | P::FONT_SIZE | P::PADDING | P::GAP | P::BORDER,
            Literal::Number(n),
        ) => fixed(n, 64.).map(V::Length),
        (P::WIDTH | P::HEIGHT, Literal::Str("auto")) => Some(V::Auto),
        (P::WIDTH | P::HEIGHT, Literal::Str(s)) if s.ends_with('%') => {
            basis_points(s.strip_suffix('%')?).map(V::Percent)
        }
        (
            P::WIDTH | P::HEIGHT | P::FONT_SIZE | P::PADDING | P::GAP | P::BORDER,
            Literal::Str(s),
        ) => fixed(s.strip_suffix("px")?.parse().ok()?, 64.).map(V::Length),
        (P::COLOR, Literal::Str(s)) => {
            let hex = s.strip_prefix('#')?;
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let n = u32::from_str_radix(hex, 16).ok()?;
            match hex.len() {
                6 => Some(V::Color(n << 8 | 255)),
                8 => Some(V::Color(n)),
                _ => None,
            }
        }
        (P::DISPLAY, Literal::Str(s)) => Some(V::Display(match s {
            "block" => Display::Block,
            "flex" => Display::Flex,
            "none" => Display::None,
            _ => return None,
        })),
        (P::FLEX_DIRECTION, Literal::Str(s)) => Some(V::FlexDirection(match s {
            "row" => FlexDirection::Row,
            "column" => FlexDirection::Column,
            _ => return None,
        })),
        (P::DIRECTION, Literal::Str(s)) => Some(V::Direction(match s {
            "ltr" => Direction::Ltr,
            "rtl" => Direction::Rtl,
            _ => return None,
        })),
        (P::ALIGN, Literal::Str(s)) => Some(V::Align(match s {
            "start" | "flex-start" => Align::Start,
            "end" | "flex-end" => Align::End,
            "center" => Align::Center,
            "stretch" => Align::Stretch,
            _ => return None,
        })),
        _ => None,
    }
}
