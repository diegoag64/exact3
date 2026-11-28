use crate::{
    arg,
    decimal::{Magnitude, Number},
    digits::Digits,
    locale, member, range, read_text, type_error, Cx, Internationalisation, IntlClass, Run, V,
};

pub(crate) const ID: u16 = 128;
pub(crate) const LAST: u16 = 132;
pub(crate) const CLASS: IntlClass = IntlClass {
    constructor: member(ID, b"PluralRules", 0),
    tag: b"Intl.PluralRules",
    statics: &[member(129, b"supportedLocalesOf", 1)],
    methods: &[
        member(130, b"resolvedOptions", 0),
        member(131, b"select", 1),
        member(132, b"selectRange", 2),
    ],
};

const KEYS: &[&str] = &[
    "locale",
    "type",
    "minimumIntegerDigits",
    "minimumFractionDigits",
    "maximumFractionDigits",
    "minimumSignificantDigits",
    "maximumSignificantDigits",
    "pluralCategories",
    "roundingIncrement",
    "roundingMode",
    "roundingPriority",
    "trailingZeroDisplay",
];

fn configure(provider: &Internationalisation, cx: &mut Cx<'_>, args: &[V]) -> Run<V> {
    let requested = locale::canonical_list(cx, arg(args, 0))?;
    let o = locale::options(cx, arg(args, 1))?;
    provider.resolve(cx, &requested, o)?;
    let kind = locale::enumeration(cx, o, "type", &["cardinal", "ordinal"])?;
    let kind = kind.as_deref().unwrap_or("cardinal");
    let digits = Digits::read(cx, o, (0, 3), false)?;
    let mut fields = vec![
        (b"locale".as_slice(), cx.text("en")?),
        (b"type", cx.text(kind)?),
    ];
    digits.fields(&mut fields);
    digits.rounding_fields(cx, &mut fields)?;
    cx.data(&fields)
}

fn select(cx: &mut Cx<'_>, state: V, input: f64) -> Run<&'static str> {
    let number = Number::from_f64(cx, input)?;
    let Magnitude::Finite(decimal) = number.magnitude else {
        return Ok("other");
    };
    let digits = Digits::from_state(cx, state)?;
    let (decimal, minimum) = digits.resolve(cx, &decimal, number.negative)?;
    let visible_fraction = minimum.max(decimal.fractional_digits());
    let kind = read_text(cx, state, b"type")?;
    if kind == "cardinal" {
        return Ok(if decimal.one() && visible_fraction == 0 {
            "one"
        } else {
            "other"
        });
    }
    if decimal.fractional_digits() > 0 {
        return Ok("other");
    }
    cx.pay(decimal.exponent().max(0) as usize + 1)?;
    let mod_100 = decimal.integer_mod(100);
    Ok(match (mod_100 % 10, mod_100) {
        (1, n) if n != 11 => "one",
        (2, n) if n != 12 => "two",
        (3, n) if n != 13 => "few",
        _ => "other",
    })
}

fn resolved(cx: &mut Cx<'_>, state: V) -> Run<V> {
    let kind = read_text(cx, state, b"type")?;
    let categories: &[&str] = if kind == "ordinal" {
        &["one", "two", "few", "other"]
    } else {
        &["one", "other"]
    };
    let mut fields = Vec::new();
    for name in KEYS {
        let value = if *name == "pluralCategories" {
            locale::strings(cx, categories.iter().copied())?
        } else {
            cx.get(state, name.as_bytes())?
        };
        if value != V::UNDEFINED {
            fields.push((name.as_bytes(), value));
        }
    }
    cx.record(&fields)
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
        ID => Err(type_error("PluralRules requires new")),
        129 => provider.supported(cx, args),
        130 => {
            let state = cx.state(receiver, ID)?;
            resolved(cx, state)
        }
        131 => {
            let state = cx.state(receiver, ID)?;
            let input = cx.number(arg(args, 0))?;
            let selected = select(cx, state, input)?;
            cx.text(selected)
        }
        132 => {
            cx.state(receiver, ID)?;
            if matches!(arg(args, 0), V::UNDEFINED) || matches!(arg(args, 1), V::UNDEFINED) {
                return Err(type_error("PluralRules.selectRange requires both values"));
            }
            let start = cx.number(arg(args, 0))?;
            let end = cx.number(arg(args, 1))?;
            if start.is_nan() || end.is_nan() {
                return Err(range("PluralRules.selectRange NaN"));
            }
            cx.text("other")
        }
        _ => Err(type_error("PluralRules method")),
    }
}
