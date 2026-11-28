use crate::tag::Tag;
use crate::{
    arg, decimal::Number, digits::Digits, getter, locale, member, number_output, range, read_text,
    type_error, Cx, Internationalisation, IntlClass, Run, SUPPLEMENTAL, V,
};

pub(crate) const ID: u16 = 80;
pub(crate) const LAST: u16 = 85;
pub(crate) const CLASS: IntlClass = IntlClass {
    constructor: member(ID, b"NumberFormat", 0),
    tag: b"Intl.NumberFormat",
    statics: &[member(81, b"supportedLocalesOf", 1)],
    methods: &[
        member(82, b"resolvedOptions", 0),
        getter(83, b"format"),
        member(85, b"formatToParts", 1),
    ],
};

/// The sanctioned single units of ECMA-402, in order.
pub(crate) const SANCTIONED: &[&str] = &[
    "acre",
    "bit",
    "byte",
    "celsius",
    "centimeter",
    "day",
    "degree",
    "fahrenheit",
    "fluid-ounce",
    "foot",
    "gallon",
    "gigabit",
    "gigabyte",
    "gram",
    "hectare",
    "hour",
    "inch",
    "kilobit",
    "kilobyte",
    "kilogram",
    "kilometer",
    "liter",
    "megabit",
    "megabyte",
    "meter",
    "microsecond",
    "mile",
    "mile-scandinavian",
    "milliliter",
    "millimeter",
    "millisecond",
    "minute",
    "month",
    "nanosecond",
    "ounce",
    "percent",
    "petabyte",
    "pound",
    "second",
    "stone",
    "terabit",
    "terabyte",
    "week",
    "yard",
    "year",
];

const OPTIONS: &[&str] = &[
    "locale",
    "numberingSystem",
    "style",
    "currency",
    "currencyDisplay",
    "currencySign",
    "unit",
    "unitDisplay",
    "minimumIntegerDigits",
    "minimumFractionDigits",
    "maximumFractionDigits",
    "minimumSignificantDigits",
    "maximumSignificantDigits",
    "useGrouping",
    "notation",
    "compactDisplay",
    "signDisplay",
    "roundingIncrement",
    "roundingMode",
    "roundingPriority",
    "trailingZeroDisplay",
];

fn choice(cx: &mut Cx<'_>, object: V, key: &'static str, variants: &[&str]) -> Run<String> {
    Ok(locale::enumeration(cx, object, key, variants)?.unwrap_or_else(|| variants[0].to_owned()))
}

/// The numbering system: `latn` is the slice's only one, and another well-formed value from the
/// options or the locale is dropped, as ResolveLocale drops it.
pub(crate) fn numbering(
    cx: &mut Cx<'_>,
    object: V,
    tag: Option<&Tag>,
    default: &str,
) -> Run<String> {
    let explicit = locale::type_option(cx, object, "numberingSystem")?;
    Ok(
        match locale::keyword(tag, "nu", explicit.as_deref(), &["latn"]) {
            (_, true) => format!("{default}-u-nu-latn"),
            _ => default.to_owned(),
        },
    )
}

