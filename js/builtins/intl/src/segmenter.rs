use crate::{
    arg, locale, member, number, range, type_error, Cx, Internationalisation, IntlClass, Run, V,
};
use exact_text::grapheme::GraphemeState;

pub(crate) const ID: u16 = 160;
pub(crate) const LAST: u16 = 166;
pub(crate) const SEGMENTS: u16 = 176;
pub(crate) const ITERATOR: u16 = 177;
pub(crate) const CLASS: IntlClass = IntlClass {
    constructor: member(ID, b"Segmenter", 0),
    tag: b"Intl.Segmenter",
    statics: &[member(161, b"supportedLocalesOf", 1)],
    methods: &[
        member(162, b"resolvedOptions", 0),
        member(163, b"segment", 1),
    ],
};

fn configure(provider: &Internationalisation, cx: &mut Cx<'_>, args: &[V]) -> Run<V> {
    let list = locale::canonical_list(cx, arg(args, 0))?;
    let options = locale::options_object(cx, arg(args, 1))?;
    let (data, _) = provider.resolve(cx, &list, options)?;
    let granularity = locale::enumeration(
        cx,
        options,
        "granularity",
        &["grapheme", "word", "sentence"],
    )?;
    if let Some(unsupported @ ("word" | "sentence")) = granularity.as_deref() {
        return Err(range(&format!("Segmenter granularity {unsupported}")));
    }
    let locale = cx.text(data.name)?;
    let granularity = cx.text("grapheme")?;
    cx.data(&[(b"locale", locale), (b"granularity", granularity)])
}

fn segment(cx: &mut Cx<'_>, input: V) -> Run<V> {
    let input = cx.string_value(input)?;
    let units = cx.units(input)?;
    cx.reserve((units.len() + 1).saturating_mul(crate::SLOT_BYTES))?;
    let mut offsets = Vec::new();
    let mut state = GraphemeState::default();
    let mut offset = 0;
    let mut meter = crate::Meter::new();
    for character in char::decode_utf16(units) {
        meter.step(cx, 1)?;
        let (boundary, length) = match character {
            Ok(character) => (state.advance(character), character.len_utf16()),
            Err(_) => {
                state = GraphemeState::default();
                (true, 1)
            }
        };
        if boundary {
            offsets.push(V::number(offset as f64));
        }
        offset += length;
    }
    meter.done(cx)?;
    offsets.push(V::number(offset as f64));
    let offsets = cx.array(&offsets)?;
    let contents = cx.data(&[(b"input", input), (b"offsets", offsets)])?;
    cx.auxiliary_prototype(
        SEGMENTS,
        &[member(164, b"containing", 1)],
        Some(member(165, b"[Symbol.iterator]", 0)),
        None,
    )?;
    cx.instance(SEGMENTS, contents)
}

fn offset(cx: &Cx<'_>, offsets: V, index: usize) -> Run<usize> {
    let word = cx.array_element(offsets, index)?;
    word.as_number()
        .filter(|value| value.is_finite() && *value >= 0. && value.fract() == 0.)
        .map(|x| x as usize)
        .ok_or_else(|| type_error("Segmenter offset"))
}

fn record(cx: &mut Cx<'_>, contents: V, offsets: V, index: usize) -> Run<V> {
    let input = cx.get(contents, b"input")?;
    let first = offset(cx, offsets, index)?;
    let end = offset(cx, offsets, index + 1)?;
    let segment = cx.slice(input, first, end)?;
    cx.record(&[
        (b"segment", segment),
        (b"index", V::number(first as f64)),
        (b"input", input),
    ])
}

fn containing(cx: &mut Cx<'_>, contents: V, value: V) -> Run<V> {
    let index = cx.number(value)?;
    let index = if index.is_nan() { 0. } else { index.trunc() };
    let offsets = cx.get(contents, b"offsets")?;
    let size = cx.array_size(offsets)?;
    if size == 0 || index < 0. || index >= offset(cx, offsets, size - 1)? as f64 {
        return Ok(V::UNDEFINED);
    }
    let index = index as usize;
    let (mut first, mut last) = (0, size - 1);
    while last - first > 1 {
        cx.pay(1)?;
        let middle = first + (last - first) / 2;
        if offset(cx, offsets, middle)? <= index {
            first = middle;
        } else {
            last = middle;
        }
    }
    record(cx, contents, offsets, first)
}

fn next(cx: &mut Cx<'_>, state: V) -> Run<V> {
    let contents = cx.get(state, b"contents")?;
    let offsets = cx.get(contents, b"offsets")?;
    let index = cx
        .get(state, b"next")?
        .as_number()
        .filter(|x| x.is_finite() && *x >= 0. && x.fract() == 0. && *x < u32::MAX as f64)
        .ok_or_else(|| type_error("Segmenter iterator index"))? as usize;
    if index + 1 >= cx.array_size(offsets)? {
        return cx.iterator_result(V::UNDEFINED, true);
    }
    let part = record(cx, contents, offsets, index)?;
    let result = cx.iterator_result(part, false)?;
    cx.set(state, b"next", V::number((index + 1) as f64))?;
    Ok(result)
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
        ID => Err(type_error("Segmenter requires new")),
        161 => provider.supported(cx, args),
        162 => {
            let state = cx.state(receiver, ID)?;
            number::state_options(cx, state, &["locale", "granularity"])
        }
        163 => {
            cx.state(receiver, ID)?;
            segment(cx, arg(args, 0))
        }
        164 => {
            let state = cx.state(receiver, SEGMENTS)?;
            containing(cx, state, arg(args, 0))
        }
        165 => {
            let state = cx.state(receiver, SEGMENTS)?;
            let iterator = cx.data(&[(b"contents", state), (b"next", V::int(0))])?;
            cx.auxiliary_prototype(
                ITERATOR,
                &[member(166, b"next", 0)],
                None,
                Some(b"Segmenter String Iterator"),
            )?;
            cx.instance(ITERATOR, iterator)
        }
        166 => {
            let state = cx.state(receiver, ITERATOR)?;
            next(cx, state)
        }
        _ => Err(type_error("Segmenter method")),
    }
}
