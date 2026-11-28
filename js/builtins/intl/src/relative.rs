use crate::{
    arg,
    decimal::{Magnitude, Number},
    digits::Digits,
    locale, member, number, number_output, range, read_text, type_error, Cx, Internationalisation,
    IntlClass, Run, V,
};

pub(crate) const ID: u16 = 96;
pub(crate) const LAST: u16 = 100;
pub(crate) const CLASS: IntlClass = IntlClass {
    constructor: member(ID, b"RelativeTimeFormat", 0),
    tag: b"Intl.RelativeTimeFormat",
    statics: &[member(97, b"supportedLocalesOf", 1)],
    methods: &[
        member(98, b"resolvedOptions", 0),
        member(99, b"format", 2),
        member(100, b"formatToParts", 2),
    ],
};

const KEYS: &[&str] = &["locale", "style", "numeric", "numberingSystem"];
const UNITS: &[&str] = &[
    "second", "minute", "hour", "day", "week", "month", "quarter", "year",
];

fn configure(provider: &Internationalisation, cx: &mut Cx<'_>, args: &[V]) -> Run<V> {
    let locales = locale::canonical_list(cx, arg(args, 0))?;
    let o = locale::options(cx, arg(args, 1))?;
    let (data, tag) = provider.resolve(cx, &locales, o)?;
    let locale = number::numbering(cx, o, tag.as_ref(), data.name)?;
    let style = locale::enumeration(cx, o, "style", &["long", "short", "narrow"])?;
    let numeric = locale::enumeration(cx, o, "numeric", &["always", "auto"])?;
    let values = [
        locale.as_str(),
        style.as_deref().unwrap_or("long"),
        numeric.as_deref().unwrap_or("always"),
        "latn",
    ];
    let mut fields = Vec::new();
    for (&key, value) in KEYS.iter().zip(values) {
        fields.push((key.as_bytes(), cx.text(value)?));
    }
    cx.data(&fields)
}

fn format(
    provider: &Internationalisation,
    cx: &mut Cx<'_>,
    state: V,
    args: &[V],
    parts: bool,
) -> Run<V> {
    let input = cx.number(arg(args, 0))?;
    let unit = cx.string(arg(args, 1))?;
    let unit = unit.strip_suffix('s').unwrap_or(&unit);
    if !input.is_finite() {
        return Err(range("RelativeTimeFormat finite value required"));
    }
    if !UNITS.contains(&unit) {
        return Err(range("RelativeTimeFormat unit"));
    }
    let locale = read_text(cx, state, b"locale")?;
    let data = provider.data(&locale)?;
    let style = read_text(cx, state, b"style")?;
    let styles: &[&str] = match style.as_str() {
        "narrow" => &["-narrow", "-short", ""],
        "short" => &["-short", ""],
        _ => &[""],
    };
    let lookup = |key: &str| {
        styles
            .iter()
            .find_map(|style| data.text(&format!("relative:{unit}{style}:{key}")))
    };
    if input.fract() == 0.
        && (-2. ..=2.).contains(&input)
        && read_text(cx, state, b"numeric")? == "auto"
    {
        if let Some(text) = lookup(&(input as i32).to_string()) {
            return if parts {
                crate::parts(cx, vec![("literal", text.into())])
            } else {
                cx.text(text)
            };
        }
    }
    let number = Number::from_f64(cx, input)?;
    let Magnitude::Finite(decimal) = number.magnitude else {
        return Err(range("RelativeTimeFormat finite value required"));
    };
    let digits = Digits::read(cx, V::UNDEFINED, (0, 3), false)?;
    let (decimal, min_fraction) = digits.resolve(cx, &decimal, number.negative)?;
    let category = if decimal.one() && min_fraction == 0 {
        "one"
    } else {
        "other"
    };
    let direction = if number.negative { "past" } else { "future" };
    let pattern = lookup(&format!("{direction}:{category}"))
        .ok_or_else(|| range("RelativeTimeFormat pattern"))?;
    let (before, after) = pattern
        .split_once("{0}")
        .ok_or_else(|| range("RelativeTimeFormat number placeholder"))?;
    let (integer, fraction) = decimal.strings(cx, 1, min_fraction)?;
    let number = number_output::plain(cx, data, integer, fraction, "auto")?;
    if !parts {
        let mut result = before.to_owned();
        for (_, part) in number {
            result.push_str(&part);
        }
        result.push_str(after);
        return cx.text(&result);
    }
    let mut result = Vec::new();
    let unit = cx.text(unit)?;
    if !before.is_empty() {
        result.push(part(cx, "literal", before, None)?);
    }
    for (kind, value) in number {
        result.push(part(cx, kind, &value, Some(unit))?);
    }
    if !after.is_empty() {
        result.push(part(cx, "literal", after, None)?);
    }
    cx.array(&result)
}

fn part(cx: &mut Cx<'_>, kind: &str, value: &str, unit: Option<V>) -> Run<V> {
    let tag = cx.text(kind)?;
    let value = cx.text(value)?;
    let fields = [
        (b"type".as_slice(), tag),
        (b"value", value),
        (b"unit", unit.unwrap_or(V::UNDEFINED)),
    ];
    cx.record(&fields[..if unit.is_some() { 3 } else { 2 }])
}

#[inline(never)]
pub(crate) fn call(
    provider: &Internationalisation,
    cx: &mut Cx<'_>,
    id: u16,
    receiver: V,
    args: &[V],
    construct: bool,
) -> Run<V> {
    match id {
        ID if construct => {
            let state = configure(provider, cx, args)?;
            cx.instance(ID, state)
        }
        ID => Err(type_error("RelativeTimeFormat requires new")),
        97 => provider.supported(cx, args),
        98 => {
            let state = cx.state(receiver, ID)?;
            number::state_options(cx, state, KEYS)
        }
        99 | 100 => {
            let state = cx.state(receiver, ID)?;
            format(provider, cx, state, args, id == 100)
        }
        _ => Err(type_error("RelativeTimeFormat method")),
    }
}
