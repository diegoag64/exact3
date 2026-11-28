use crate::{
    decimal::{Decimal, Magnitude, Number},
    digits::Digits,
    range, read_text, Cx, LocaleData, Run, V,
};

pub(crate) type Part = (&'static str, String);

fn symbol(data: &LocaleData, key: &str) -> Run<&'static str> {
    data.text(&format!("number:{key}"))
        .ok_or_else(|| range("NumberFormat locale symbol"))
}

pub(crate) fn plain(
    cx: &mut Cx<'_>,
    data: &LocaleData,
    integer: String,
    fraction: String,
    grouping: &str,
) -> Run<Vec<Part>> {
    let width = integer.len();
    cx.pay(1)?;
    cx.reserve(width.saturating_add(fraction.len()).saturating_mul(16))?;
    let mut parts = Vec::new();
    let grouped = match grouping {
        "false" => false,
        "min2" => width >= 5,
        _ => width >= 4,
    };
    if grouped {
        let leading = if width.is_multiple_of(3) {
            3
        } else {
            width % 3
        };
        let separator = symbol(data, "group")?;
        parts.push(("integer", integer[..leading].into()));
        let mut meter = crate::Meter::new();
        for offset in (leading..width).step_by(3) {
            meter.step(cx, 3)?;
            parts.push(("group", separator.into()));
            parts.push(("integer", integer[offset..offset + 3].into()));
        }
        meter.done(cx)?;
    } else {
        parts.push(("integer", integer));
    }
    if !fraction.is_empty() {
        parts.push(("decimal", symbol(data, "decimal")?.into()));
        parts.push(("fraction", fraction));
    }
    Ok(parts)
}

fn ten_exponent(decimal: &Decimal, notation: &str) -> i32 {
    let power = decimal.exponent();
    match notation {
        "scientific" => power,
        "engineering" => power.div_euclid(3) * 3,
        "compact" => (power.div_euclid(3) * 3).clamp(0, 12),
        _ => 0,
    }
}

fn grouped_magnitude(
    cx: &mut Cx<'_>,
    data: &LocaleData,
    state: V,
    number: Number,
    scale: i32,
) -> Run<(Vec<Part>, bool, bool, bool)> {
    let negative = number.negative;
    match number.magnitude {
        Magnitude::Nan => {
            return Ok((
                vec![("nan", symbol(data, "nan")?.into())],
                false,
                false,
                true,
            ))
        }
        Magnitude::Infinity => {
            return Ok((
                vec![("infinity", symbol(data, "infinity")?.into())],
                false,
                false,
                false,
            ))
        }
        Magnitude::Finite(mut decimal) => {
            let notation = read_text(cx, state, b"notation")?;
            let digits = Digits::from_state(cx, state)?;
            decimal.scale(scale);
            let mut exponent = ten_exponent(&decimal, &notation);
            let mut shifted = decimal.clone();
            shifted.scale(-exponent);
            let (mut rounded, mut fraction_digits) = digits.resolve(cx, &shifted, negative)?;
            let mut unshifted = rounded.clone();
            unshifted.scale(exponent);
            let revised = ten_exponent(&unshifted, &notation);
            if revised > exponent {
                exponent = revised;
                shifted = decimal;
                shifted.scale(-exponent);
                (rounded, fraction_digits) = digits.resolve(cx, &shifted, negative)?;
            }
            let (int, frac) = rounded.strings(cx, digits.integer as usize, fraction_digits)?;
            let one = rounded.one() && frac.is_empty() && exponent == 0;
            let grouping = cx.get(state, b"useGrouping")?;
            let grouping = cx.string(grouping)?;
            let mut parts = plain(cx, data, int, frac, &grouping)?;
            if exponent != 0 && notation == "compact" {
                let style = read_text(cx, state, b"compactDisplay")?;
                let form = if rounded.one() && fraction_digits == 0 {
                    "one"
                } else {
                    "other"
                };
                let key = format!("number:compact:{style}:{exponent}:{form}");
                let pattern = data
                    .text(&key)
                    .ok_or_else(|| range("NumberFormat compact pattern"))?;
                let text = pattern
                    .strip_prefix('0')
                    .ok_or_else(|| range("NumberFormat compact pattern"))?;
                suffix(&mut parts, "compact", text);
            }
            if matches!(notation.as_str(), "scientific" | "engineering") {
                parts.push(("exponentSeparator", symbol(data, "exponential")?.into()));
                if exponent < 0 {
                    parts.push(("exponentMinusSign", symbol(data, "minusSign")?.into()));
                }
                parts.push(("exponentInteger", exponent.unsigned_abs().to_string()));
            }
            Ok((parts, one, rounded.zero_value(), false))
        }
    }
}

