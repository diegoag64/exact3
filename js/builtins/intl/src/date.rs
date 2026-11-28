use crate::date_pattern::{self as pattern, NAMES};
use crate::{
    arg, getter, locale, member, range, type_error, zone, Cx, Internationalisation, IntlClass,
    LocaleData, Run, V,
};
use exact_js_builtins_core::{clip_date, local_date_parts, DateParts};

pub(crate) const ID: u16 = 64;
pub(crate) const LAST: u16 = 69;
pub(crate) const CLASS: IntlClass = IntlClass {
    constructor: member(ID, b"DateTimeFormat", 0),
    tag: b"Intl.DateTimeFormat",
    statics: &[member(65, b"supportedLocalesOf", 1)],
    methods: &[
        member(66, b"resolvedOptions", 0),
        getter(67, b"format"),
        member(69, b"formatToParts", 1),
    ],
};

fn styles(cx: &mut Cx<'_>, o: V) -> Run<(Option<String>, Option<String>)> {
    Ok((
        locale::enumeration(cx, o, "dateStyle", pattern::STYLES)?,
        locale::enumeration(cx, o, "timeStyle", pattern::STYLES)?,
    ))
}

fn init(
    provider: &Internationalisation,
    cx: &mut Cx<'_>,
    args: &[V],
    defaults: Option<&str>,
) -> Run<V> {
    let locales = locale::canonical_list(cx, arg(args, 0))?;
    let object = locale::options(cx, arg(args, 1))?;
    let (data, tag) = provider.resolve(cx, &locales, object)?;
    let option = |key| {
        tag.as_ref()
            .and_then(|tag| tag.unicode.get(key))
            .map(String::as_str)
    };
    let calendar = locale::type_option(cx, object, "calendar")?;
    let numbering = locale::type_option(cx, object, "numberingSystem")?;
    let hour12 = locale::option(cx, object, b"hour12")?;
    let hour = locale::enumeration(cx, object, "hourCycle", &["h11", "h12", "h23", "h24"])?;
    let mut extensions = String::new();
    for (key, explicit) in [("ca", calendar.as_deref()), ("nu", numbering.as_deref())] {
        let supported = if key == "ca" { "gregory" } else { "latn" };
        if let (_, true) = locale::keyword(tag.as_ref(), key, explicit, &[supported]) {
            extensions.push_str(&format!("-{key}-{supported}"));
        }
    }
    let cycles = ["h11", "h12", "h23", "h24"];
    let tag_cycle = option("hc").filter(|value| cycles.contains(value));
    let inferred = if data.name == "en-GB" { "h23" } else { "h12" };
    let (cycle, chosen_hc) = if hour12 == V::UNDEFINED {
        let cycle = hour.as_deref().or(tag_cycle).unwrap_or(inferred);
        (cycle, tag_cycle == Some(cycle))
    } else {
        (if cx.truth(hour12) { "h12" } else { "h23" }, false)
    };
    // The keys in a resolved Unicode extension are put in ASCII order.
    if chosen_hc {
        let at = if extensions.starts_with("-ca-") {
            "-ca-gregory".len()
        } else {
            0
        };
        extensions.insert_str(at, &format!("-hc-{cycle}"));
    }
    let locale = if extensions.is_empty() {
        data.name.into()
    } else {
        format!("{}-u{extensions}", data.name)
    };
    // A zone asked for by name comes from the slice; the session's zone comes with the rules
    // its host supplied, which the formatter keeps.
    let mut rules = None;
    let zone = if let Some(value) = locale::string_option(cx, object, "timeZone")? {
        zone::Zone::parse(cx, &value)?
    } else {
        let inputs = cx.inputs()?;
        let len = inputs.time_zone.len() + inputs.time_zone_rules.len();
        cx.pay(len)?;
        cx.reserve(len.saturating_mul(3))?;
        let inputs = cx.inputs()?;
        let (name, data) = (inputs.time_zone.clone(), inputs.time_zone_rules.clone());
        if data.is_empty() {
            zone::Zone::parse(cx, &name)?
        } else {
            rules = Some(hex(&data));
            zone::Zone::Rules(name, data)
        }
    };
    let zone_name = zone.name();
    let mut fields: [Option<String>; 11] = std::array::from_fn(|_| None);
    let mut fractional = 0;
    for (index, name) in NAMES.into_iter().enumerate() {
        let widths = match index {
            0 | 1 | 5 => &pattern::WIDTHS[2..],
            3 => pattern::WIDTHS,
            9 => {
                let value = locale::option(cx, object, name.as_bytes())?;
                if value != V::UNDEFINED {
                    let number = cx.number(value)?;
                    if !(1. ..=3.).contains(&number) {
                        return Err(range(name));
                    }
                    fractional = number.floor() as usize;
                    fields[index] = Some(String::new());
                }
                continue;
            }
            10 => pattern::ZONES,
            _ => &pattern::WIDTHS[..2],
        };
        fields[index] = locale::enumeration(cx, object, name, widths)?;
    }
    // The basic matcher is answered by the best-fit matcher, as the reference engine answers it.
    locale::enumeration(cx, object, "formatMatcher", &["basic", "best fit"])?;
    let style = styles(cx, object)?;
    let styled = style.0.is_some() || style.1.is_some();
    if (defaults == Some("date") && style.1.is_some())
        || (defaults == Some("time") && style.0.is_some())
    {
        return Err(type_error(
            "DateTimeFormat style conflicts with the requested date or time",
        ));
    }
    if styled && fields.iter().any(Option::is_some) {
        return Err(type_error("DateTimeFormat styles and components"));
    }
    if !styled {
        // ToDateTimeOptions: an era or a zone name alone does not satisfy a required date.
        let date_fields = [0, 2, 3, 4];
        let time_fields = [5, 6, 7, 8, 9];
        let required: &[usize] = match defaults {
            Some("date") => &date_fields,
            Some("time") => &time_fields,
            _ => &[0, 2, 3, 4, 5, 6, 7, 8, 9],
        };
        match (defaults, required.iter().all(|&i| fields[i].is_none())) {
            (Some("time"), true) => {
                for value in &mut fields[6..=8] {
                    *value = Some("numeric".into());
                }
            }
            (default, true) => {
                for value in &mut fields[2..=4] {
                    *value = Some("numeric".into());
                }
                if default == Some("any") {
                    for value in &mut fields[6..=8] {
                        *value = Some("numeric".into());
                    }
                }
            }
            _ => {}
        }
    }
    let style = (style.0.as_deref(), style.1.as_deref());
    let format = pattern::pattern(
        cx,
        data,
        fields.each_ref().map(|v| v.as_deref()),
        fractional,
        style,
        cycle,
    )?;
    let mut reported: [Option<(char, usize)>; 11] = [None; 11];
    pattern::tokens(&format, |token, _| {
        if let Some((c, n)) = token {
            reported[pattern::field(c).unwrap()] = Some((c, n));
        }
        Ok(())
    })?;
    let mut properties = Vec::new();
    for (key, value) in [
        ("locale", locale.as_str()),
        ("calendar", "gregory"),
        ("numberingSystem", "latn"),
        ("timeZone", zone_name.as_str()),
    ] {
        properties.push((key.as_bytes(), cx.text(value)?));
    }
    if reported[pattern::HOUR].is_some() {
        properties.push((b"hourCycle", cx.text(cycle)?));
        properties.push((b"hour12", V::bool(matches!(cycle, "h11" | "h12"))));
    }
    if styled {
        for (name, value) in [("dateStyle", style.0), ("timeStyle", style.1)] {
            if let Some(value) = value {
                properties.push((name.as_bytes(), cx.text(value)?));
            }
        }
    } else {
        for (index, (name, value)) in NAMES.into_iter().zip(reported).enumerate() {
            if let Some((c, n)) = value {
                if c == 'a' && fields[index].is_none() {
                    continue;
                }
                let value = if c == 'S' {
                    V::int(n as i32)
                } else {
                    cx.text(pattern::widths(c, n))?
                };
                properties.push((name.as_bytes(), value));
            }
        }
    }
    let options = cx.data(&properties)?;
    let format = cx.text(&format)?;
    match rules {
        Some(rules) => {
            let rules = cx.text(&rules)?;
            cx.data(&[
                (b"options", options),
                (b"pattern", format),
                (b"zoneRules", rules),
            ])
        }
        None => cx.data(&[(b"options", options), (b"pattern", format)]),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Decodes the hex text a formatter keeps its session zone's rules in.
pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    (bytes.len() % 2 == 0).then_some(())?;
    bytes
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

fn read_string(cx: &mut Cx<'_>, object: V, key: &[u8]) -> Run<String> {
    let value = cx.get(object, key)?;
    cx.string(value)
}

fn copy_options(cx: &mut Cx<'_>, state: V) -> Run<V> {
    let options = cx.get(state, b"options")?;
    let mut properties = Vec::new();
    for key in [
        "locale",
        "calendar",
        "numberingSystem",
        "timeZone",
        "hourCycle",
        "hour12",
    ]
    .into_iter()
    .chain(NAMES)
    .chain(["dateStyle", "timeStyle"])
    {
        let value = cx.get(options, key.as_bytes())?;
        if value != V::UNDEFINED {
            properties.push((key.as_bytes(), value));
        }
    }
    cx.record(&properties)
}

fn width(n: usize) -> &'static str {
    match n {
        4 => "wide",
        5 => "narrow",
        _ => "abbreviated",
    }
}

fn label(
    data: &LocaleData,
    kind: &str,
    context: &str,
    n: usize,
    value: impl std::fmt::Display,
) -> Run<String> {
    data.text(&format!("date:{kind}:{context}:{}:{value}", width(n)))
        .or_else(|| data.text(&format!("date:{kind}:format:{}:{value}", width(n))))
        .map(str::to_owned)
        .ok_or_else(|| range("DateTimeFormat locale label"))
}

fn render_field(
    c: char,
    n: usize,
    data: &LocaleData,
    at: DateParts,
    offset: i32,
    utc: bool,
) -> Run<(&'static str, String)> {
    let [year, month, day, hour, minute, second, millisecond] = at.fields;
    let month = month + 1;
    let after = year > 0;
    let year = if after { year } else { 1 - year };
    let padded = |number: i64| {
        if n == 2 {
            format!("{number:02}")
        } else {
            number.to_string()
        }
    };
    let index = pattern::field(c).unwrap();
    let kind = NAMES[index];
    Ok(match c {
        'E' | 'e' | 'c' => {
            let key = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"][at.weekday];
            let context = if c == 'c' { "stand-alone" } else { "format" };
            (kind, label(data, "day", context, n, key)?)
        }
        'G' => {
            let cat = match n {
                4 => "eraNames",
                5 => "eraNarrow",
                _ => "eraAbbr",
            };
            let key = format!("date:{cat}:{}", u8::from(after));
            (
                kind,
                data.text(&key)
                    .ok_or_else(|| range("DateTimeFormat era"))?
                    .into(),
            )
        }
        'y' => (kind, padded(if n == 2 { year % 100 } else { year })),
        'M' | 'L' if n > 2 => {
            let context = if c == 'L' { "stand-alone" } else { "format" };
            (kind, label(data, "month", context, n, month)?)
        }
        'M' | 'L' => (kind, padded(month)),
        'd' => (kind, padded(day)),
        'h' => (kind, padded(if hour % 12 == 0 { 12 } else { hour % 12 })),
        'k' => (kind, padded(if hour == 0 { 24 } else { hour })),
        'K' => (kind, padded(hour % 12)),
        'H' => (kind, padded(hour)),
        'm' => (kind, padded(minute)),
        's' => (kind, padded(second)),
        'S' if (1..=3).contains(&n) => (
            "fractionalSecond",
            format!("{millisecond:03}")[..n].to_owned(),
        ),
        'a' => {
            let key = if hour < 12 { "am" } else { "pm" };
            (kind, label(data, "dayPeriod", "format", n, key)?)
        }
        'B' | 'b' => {
            // Midnight and noon are the `at` periods of `b`; `B` has the flexible periods only.
            let at = c == 'b' && minute == 0 && second == 0;
            let key = match hour {
                0 if at => "midnight",
                12 if at => "noon",
                6..=11 => "morning1",
                12..=17 => "afternoon1",
                18..=20 => "evening1",
                _ => "night1",
            };
            (kind, label(data, "dayPeriod", "format", n, key)?)
        }
        'O' => (
            kind,
            data.text("date:zone:gmtFormat")
                .unwrap()
                .replace("{0}", &zone::display(offset, n == 4)),
        ),
        'z' if utc && n == 4 => (kind, data.text("date:zone:utcLong").unwrap().into()),
        'z' if utc => (kind, "UTC".into()),
        // UTC has no generic names, and the slice holds no localized names for other zones;
        // TR35 falls back to the localized GMT format.
        'z' | 'v' => (
            kind,
            data.text("date:zone:gmtFormat")
                .unwrap()
                .replace("{0}", &zone::display(offset, n == 4)),
        ),
        _ => return Err(range("DateTimeFormat pattern field")),
    })
}

fn render(
    provider: &Internationalisation,
    cx: &mut Cx<'_>,
    state: V,
    millis: f64,
    parts: bool,
) -> Run<V> {
    let millis = clip_date(millis);
    if millis.is_nan() {
        return Err(range("DateTimeFormat invalid time value"));
    }
    let parsed = read_string(cx, state, b"pattern")?;
    let options = cx.get(state, b"options")?;
    let zone = read_string(cx, options, b"timeZone")?;
    let locale = read_string(cx, options, b"locale")?;
    let data = provider.data(&locale)?;
    let rules = cx.get(state, b"zoneRules")?;
    let zone = if rules == V::UNDEFINED {
        zone::Zone::parse(cx, &zone)?
    } else {
        let text = cx.string(rules)?;
        let data = unhex(&text).ok_or_else(|| range("DateTimeFormat zone rules"))?;
        zone::Zone::Rules(zone, data)
    };
    let offset = zone.at(cx, millis)?.seconds;
    let utc = zone.name() == "UTC";
    // The instant is clipped once; its local time may lie up to a day beyond the limit.
    let date = local_date_parts(millis + f64::from(offset) * 1000.)
        .ok_or_else(|| range("DateTimeFormat invalid time value"))?;
    cx.pay(parsed.len())?;
    cx.reserve(parsed.len().saturating_mul(24))?;
    let mut output: Vec<(&str, String)> = Vec::new();
    pattern::tokens(&parsed, |token, literal| {
        if let Some((c, n)) = token {
            output.push(render_field(c, n, data, date, offset, utc)?);
        } else if let Some(("literal", previous)) = output.last_mut() {
            previous.push_str(literal);
        } else {
            output.push(("literal", literal.into()));
        }
        Ok(())
    })?;
    if parts {
        crate::parts(cx, output)
    } else {
        let text: String = output.into_iter().map(|(_, t)| t).collect();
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
            let state = init(provider, cx, args, None)?;
            cx.instance(ID, state)
        }
        65 => provider.supported(cx, args),
        66 => {
            let state = cx.state(receiver, ID)?;
            copy_options(cx, state)
        }
        67 => {
            cx.state(receiver, ID)?;
            cx.bound(receiver, 68, 1)
        }
        68 | 69 => {
            let state = cx.state(receiver, ID)?;
            let value = arg(args, 0);
            let millis = if value == V::UNDEFINED {
                cx.inputs()?.clock_ms as f64
            } else {
                cx.number(value)?
            };
            render(provider, cx, state, millis, id == 69)
        }
        _ => Err(type_error("DateTimeFormat method")),
    }
}

pub(crate) fn primitive(
    provider: &Internationalisation,
    cx: &mut Cx<'_>,
    millis: f64,
    args: &[V],
    defaults: &str,
) -> Run<V> {
    if millis.is_nan() {
        return cx.text("Invalid Date");
    }
    let state = init(provider, cx, args, Some(defaults))?;
    render(provider, cx, state, millis, false)
}
