use crate::{range, Cx, Run, ZONES};
use exact_js_builtins_core::{compose_date, date_parts};

static DATA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/zones.bin"));
const ROW: usize = 14;

#[derive(Clone, Copy)]
pub(crate) struct Offset {
    pub seconds: i32,
}

pub(crate) enum Zone {
    Fixed(i32),
    Named(&'static str, &'static [u8]),
    /// The session's zone with the rules its host supplied.
    Rules(String, Vec<u8>),
}

/// Checks a zone in the slice's encoding: a count, that many rows of an instant and an offset
/// in increasing order, abbreviation bytes, and an optional rule for later years.
pub(crate) fn check_rules(data: &[u8]) -> Result<(), String> {
    let n = usize::from(u16::from_le_bytes(
        data.get(..2).ok_or("no row count")?.try_into().unwrap(),
    ));
    let table = data.get(2..2 + n * ROW).ok_or("rows end early")?;
    if n == 0 {
        return Err("no rows".into());
    }
    let mut previous = i64::MIN;
    for (index, row) in table.chunks_exact(ROW).enumerate() {
        let instant = i64::from_le_bytes(row[..8].try_into().unwrap());
        let offset = i32::from_le_bytes(row[8..12].try_into().unwrap());
        if index > 0 && instant <= previous || offset.unsigned_abs() >= 86_400 {
            return Err("rows out of order or offset beyond a day".into());
        }
        previous = instant;
    }
    let trailing = &data[2 + n * ROW..];
    let skip = 1 + usize::from(*trailing.first().ok_or("no abbreviations")?);
    let footer = trailing.get(skip..).ok_or("abbreviations end early")?;
    if !footer.is_empty() && future(0., footer).is_none() {
        return Err("rule for later years".into());
    }
    Ok(())
}

/// Whether a resolved zone name is one `Zone::parse` accepts.
pub(crate) fn known(value: &str) -> bool {
    fixed(value).is_some()
        || ZONES
            .binary_search_by_key(&value.to_ascii_lowercase().as_str(), |row| row.0)
            .is_ok()
}

pub(crate) fn rules(value: &str) -> Option<Vec<u8>> {
    let key = value.to_ascii_lowercase();
    let index = ZONES
        .binary_search_by_key(&key.as_str(), |row| row.0)
        .ok()?;
    let (_, _, start, len) = ZONES[index];
    Some(DATA[start..start + len].to_vec())
}

impl Zone {
    pub fn parse(cx: &mut Cx<'_>, value: &str) -> Run<Self> {
        cx.pay(value.len())?;
        cx.reserve(value.len())?;
        if let Some(offset) = fixed(value) {
            return Ok(Self::Fixed(offset));
        }
        let key = value.to_ascii_lowercase();
        let index = ZONES
            .binary_search_by_key(&key.as_str(), |row| row.0)
            .map_err(|_| range("timeZone outside the build's slice"))?;
        let (_, name, start, len) = ZONES[index];
        Ok(Self::Named(name, &DATA[start..start + len]))
    }

    pub fn name(&self) -> String {
        match self {
            Self::Named(name, _) => (*name).into(),
            Self::Rules(name, _) => name.clone(),
            Self::Fixed(offset) => display(*offset, true),
        }
    }

    pub fn at(&self, cx: &mut Cx<'_>, timestamp: f64) -> Run<Offset> {
        const SECOND: i64 = 1_000;
        let data: &[u8] = match self {
            Self::Fixed(seconds) => return Ok(Offset { seconds: *seconds }),
            Self::Named(_, data) => data,
            Self::Rules(_, data) => data,
        };
        let n = u16::from_le_bytes(data[..2].try_into().unwrap()) as usize;
        let table = &data[2..2 + n * ROW];
        let input = (timestamp as i64).div_euclid(SECOND);
        let instant = |at| i64::from_le_bytes(table[at..at + 8].try_into().unwrap());
        let last = (n - 1) * ROW;
        if input > instant(last) {
            let trailing = &data[2 + n * ROW..];
            let footer = &trailing[1 + trailing[0] as usize..];
            if !footer.is_empty() {
                cx.pay(footer.len())?;
                let seconds =
                    future(timestamp, footer).ok_or_else(|| range("timeZone future rule"))?;
                return Ok(Offset { seconds });
            }
        }
        let (mut lo, mut hi) = (0, n);
        while lo + 1 < hi {
            cx.pay(1)?;
            let m = lo + (hi - lo) / 2;
            if instant(m * ROW) > input {
                hi = m;
            } else {
                lo = m;
            }
        }
        let at = lo * ROW + 8;
        let seconds = i32::from_le_bytes(table[at..at + 4].try_into().unwrap());
        Ok(Offset { seconds })
    }
}

