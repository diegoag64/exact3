use crate::{range, Cx, LocaleData, Run};

pub(crate) const NAMES: [&str; 11] = [
    "weekday",
    "era",
    "year",
    "month",
    "day",
    "dayPeriod",
    "hour",
    "minute",
    "second",
    "fractionalSecondDigits",
    "timeZoneName",
];
pub(crate) const STYLES: &[&str] = &["full", "long", "medium", "short"];
pub(crate) const WIDTHS: &[&str] = &["numeric", "2-digit", "short", "long", "narrow"];
pub(crate) const ZONES: &[&str] = &[
    "short",
    "long",
    "shortOffset",
    "longOffset",
    "shortGeneric",
    "longGeneric",
];
pub(crate) const HOUR: usize = 6;
pub(crate) const ZONE: usize = 10;

pub(crate) fn field(c: char) -> Option<usize> {
    Some(match c {
        'E' | 'c' | 'e' => 0,
        'G' => 1,
        'y' => 2,
        'M' | 'L' => 3,
        'd' => 4,
        'a' | 'B' | 'b' => 5,
        'h' | 'H' | 'k' | 'K' => HOUR,
        'm' => 7,
        's' => 8,
        'S' => 9,
        'z' | 'O' | 'v' => ZONE,
        _ => return None,
    })
}

pub(crate) fn tokens(
    pattern: &str,
    mut visit: impl FnMut(Option<(char, usize)>, &str) -> Run<()>,
) -> Run<()> {
    let mut chars = pattern.char_indices().peekable();
    let mut quoted = false;
    while let Some((start, c)) = chars.next() {
        if c == '\'' {
            if chars.peek().is_some_and(|&(_, next)| next == '\'') {
                chars.next();
                visit(None, "'")?;
            } else {
                quoted = !quoted;
            }
        } else if !quoted && c.is_ascii_alphabetic() {
            let mut width = 1;
            while chars.peek().is_some_and(|&(_, next)| next == c) {
                chars.next();
                width += 1;
            }
            if field(c).is_none() {
                return Err(range("DateTimeFormat pattern field"));
            }
            visit(Some((c, width)), &pattern[start..start + width])?;
        } else {
            visit(None, &pattern[start..start + c.len_utf8()])?;
        }
    }
    Ok(())
}

pub(crate) fn widths(c: char, n: usize) -> &'static str {
    match c {
        'O' => {
            if n == 4 {
                "longOffset"
            } else {
                "shortOffset"
            }
        }
        'v' => {
            if n == 4 {
                "longGeneric"
            } else {
                "shortGeneric"
            }
        }
        'z' => {
            if n == 4 {
                "long"
            } else {
                "short"
            }
        }
        'G' | 'E' | 'c' | 'e' | 'B' | 'a' | 'b' => match n {
            4 => "long",
            5 => "narrow",
            _ => "short",
        },
        'L' | 'M' if n > 2 => WIDTHS[(n - 1).min(4)],
        _ => {
            if n == 2 {
                "2-digit"
            } else {
                "numeric"
            }
        }
    }
}

fn repeat(c: char, width: usize) -> String {
    std::iter::repeat_n(c, width).collect()
}

fn date_skeleton(data: &LocaleData, dates: [Option<&str>; 5]) -> Run<String> {
    let [weekday, era, year, month, day] = dates;
    let prefix = if era.is_some() { "G" } else { "" };
    let y = if year.is_some() { "y" } else { "" };
    let m = match month {
        Some("long") => "MMMM",
        Some("short" | "narrow") => "MMM",
        Some(_) => "M",
        None => "",
    };
    let e = if weekday.is_some() { "E" } else { "" };
    let d = if day.is_some() { "d" } else { "" };
    let skeleton = |month, weekday| format!("date:skeleton:{prefix}{y}{month}{weekday}{d}");
    let initial = if weekday == Some("long") { "EEEE" } else { e };
    let base = data
        .text(&skeleton(m, initial))
        .or_else(|| data.text(&skeleton(m, e)))
        .or_else(|| {
            (m == "MMMM")
                .then(|| data.text(&skeleton("MMM", e)))
                .flatten()
        })
        .or_else(|| match dates.iter().filter(|v| v.is_some()).count() {
            1 if weekday.is_some() => Some("cccc"),
            1 if era.is_some() => Some("G"),
            1 if month.is_some_and(|m| matches!(m, "long" | "short" | "narrow")) => Some("LLLL"),
            1 if month.is_some() => Some("M"),
            1 if year.is_some() => Some("y"),
            1 if day.is_some() => Some("d"),
            _ => None,
        })
        .ok_or_else(|| range("DateTimeFormat date component combination"))?;
    let mut final_pattern = String::new();
    tokens(base, |part, literal| {
        if let Some((c, current)) = part {
            let index = field(c).unwrap();
            let requested = dates
                .get(index)
                .copied()
                .flatten()
                .ok_or_else(|| range("DateTimeFormat date pattern"))?;
            let width = match (index, requested) {
                (_, "2-digit") => 2,
                (0 | 1 | 3, "narrow") => 5,
                (0 | 1 | 3, "long") => 4,
                (0 | 1 | 3, "short") => 3,
                // Two-digit fields in a locale's date pattern are kept.
                (3 | 4, "numeric") => current.min(2),
                (_, _) => 1,
            };
            final_pattern.push_str(&repeat(c, width));
        } else {
            quote(&mut final_pattern, literal);
        }
        Ok(())
    })?;
    Ok(final_pattern)
}

fn quote(out: &mut String, text: &str) {
    if text == "'" {
        out.push_str("''");
    } else if text.chars().any(|c| c.is_ascii_alphabetic()) {
        out.push('\'');
        out.push_str(text);
        out.push('\'');
    } else {
        out.push_str(text);
    }
}

