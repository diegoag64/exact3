use crate::{
    arg, getter, locale, member, number, range, read_text, type_error, Cx, Internationalisation,
    IntlClass, Meter, Run, V,
};

pub(crate) const ID: u16 = 144;
pub(crate) const LAST: u16 = 148;
pub(crate) const CLASS: IntlClass = IntlClass {
    constructor: member(ID, b"Collator", 0),
    tag: b"Intl.Collator",
    statics: &[member(145, b"supportedLocalesOf", 1)],
    methods: &[member(146, b"resolvedOptions", 0), getter(147, b"compare")],
};

const DATA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/collation.bin"));
const KEYS: &[&str] = &[
    "locale",
    "usage",
    "sensitivity",
    "ignorePunctuation",
    "collation",
    "numeric",
    "caseFirst",
];

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

fn row(code: u32) -> Option<&'static [u8]> {
    let count = word(DATA) as usize;
    let header = &DATA[4..4 + 8 * count];
    let mut low = 0;
    let mut high = count;
    while low < high {
        let at = (low + (high - low) / 2) * 8;
        match code.cmp(&word(&header[at..])) {
            std::cmp::Ordering::Equal => {
                let start = 4 + 8 * count + word(&header[at + 4..]) as usize;
                return Some(&DATA[start..]);
            }
            std::cmp::Ordering::Less => high = at / 8,
            std::cmp::Ordering::Greater => low = at / 8 + 1,
        }
    }
    None
}

/// A collation element source: a row of the Latin table, or a code point the table lacks,
/// which takes the collation algorithm's implicit weights.
#[derive(Clone, Copy)]
enum Unit {
    Row(u32, &'static [u8]),
    Implicit(u32),
}

impl Unit {
    fn code(self) -> u32 {
        match self {
            Self::Row(code, _) | Self::Implicit(code) => code,
        }
    }

    fn class(self) -> u8 {
        match self {
            Self::Row(_, row) => row[0],
            Self::Implicit(_) => 0,
        }
    }
}

fn decompose(cx: &mut Cx<'_>, code: u32, out: &mut Vec<Unit>) -> Run<()> {
    cx.step(1);
    cx.pay(1)?;
    let Some(row) = row(code) else {
        cx.reserve(UNIT_BYTES)?;
        out.push(Unit::Implicit(code));
        return Ok(());
    };
    let decomposed = row[2] as usize;
    if decomposed != 0 {
        for bytes in row[4..4 + decomposed * 4].chunks_exact(4) {
            decompose(cx, word(bytes), out)?;
        }
    } else {
        cx.reserve(UNIT_BYTES)?;
        out.push(Unit::Row(code, row));
    }
    Ok(())
}

/// Fixed charge per element of a collation buffer, the same on every target.
const UNIT_BYTES: usize = 16;

/// Code points of a UTF-16 string; an unpaired surrogate stands for itself.
fn code_points(units: &[u16]) -> impl Iterator<Item = u32> + '_ {
    char::decode_utf16(units.iter().copied())
        .map(|unit| unit.map_or_else(|e| u32::from(e.unpaired_surrogate()), u32::from))
}

fn normalized(cx: &mut Cx<'_>, units: &[u16]) -> Run<Vec<Unit>> {
    let mut out = Vec::new();
    for code in code_points(units) {
        decompose(cx, code, &mut out)?;
    }
    // Canonical ordering: each run of combining marks is ordered by combining class with a
    // stable counting pass, linear in the run.
    let mut cursor = 0;
    let mut run = Vec::new();
    let mut meter = Meter::new();
    while cursor < out.len() {
        meter.step(cx, 1)?;
        if out[cursor].class() == 0 {
            cursor += 1;
            continue;
        }
        let start = cursor;
        while cursor < out.len() && out[cursor].class() != 0 {
            meter.step(cx, 1)?;
            cursor += 1;
        }
        if cursor - start > 1 {
            cx.reserve((cursor - start).saturating_mul(UNIT_BYTES))?;
            run.clear();
            let mut counts = [0usize; 257];
            for unit in &out[start..cursor] {
                meter.step(cx, 1)?;
                run.push(*unit);
                counts[usize::from(unit.class()) + 1] += 1;
            }
            meter.step(cx, 256)?;
            for class in 1..257 {
                counts[class] += counts[class - 1];
            }
            for unit in &run {
                meter.step(cx, 1)?;
                let slot = &mut counts[usize::from(unit.class())];
                out[start + *slot] = *unit;
                *slot += 1;
            }
        }
    }
    meter.done(cx)?;
    Ok(out)
}