fn suffix(parts: &mut Vec<Part>, kind: &'static str, text: &str) {
    let trimmed = text.trim_start();
    if trimmed.len() != text.len() {
        parts.push(("literal", text[..text.len() - trimmed.len()].into()));
    }
    if !trimmed.is_empty() {
        parts.push((kind, trimmed.into()));
    }
}

fn attach(parts: &mut Vec<Part>, kind: &'static str, template: &str) -> Run<()> {
    let (before, after) = template
        .split_once("{0}")
        .ok_or_else(|| range("NumberFormat unit pattern"))?;
    if !before.is_empty() {
        let trimmed = before.trim_end();
        let extra = &before[trimmed.len()..];
        if !extra.is_empty() {
            parts.insert(0, ("literal", extra.into()));
        }
        if !trimmed.is_empty() {
            parts.insert(0, (kind, trimmed.into()));
        }
    }
    suffix(parts, kind, after);
    Ok(())
}

fn unit_template(data: &LocaleData, style: &str, unit: &str, category: &str) -> Run<String> {
    let pattern = |name, category| data.text(&format!("unit:{style}:{name}:{category}"));
    let unit_pattern = |name| {
        pattern(name, category)
            .or_else(|| data.text(&format!("unit:short:{name}:{category}")))
            .ok_or_else(|| range("NumberFormat unit pattern"))
    };
    if let Some((top, bottom)) = unit.split_once("-per-") {
        let numerator = unit_pattern(top)?;
        if let Some(template) = pattern(bottom, "per") {
            Ok(template.replace("{0}", numerator))
        } else {
            let denominator = pattern(bottom, "one")
                .ok_or_else(|| range("NumberFormat unit denominator"))?
                .replace("{0}", "");
            let template = data
                .text(&format!("unit:{style}:per"))
                .ok_or_else(|| range("NumberFormat compound unit template"))?;
            Ok(template
                .replace("{0}", numerator)
                .replace("{1}", denominator.trim()))
        }
    } else {
        unit_pattern(unit).map(str::to_owned)
    }
}

pub(crate) fn render(
    cx: &mut Cx<'_>,
    data: &LocaleData,
    state: V,
    number: Number,
) -> Run<Vec<Part>> {
    let style = read_text(cx, state, b"style")?;
    let negative = number.negative;
    let scale = if style == "percent" { 2 } else { 0 };
    let (mut parts, one, zero, nan) = grouped_magnitude(cx, data, state, number, scale)?;
    let category = if one { "one" } else { "other" };
    let mut accounting = false;
    match style.as_str() {
        "percent" => parts.push(("percentSign", symbol(data, "percentSign")?.into())),
        "unit" => {
            let unit = read_text(cx, state, b"unit")?;
            let width = read_text(cx, state, b"unitDisplay")?;
            attach(
                &mut parts,
                "unit",
                &unit_template(data, &width, &unit, category)?,
            )?;
        }
        "currency" => {
            let code = read_text(cx, state, b"currency")?;
            let display = read_text(cx, state, b"currencyDisplay")?;
            let key = match display.as_str() {
                "name" => format!("money:{code}:name:{category}"),
                "symbol" => format!("money:{code}:symbol"),
                "narrowSymbol" => format!("money:{code}:narrow"),
                _ => String::new(),
            };
            let localized = data
                .text(&key)
                .or_else(|| {
                    (display == "narrowSymbol")
                        .then(|| data.text(&format!("money:{code}:symbol")))
                        .flatten()
                })
                .unwrap_or(&code);
            if display == "name" {
                parts.push(("literal", " ".into()));
                parts.push(("currency", localized.into()));
            } else {
                if localized
                    .as_bytes()
                    .last()
                    .is_some_and(|b| b.is_ascii_alphabetic())
                {
                    parts.insert(0, ("literal", "\u{a0}".into()));
                }
                parts.insert(0, ("currency", localized.into()));
            }
            accounting =
                display != "name" && read_text(cx, state, b"currencySign")? == "accounting";
        }
        _ => {}
    }
    let display = read_text(cx, state, b"signDisplay")?;
    let sign = match display.as_str() {
        "never" => None,
        "always" => Some(negative),
        "exceptZero" if !zero && !nan => Some(negative),
        "exceptZero" => None,
        "negative" if zero => None,
        _ => negative.then_some(true),
    };
    if let Some(minus) = sign {
        if minus && accounting {
            parts.insert(0, ("literal", "(".into()));
            parts.push(("literal", ")".into()));
        } else {
            let tag = if minus { "minusSign" } else { "plusSign" };
            parts.insert(0, (tag, symbol(data, tag)?.into()));
        }
    }
    Ok(parts)
}