fn configure(provider: &Internationalisation, cx: &mut Cx<'_>, args: &[V]) -> Run<V> {
    let requested = locale::canonical_list(cx, arg(args, 0))?;
    let o = locale::options(cx, arg(args, 1))?;
    let (data, tag) = provider.resolve(cx, &requested, o)?;
    let locale = numbering(cx, o, tag.as_ref(), data.name)?;
    let style = choice(cx, o, "style", &["decimal", "percent", "currency", "unit"])?;
    let currency = locale::string_option(cx, o, "currency")?.map(|x| x.to_ascii_uppercase());
    if currency
        .as_ref()
        .is_some_and(|s| s.len() != 3 || !crate::tag::alpha(s))
    {
        return Err(range("currency"));
    }
    if style == "currency" && currency.is_none() {
        return Err(type_error("currency is required"));
    }
    let cd = choice(
        cx,
        o,
        "currencyDisplay",
        &["symbol", "narrowSymbol", "code", "name"],
    )?;
    let cs = choice(cx, o, "currencySign", &["standard", "accounting"])?;
    let unit = locale::string_option(cx, o, "unit")?;
    if let Some(unit) = &unit {
        let supported = |unit: &str| data.text(&format!("unit:short:{unit}:other")).is_some();
        let valid = unit
            .split_once("-per-")
            .map_or_else(|| supported(unit), |(a, b)| supported(a) && supported(b));
        if !valid {
            return Err(range("unit outside the build's slice"));
        }
    }
    if style == "unit" && unit.is_none() {
        return Err(type_error("unit is required"));
    }
    let ud = choice(cx, o, "unitDisplay", &["short", "narrow", "long"])?;
    let notation = choice(
        cx,
        o,
        "notation",
        &["standard", "scientific", "engineering", "compact"],
    )?;
    let standard_currency = style == "currency" && notation == "standard";
    let defaults = if standard_currency {
        let key = format!("digits:{}", currency.as_deref().unwrap());
        let decimal_digits = SUPPLEMENTAL.lookup(&key).map_or(2, |s| s.parse().unwrap());
        (decimal_digits, decimal_digits)
    } else if style == "percent" {
        (0, 0)
    } else {
        (0, 3)
    };
    let digits = Digits::read(cx, o, defaults, notation == "compact")?;
    let compact = choice(cx, o, "compactDisplay", &["short", "long"])?;
    let grouping = locale::option(cx, o, b"useGrouping")?;
    let default_group = if notation == "compact" {
        "min2"
    } else {
        "auto"
    };
    let grouping = if grouping == V::UNDEFINED {
        default_group
    } else if let Some(value) = grouping.as_bool() {
        if value {
            "always"
        } else {
            "false"
        }
    } else if !cx.truth(grouping) {
        "false"
    } else {
        match cx.string(grouping)?.as_str() {
            "min2" => "min2",
            "always" => "always",
            "auto" => "auto",
            "true" | "false" => default_group,
            _ => return Err(range("useGrouping")),
        }
    };
    let sign = choice(
        cx,
        o,
        "signDisplay",
        &["auto", "never", "always", "exceptZero", "negative"],
    )?;
    let mut fields = Vec::with_capacity(OPTIONS.len());
    for (name, text) in [
        ("locale", locale.as_str()),
        ("numberingSystem", "latn"),
        ("style", &style),
    ] {
        fields.push((name.as_bytes(), cx.text(text)?));
    }
    if style == "currency" {
        for (name, text) in [
            ("currency", currency.as_deref().unwrap()),
            ("currencyDisplay", &cd),
            ("currencySign", &cs),
        ] {
            fields.push((name.as_bytes(), cx.text(text)?));
        }
    }
    if style == "unit" {
        fields.push((b"unit", cx.text(unit.as_ref().unwrap())?));
        fields.push((b"unitDisplay", cx.text(&ud)?));
    }
    digits.fields(&mut fields);
    fields.push((
        b"useGrouping",
        if grouping == "false" {
            V::bool(false)
        } else {
            cx.text(grouping)?
        },
    ));
    fields.push((b"notation", cx.text(&notation)?));
    if notation == "compact" {
        fields.push((b"compactDisplay", cx.text(&compact)?));
    }
    fields.push((b"signDisplay", cx.text(&sign)?));
    digits.rounding_fields(cx, &mut fields)?;
    cx.data(&fields)
}

pub(crate) fn state_options(cx: &mut Cx<'_>, state: V, names: &[&str]) -> Run<V> {
    let mut fields = Vec::with_capacity(names.len());
    for key in names {
        let value = cx.get(state, key.as_bytes())?;
        if value != V::UNDEFINED {
            fields.push((key.as_bytes(), value));
        }
    }
    cx.record(&fields)
}

fn format(
    provider: &Internationalisation,
    cx: &mut Cx<'_>,
    state: V,
    value: V,
    parts: bool,
) -> Run<V> {
    let number = Number::input(cx, value)?;
    let number_locale = read_text(cx, state, b"locale")?;
    let data = provider.data(&number_locale)?;
    let rows = number_output::render(cx, data, state, number)?;
    if parts {
        crate::parts(cx, rows)
    } else {
        let text: String = rows.into_iter().map(|(_, text)| text).collect();
        cx.text(&text)
    }
}

#[inline(never)]
pub(crate) fn call(
    provider: &Internationalisation,
    cx: &mut Cx<'_>,
    id: u16,
    receiver: V,
    args: &[V],
) -> Run<V> {
    match id {
        ID => {
            let state = configure(provider, cx, args)?;
            cx.instance(ID, state)
        }
        81 => provider.supported(cx, args),
        82 => {
            let state = cx.state(receiver, ID)?;
            state_options(cx, state, OPTIONS)
        }
        83 => {
            cx.state(receiver, ID)?;
            cx.bound(receiver, 84, 1)
        }
        84 | 85 => {
            let state = cx.state(receiver, ID)?;
            format(provider, cx, state, arg(args, 0), id == 85)
        }
        _ => Err(type_error("NumberFormat method")),
    }
}

pub(crate) fn primitive(
    provider: &Internationalisation,
    cx: &mut Cx<'_>,
    receiver: V,
    args: &[V],
) -> Run<V> {
    let state = configure(provider, cx, args)?;
    format(provider, cx, state, receiver, false)
}