fn contraction(units: &[Unit]) -> Option<(usize, &'static [u8])> {
    let table = row(u32::MAX)?;
    let mut rest = &table[1..];
    let mut best = None;
    for _ in 0..table[0] {
        let n = usize::from(rest[0]);
        let codes = &rest[1..1 + 4 * n];
        let count = usize::from(rest[1 + 4 * n]);
        let weights = &rest[2 + 4 * n..2 + 4 * n + 6 * count];
        let matches = units.len() >= n
            && codes
                .chunks_exact(4)
                .zip(units)
                .all(|(code, unit)| word(code) == unit.code());
        if matches && best.is_none_or(|(len, _)| n > len) {
            best = Some((n, weights));
        }
        rest = &rest[2 + 4 * n + 6 * count..];
    }
    best
}

/// The implicit weights of the collation algorithm for a code point without a table row.
fn implicit(code: u32) -> [(u16, u16, u16); 2] {
    let core = matches!(code, 0x4E00..=0x9FFF | 0xFA0E | 0xFA0F | 0xFA11 | 0xFA13 | 0xFA14
        | 0xFA1F | 0xFA21 | 0xFA23 | 0xFA24 | 0xFA27..=0xFA29);
    let extension = matches!(code, 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0x2A700..=0x2EE5F
        | 0x30000..=0x323AF);
    let base = if core {
        0xFB40
    } else if extension {
        0xFB80
    } else {
        0xFBC0
    };
    [
        (base + (code >> 15) as u16, 0x20, 2),
        ((code & 0x7FFF) as u16 | 0x8000, 0, 0),
    ]
}

/// Compares in bounded chunks, paying before each, so no comparison runs past a fuel check.
fn compare_keys<T: Ord>(cx: &mut Cx<'_>, a: &[T], b: &[T]) -> Run<std::cmp::Ordering> {
    const CHUNK: usize = 1024;
    let mut at = 0;
    loop {
        let end = (at + CHUNK).min(a.len().max(b.len()));
        cx.pay(end - at + 1)?;
        cx.step(end - at + 1);
        let left = &a[at.min(a.len())..end.min(a.len())];
        let right = &b[at.min(b.len())..end.min(b.len())];
        match left.cmp(right) {
            std::cmp::Ordering::Equal if end < a.len().max(b.len()) => at = end,
            other => return Ok(other),
        }
    }
}

struct Weights {
    primary: Vec<u32>,
    accent: Vec<u16>,
    case: Vec<u16>,
    variant: Vec<u16>,
}

struct Options {
    ignore: bool,
    numeric: bool,
    upper: bool,
}

impl Weights {
    fn push(&mut self, (p, s, t): (u16, u16, u16), options: &Options) {
        if p != 0 {
            self.primary.push(u32::from(p) << 16);
            self.case.push(u16::from((t >= 8) ^ options.upper));
        }
        if s != 0 {
            self.accent.push(s);
        }
        if t != 0 {
            self.variant.push(if options.upper {
                match t {
                    2 => 8,
                    8 => 2,
                    t => t,
                }
            } else {
                t
            });
        }
    }
}