fn two(bytes: &[u8]) -> Option<i32> {
    let [a, b] = *bytes else { return None };
    (a.is_ascii_digit() && b.is_ascii_digit()).then(|| i32::from((a - b'0') * 10 + b - b'0'))
}

fn fixed(input: &str) -> Option<i32> {
    let (sign, rest) = input.as_bytes().split_first()?;
    let sign = match sign {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let hour = two(rest.get(..2)?)?;
    let min = match rest.get(2..)? {
        [] => 0,
        [b':', a, b] => two(&[*a, *b])?,
        [a, b] => two(&[*a, *b])?,
        _ => return None,
    };
    (hour < 24 && min < 60).then_some(sign * (hour * 3600 + min * 60))
}

pub(crate) fn display(offset: i32, long: bool) -> String {
    let sign = if offset < 0 { '-' } else { '+' };
    let offset = offset.unsigned_abs();
    let (h, m, s) = (offset / 3600, offset / 60 % 60, offset % 60);
    let mut out = if long {
        format!("{sign}{h:02}")
    } else {
        format!("{sign}{h}")
    };
    if long || m != 0 || s != 0 {
        out.push_str(&format!(":{m:02}"));
    }
    if s != 0 {
        out.push_str(&format!(":{s:02}"));
    }
    out
}

struct Rule<'a>(&'a [u8]);

impl Rule<'_> {
    fn eat(&mut self, byte: u8) -> bool {
        if self.0.first() == Some(&byte) {
            self.0 = &self.0[1..];
            true
        } else {
            false
        }
    }

    fn number(&mut self) -> Option<i32> {
        let count = self.0.iter().take_while(|b| b.is_ascii_digit()).count();
        let number = std::str::from_utf8(&self.0[..count]).ok()?.parse().ok()?;
        self.0 = &self.0[count..];
        Some(number)
    }

    fn offset(&mut self) -> Option<i32> {
        let sign = if self.eat(b'-') {
            -1
        } else {
            self.eat(b'+');
            1
        };
        let h = self.number()?;
        let m = if self.eat(b':') { self.number()? } else { 0 };
        let s = if self.eat(b':') { self.number()? } else { 0 };
        Some(sign * (h * 3600 + m * 60 + s))
    }

    fn abbreviation(&mut self) -> Option<()> {
        let n = if self.eat(b'<') {
            self.0.iter().position(|&b| b == b'>')? + 1
        } else {
            let n = self
                .0
                .iter()
                .take_while(|b| b.is_ascii_alphabetic())
                .count();
            if n < 3 {
                return None;
            }
            n
        };
        self.0 = &self.0[n..];
        Some(())
    }

    fn change(&mut self, year: f64, previous: i32) -> Option<f64> {
        if !self.eat(b',') || !self.eat(b'M') {
            return None;
        }
        let month = self.number()? - 1;
        if !self.eat(b'.') {
            return None;
        }
        let week = self.number()?;
        if !self.eat(b'.') {
            return None;
        }
        let day = self.number()?;
        let t = if self.eat(b'/') {
            self.offset()?
        } else {
            2 * 3600
        };
        let first = compose_date([year, f64::from(month), 1., 0., 0., 0., 0.]);
        let first_day = (first as i64 / 86_400_000 + 4).rem_euclid(7) as i32;
        let mut month_day = 1 + (day - first_day).rem_euclid(7) + (week - 1) * 7;
        let date = |d| compose_date([year, f64::from(month), f64::from(d), 0., 0., 0., 0.]);
        let next = compose_date([year, f64::from(month + 1), 1., 0., 0., 0., 0.]);
        if date(month_day) >= next {
            month_day -= 7;
        }
        Some(date(month_day) + f64::from(t - previous) * 1000.)
    }
}

fn future(timestamp: f64, rule: &[u8]) -> Option<i32> {
    let mut rule = Rule(rule);
    rule.abbreviation()?;
    let standard = -rule.offset()?;
    if rule.0.is_empty() {
        return Some(standard);
    }
    rule.abbreviation()?;
    let daylight = if rule.0.first() == Some(&b',') {
        standard + 3600
    } else {
        -rule.offset()?
    };
    let year = date_parts(timestamp)?.fields[0] as f64;
    let start = rule.change(year, standard)?;
    let end = rule.change(year, daylight)?;
    let active = if start < end {
        (start..end).contains(&timestamp)
    } else {
        timestamp >= start || timestamp < end
    };
    rule.0
        .is_empty()
        .then_some(if active { daylight } else { standard })
}
