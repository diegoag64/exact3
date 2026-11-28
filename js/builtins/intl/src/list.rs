use crate::{
    arg, locale, member, number, range, read_text, type_error, Cx, Internationalisation, IntlClass,
    Run, V,
};

pub(crate) const ID: u16 = 112;
pub(crate) const LAST: u16 = 116;
pub(crate) const CLASS: IntlClass = IntlClass {
    constructor: member(ID, b"ListFormat", 0),
    tag: b"Intl.ListFormat",
    statics: &[member(113, b"supportedLocalesOf", 1)],
    methods: &[
        member(114, b"resolvedOptions", 0),
        member(115, b"format", 1),
        member(116, b"formatToParts", 1),
    ],
};

const KEYS: &[&str] = &["locale", "type", "style"];

fn configure(provider: &Internationalisation, cx: &mut Cx<'_>, args: &[V]) -> Run<V> {
    let requested = locale::canonical_list(cx, arg(args, 0))?;
    let o = locale::options_object(cx, arg(args, 1))?;
    let (locale, _) = provider.resolve(cx, &requested, o)?;
    let kind = locale::enumeration(cx, o, "type", &["conjunction", "disjunction", "unit"])?;
    let style = locale::enumeration(cx, o, "style", &["long", "short", "narrow"])?;
    let result = [
        locale.name,
        kind.as_deref().unwrap_or("conjunction"),
        style.as_deref().unwrap_or("long"),
    ];
    let mut fields = Vec::new();
    for (&key, value) in KEYS.iter().zip(result) {
        fields.push((key.as_bytes(), cx.text(value)?));
    }
    cx.data(&fields)
}

fn format(
    provider: &Internationalisation,
    cx: &mut Cx<'_>,
    state: V,
    elements: V,
    parts: bool,
) -> Run<V> {
    let locale = read_text(cx, state, b"locale")?;
    let data = provider.data(&locale)?;
    let kind = match read_text(cx, state, b"type")?.as_str() {
        "conjunction" => "standard",
        "disjunction" => "or",
        _ => "unit",
    };
    let style = read_text(cx, state, b"style")?;
    let style = if style == "long" {
        String::new()
    } else {
        format!("-{style}")
    };
    // Elements stay the VM's strings, so an unpaired surrogate is returned unchanged.
    let mut strings = Vec::new();
    if elements != V::UNDEFINED {
        let iterator = cx.iterator(elements)?;
        while let Some(item) = cx.next(iterator)? {
            cx.step(1);
            cx.pay(1)?;
            if !cx.is_string(item) {
                cx.close(iterator)?;
                return Err(type_error("ListFormat requires string elements"));
            }
            cx.reserve(ELEMENT_BYTES)?;
            strings.push(item);
        }
    }
    let len = strings.len();
    cx.pay(len)?;
    cx.reserve(len.saturating_mul(2 * ELEMENT_BYTES))?;
    let mut result: Vec<(bool, V)> = Vec::new();
    for (index, item) in strings.into_iter().enumerate() {
        cx.step(1);
        if index != 0 {
            let row = if len == 2 {
                "2"
            } else if index == len - 1 {
                "end"
            } else if index == 1 {
                "start"
            } else {
                "middle"
            };
            let pattern = data
                .text(&format!("list:{kind}{style}:{row}"))
                .ok_or_else(|| range("ListFormat pattern"))?;
            let middle = pattern
                .strip_prefix("{0}")
                .and_then(|pattern| pattern.strip_suffix("{1}"))
                .ok_or_else(|| range("ListFormat pattern order"))?;
            if !middle.is_empty() {
                result.push((false, cx.text(middle)?));
            }
        }
        result.push((true, item));
    }
    if parts {
        let element = cx.text("element")?;
        let literal = cx.text("literal")?;
        let mut values = Vec::with_capacity(result.len());
        for (is_element, value) in result {
            cx.step(1);
            let kind = if is_element { element } else { literal };
            values.push(cx.record(&[(b"type", kind), (b"value", value)])?);
        }
        cx.array(&values)
    } else {
        let mut joined = Vec::new();
        for (_, value) in result {
            let units = cx.units(value)?;
            for chunk in units.chunks(1024) {
                cx.pay(chunk.len() + 1)?;
                cx.step(chunk.len() + 1);
                joined.extend_from_slice(chunk);
            }
        }
        cx.from_units(&joined)
    }
}

/// Fixed charge per list element, the same on every target.
const ELEMENT_BYTES: usize = 32;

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
        ID => Err(type_error("ListFormat requires new")),
        113 => provider.supported(cx, args),
        114 => {
            let state = cx.state(receiver, ID)?;
            number::state_options(cx, state, KEYS)
        }
        115 | 116 => {
            let state = cx.state(receiver, ID)?;
            format(provider, cx, state, arg(args, 0), id == 116)
        }
        _ => Err(type_error("ListFormat method")),
    }
}