fn key(cx: &mut Cx<'_>, units: &[u16], options: &Options) -> Run<Weights> {
    let chars = normalized(cx, units)?;
    let mut key = Weights {
        primary: Vec::new(),
        accent: Vec::new(),
        case: Vec::new(),
        variant: Vec::new(),
    };
    let is_digit = |code| (u32::from(b'0')..=u32::from(b'9')).contains(&code);
    let mut i = 0;
    while i < chars.len() {
        let unit = chars[i];
        cx.step(1);
        cx.pay(1)?;
        if let Some((n, weights)) = contraction(&chars[i..]) {
            i += n;
            cx.pay(weights.len() / 6)?;
            cx.reserve(weights.len() / 6 * UNIT_BYTES)?;
            for w in weights.chunks_exact(6) {
                let read = |at: usize| u16::from_le_bytes([w[at], w[at + 1]]);
                key.push((read(0), read(2), read(4)), options);
            }
            continue;
        }
        i += 1;
        let data = match unit {
            Unit::Implicit(code) => {
                cx.reserve(2 * UNIT_BYTES)?;
                for weight in implicit(code) {
                    key.push(weight, options);
                }
                continue;
            }
            Unit::Row(_, data) => data,
        };
        if options.ignore && data[1] != 0 {
            continue;
        }
        if options.numeric && is_digit(unit.code()) {
            let first = i - 1;
            while i < chars.len() && is_digit(chars[i].code()) {
                cx.step(1);
                cx.pay(1)?;
                i += 1;
            }
            let sequence = &chars[first..i];
            let mut nonzero = 0;
            while nonzero + 1 < sequence.len() && sequence[nonzero].code() == u32::from(b'0') {
                cx.step(1);
                cx.pay(1)?;
                nonzero += 1;
            }
            let sequence = &sequence[nonzero..];
            cx.reserve((sequence.len() + 4).saturating_mul(UNIT_BYTES))?;
            let zero = row(u32::from(b'0')).ok_or_else(|| range("Collator digit row"))?;
            let primary = u16::from_le_bytes([zero[4], zero[5]]);
            key.primary
                .extend([u32::from(primary) << 16, sequence.len() as u32]);
            for unit in sequence {
                cx.step(1);
                cx.pay(1)?;
                key.primary.push(unit.code());
            }
            key.accent.push(0x20);
            key.case.push(2);
            key.variant.push(2);
            continue;
        }
        let count = data[3] as usize;
        cx.pay(count)?;
        cx.reserve(count.saturating_mul(UNIT_BYTES))?;
        for weights in data[4..4 + count * 6].chunks_exact(6) {
            let read = |at: usize| u16::from_le_bytes([weights[at], weights[at + 1]]);
            key.push((read(0), read(2), read(4)), options);
        }
    }
    Ok(key)
}