pub(crate) fn time_skeleton(
    locale: &LocaleData,
    cycle: &str,
    components: &[Option<&str>],
    fraction: usize,
) -> Run<String> {
    let [period, hour, minute, second] = components[..4] else {
        unreachable!()
    };
    let h12 = matches!(cycle, "h11" | "h12");
    let base = match (hour, minute, second) {
        (Some(_), Some(_), Some(_)) => {
            if h12 {
                "hms"
            } else {
                "Hms"
            }
        }
        (Some(_), Some(_), None) => {
            if h12 {
                "hm"
            } else {
                "Hm"
            }
        }
        (Some(_), None, None) => {
            if h12 {
                "h"
            } else {
                "H"
            }
        }
        (None, Some(_), Some(_)) => "ms",
        (None, Some(_), None) => "m",
        (None, None, Some(_)) => "s",
        (None, None, None) => "",
        _ => return Err(range("DateTimeFormat time component combination")),
    };
    let base = locale
        .text(&format!("date:skeleton:{base}"))
        .unwrap_or(base);
    let hour_char = match cycle {
        "h11" => 'K',
        "h12" => 'h',
        "h23" => 'H',
        _ => 'k',
    };
    let mut output = String::new();
    tokens(base, |part, literal| match part {
        Some(('h' | 'H', width)) => {
            output.push_str(&repeat(
                hour_char,
                if hour == Some("2-digit") { 2 } else { width },
            ));
            Ok(())
        }
        Some(('s', width)) => {
            output.push_str(&repeat(
                's',
                if second == Some("2-digit") { 2 } else { width },
            ));
            if fraction != 0 {
                output.push('.');
                output.push_str(&repeat('S', fraction));
            }
            Ok(())
        }
        Some(('m', width)) => {
            output.push_str(&repeat(
                'm',
                if minute == Some("2-digit") { 2 } else { width },
            ));
            Ok(())
        }
        Some(('a', _)) if period.is_some() => {
            let n = match period.unwrap() {
                "long" => 4,
                "narrow" => 5,
                _ => 1,
            };
            output.push_str(&repeat('B', n));
            Ok(())
        }
        _ => {
            if part.is_some() {
                output.push_str(literal);
            } else {
                quote(&mut output, literal);
            }
            Ok(())
        }
    })?;
    if fraction != 0 && second.is_none() {
        if !output.is_empty() {
            return Err(range(
                "DateTimeFormat fractionalSecondDigits without second",
            ));
        }
        output.push_str(&repeat('S', fraction));
    }
    if hour.is_none() {
        if let Some(period) = period {
            if !output.is_empty() {
                return Err(range("DateTimeFormat dayPeriod without hour"));
            }
            output = repeat(
                'B',
                match period {
                    "long" => 4,
                    "narrow" => 5,
                    _ => 1,
                },
            );
        }
    }
    Ok(output)
}

pub(crate) fn pattern(
    cx: &mut Cx<'_>,
    data: &LocaleData,
    sizes: [Option<&str>; 11],
    fraction: usize,
    styles: (Option<&str>, Option<&str>),
    cycle: &str,
) -> Run<String> {
    let (date_style, time_style) = styles;
    let (mut date, mut time);
    if date_style.is_some() || time_style.is_some() {
        let style = |part: &str, style: Option<&str>| {
            style
                .and_then(|s| data.text(&format!("date:{part}:{s}")))
                .unwrap_or_default()
        };
        date = style("date", date_style).to_owned();
        let raw = style("time", time_style);
        if !raw.is_empty() {
            let detailed = matches!(time_style, Some("full" | "long" | "medium"));
            let components = [
                None,
                Some("numeric"),
                Some("numeric"),
                detailed.then_some("numeric"),
            ];
            time = time_skeleton(data, cycle, &components, 0)?;
            match time_style {
                Some("long") => time.push_str(" z"),
                Some("full") => time.push_str(" zzzz"),
                _ => {}
            }
        } else {
            time = String::new();
        }
    } else {
        let dates: [Option<&str>; 5] = sizes[..5].try_into().unwrap();
        date = if dates.iter().any(Option::is_some) {
            date_skeleton(data, dates)?
        } else {
            String::new()
        };
        time = time_skeleton(data, cycle, &sizes[5..9], fraction)?;
        if let Some(zone) = sizes[ZONE] {
            let zone = match zone {
                "short" => "z",
                "long" => "zzzz",
                "shortOffset" => "O",
                "longOffset" => "OOOO",
                "shortGeneric" => "v",
                _ => "vvvv",
            };
            if time.is_empty() && !date.is_empty() {
                date.push_str(", ");
                date.push_str(zone);
            } else {
                if sizes[HOUR].is_some()
                    && sizes[7..10].iter().all(Option::is_none)
                    && matches!(cycle, "h23" | "h24")
                {
                    if let Some(suffix) = data
                        .text("date:skeleton:Hv")
                        .and_then(|pattern| pattern.strip_prefix("HH"))
                        .and_then(|pattern| pattern.strip_suffix(" v"))
                    {
                        time.push_str(suffix);
                    }
                }
                if !time.is_empty() {
                    time.push(' ');
                }
                time.push_str(zone);
            }
        }
    }
    let value = match (date.is_empty(), time.is_empty()) {
        (true, _) => time,
        (_, true) => date,
        (false, false) => {
            let template = date_style
                .and_then(|s| data.text(&format!("date:dateTime:{s}")))
                .unwrap_or("{1}, {0}");
            template.replace("{0}", &time).replace("{1}", &date)
        }
    };
    cx.pay(value.len())?;
    Ok(value)
}