fn configure(provider: &Internationalisation, cx: &mut Cx<'_>, args: &[V]) -> Run<V> {
    let requested = locale::canonical_list(cx, arg(args, 0))?;
    let options = locale::options(cx, arg(args, 1))?;
    let usage = locale::enumeration(cx, options, "usage", &["sort", "search"])?
        .unwrap_or_else(|| "sort".into());
    // A locale without a search tailoring searches with its sort tailoring; the slice's
    // collation data is the root order, which every locale of the slice resolves to.
    let (negotiated, tag) = provider.resolve(cx, &requested, options)?;
    let data = if cx.fuel_schedule() >= exact_js_vm_api::bytecode::AUTHORING_SCHEDULE {
        negotiated
    } else {
        &provider.locales[0]
    };
    let collation = locale::type_option(cx, options, "collation")?;
    // The root order is the slice's only collation; another type is dropped.
    let _ = collation;
    let numeric = locale::option(cx, options, b"numeric")?;
    let numeric = (numeric != V::UNDEFINED).then(|| cx.truth(numeric));
    let numeric_text = numeric.map(|n| if n { "true" } else { "false" });
    let (numeric, number_extension) =
        locale::keyword(tag.as_ref(), "kn", numeric_text, &["true", "false"]);
    let numeric = numeric.as_deref() == Some("true");
    let case = locale::enumeration(cx, options, "caseFirst", &["upper", "lower", "false"])?;
    let (first, case_extension) = locale::keyword(
        tag.as_ref(),
        "kf",
        case.as_deref(),
        &["upper", "lower", "false"],
    );
    let first = first.as_deref().unwrap_or("false");
    let sensitivity = locale::enumeration(
        cx,
        options,
        "sensitivity",
        &["base", "accent", "case", "variant"],
    )?;
    let ignore = locale::option(cx, options, b"ignorePunctuation")?;
    let ignore = V::bool(cx.truth(ignore));
    let mut locale = data.name.to_owned();
    if case_extension || number_extension {
        locale.push_str("-u");
        if case_extension {
            locale.push_str(&format!("-kf-{first}"));
        }
        if number_extension {
            locale.push_str(if numeric { "-kn" } else { "-kn-false" });
        }
    }
    let locale = cx.text(&locale)?;
    let usage = cx.text(&usage)?;
    let sensitivity = cx.text(sensitivity.as_deref().unwrap_or("variant"))?;
    let collation = cx.text("default")?;
    let case = cx.text(first)?;
    cx.data(&[
        (b"locale", locale),
        (b"usage", usage),
        (b"sensitivity", sensitivity),
        (b"ignorePunctuation", ignore),
        (b"collation", collation),
        (b"numeric", V::bool(numeric)),
        (b"caseFirst", case),
    ])
}

fn compare(cx: &mut Cx<'_>, state: V, left: &[u16], right: &[u16]) -> Run<V> {
    let options = Options {
        ignore: cx.get(state, b"ignorePunctuation")?.as_bool() == Some(true),
        numeric: cx.get(state, b"numeric")?.as_bool() == Some(true),
        upper: read_text(cx, state, b"caseFirst")? == "upper",
    };
    let sensitivity = read_text(cx, state, b"sensitivity")?;
    let l = key(cx, left, &options)?;
    let r = key(cx, right, &options)?;
    let mut answer = compare_keys(cx, &l.primary, &r.primary)?;
    if answer.is_eq() {
        answer = match sensitivity.as_str() {
            "base" => std::cmp::Ordering::Equal,
            "accent" => compare_keys(cx, &l.accent, &r.accent)?,
            "case" => compare_keys(cx, &l.case, &r.case)?,
            _ => match compare_keys(cx, &l.accent, &r.accent)? {
                std::cmp::Ordering::Equal => compare_keys(cx, &l.variant, &r.variant)?,
                other => other,
            },
        };
    }
    Ok(V::int(answer as i32))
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
        145 => provider.supported(cx, args),
        146 => {
            let state = cx.state(receiver, ID)?;
            number::state_options(cx, state, KEYS)
        }
        147 => {
            cx.state(receiver, ID)?;
            cx.bound(receiver, 148, 2)
        }
        148 => {
            let state = cx.state(receiver, ID)?;
            let left = cx.string_value(arg(args, 0))?;
            let right = cx.string_value(arg(args, 1))?;
            let left = cx.units(left)?;
            let right = cx.units(right)?;
            compare(cx, state, &left, &right)
        }
        _ => Err(type_error("Collator method")),
    }
}

pub(crate) fn primitive(
    provider: &Internationalisation,
    cx: &mut Cx<'_>,
    receiver: V,
    args: &[V],
) -> Run<V> {
    let left = cx.string_value(receiver)?;
    let right = cx.string_value(arg(args, 0))?;
    let left = cx.units(left)?;
    let right = cx.units(right)?;
    let state = configure(provider, cx, args.get(1..).unwrap_or_default())?;
    compare(cx, state, &left, &right)
}
