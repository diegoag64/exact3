//! Gregorian dates on the UTC time scale. The realm supplies clock and zone decisions.
const DAY: i64 = 86_400_000;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParsedDate {
    pub millis: f64,
    pub local_time: bool,
}

#[derive(Clone, Copy)]
pub struct DateParts {
    pub fields: [i64; 7],
    pub weekday: usize,
}

#[derive(Clone, Copy)]
pub enum DateFormat {
    Iso,
    Utc,
    Local,
    Date,
    Time,
}

pub fn clip_date(time: f64) -> f64 {
    if time.abs() <= 8.64e15 {
        time.trunc() + 0.
    } else {
        f64::NAN
    }
}

pub fn full_year(year: f64) -> f64 {
    let year = year.trunc();
    if (0. ..=99.).contains(&year) {
        year + 1900.
    } else {
        year
    }
}

fn first_day(year: i64, month: i64) -> i64 {
    // March is the first month in each Gregorian era.
    let year = year - i64::from(month < 2);
    let era = year.div_euclid(400);
    let year = year.rem_euclid(400);
    let month = if month < 2 { month + 10 } else { month - 2 };
    era * 146_097 + year * 365 + year / 4 - year / 100 + (153 * month + 2) / 5 - 719_468
}

fn month_days(year: i64, month: i64) -> i64 {
    let next = if month == 11 {
        first_day(year + 1, 0)
    } else {
        first_day(year, month + 1)
    };
    next - first_day(year, month)
}

/// MakeDate of MakeDay and MakeTime. The year only has to be one whose
/// first day is exact; the day offset applies before the caller's TimeClip
/// decides the range, so `Date.UTC(275761, 0, -365)` is a valid time.
pub fn compose_date(fields: [f64; 7]) -> f64 {
    if fields.iter().any(|n| !n.is_finite()) {
        return f64::NAN;
    }
    let [year, month, day, hour, minute, second, millisecond] = fields.map(f64::trunc);
    let year = year + (month / 12.).floor();
    if !(-1e6..=1e6).contains(&year) {
        return f64::NAN;
    }
    let month = month.rem_euclid(12.) as i64;
    let day = (first_day(year as i64, month) as f64 + day) - 1.;
    let time = hour * 3_600_000. + minute * 60_000. + second * 1_000. + millisecond;
    day * DAY as f64 + time
}

pub fn date_parts(time: f64) -> Option<DateParts> {
    if !time.is_finite() || time.abs() > 8.64e15 {
        return None;
    }
    local_date_parts(time)
}

/// Decomposes a local time: a clipped instant shifted by an offset of less than a day, which
/// can lie up to a day beyond the time value's limits.
pub fn local_date_parts(time: f64) -> Option<DateParts> {
    if !time.is_finite() || time.abs() >= 8.64e15 + 8.64e7 {
        return None;
    }
    let millis = time as i64;
    let days = millis.div_euclid(DAY);
    let days_in_eras = days + 719_468;
    let era = days_in_eras.div_euclid(146_097);
    let day = days_in_eras.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 2 } else { month - 10 };
    let year = era * 400 + year + i64::from(month < 2);
    let within = millis.rem_euclid(DAY);
    Some(DateParts {
        fields: [
            year,
            month,
            day,
            within / 3_600_000,
            within / 60_000 % 60,
            within / 1000 % 60,
            within % 1000,
        ],
        weekday: (days + 4).rem_euclid(7) as usize,
    })
}

pub fn format_date(time: f64, format: DateFormat) -> Option<String> {
    let DateParts {
        fields: [year, month, day, hour, minute, second, ms],
        weekday,
    } = date_parts(time)?;
    let week = WEEKDAYS[weekday];
    let month_name = MONTHS[month as usize];
    let clock = || format!("{hour:02}:{minute:02}:{second:02}");
    let year_text = || {
        if year < 0 {
            format!("-{:04}", -year)
        } else {
            format!("{year:04}")
        }
    };
    Some(match format {
        DateFormat::Iso => {
            let month = month + 1;
            let year = if (0..=9999).contains(&year) {
                format!("{year:04}")
            } else if year < 0 {
                format!("-{:06}", -year)
            } else {
                format!("+{year:06}")
            };
            format!("{year}-{month:02}-{day:02}T{}.{ms:03}Z", clock())
        }
        DateFormat::Utc => format!(
            "{week}, {day:02} {month_name} {} {} GMT",
            year_text(),
            clock()
        ),
        DateFormat::Date => format!("{week} {month_name} {day:02} {}", year_text()),
        DateFormat::Time => format!("{} GMT+0000 (UTC)", clock()),
        DateFormat::Local => format!(
            "{week} {month_name} {day:02} {} {} GMT+0000 (UTC)",
            year_text(),
            clock()
        ),
    })
}

struct Input<'a>(&'a [u8]);
impl Input<'_> {
    fn take(&mut self, byte: u8) -> bool {
        if let Some(rest) = self.0.strip_prefix(&[byte]) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn digits(&mut self, width: usize) -> Option<i64> {
        let (head, tail) = self.0.split_at_checked(width)?;
        let mut n = 0;
        for &byte in head {
            if !byte.is_ascii_digit() {
                return None;
            }
            n = 10 * n + i64::from(byte - b'0');
        }
        self.0 = tail;
        Some(n)
    }

    fn time(&mut self) -> Option<(i64, i64, i64, i64)> {
        let hour = self.digits(2)?;
        self.take(b':').then_some(())?;
        let minute = self.digits(2)?;
        let with_seconds = self.take(b':');
        let seconds = if with_seconds { self.digits(2)? } else { 0 };
        let millis = if with_seconds && self.take(b'.') {
            self.digits(3)?
        } else {
            0
        };
        (hour <= 24
            && minute <= 59
            && seconds <= 59
            && (hour < 24 || minute == 0 && seconds == 0 && millis == 0))
            .then_some((hour, minute, seconds, millis))
    }

    fn offset(&mut self) -> Option<i64> {
        if self.take(b'Z') {
            return Some(0);
        }
        let negative = self.take(b'-');
        if !negative && !self.take(b'+') {
            return None;
        }
        let hour = self.digits(2)?;
        self.take(b':').then_some(())?;
        let minute = self.digits(2)?;
        if hour >= 24 || minute >= 60 {
            return None;
        }
        let offset = hour * 3_600_000 + minute * 60_000;
        Some(if negative { -offset } else { offset })
    }
}

fn iso_date(bytes: &[u8]) -> Option<ParsedDate> {
    let mut input = Input(bytes);
    let negative = input.take(b'-');
    let signed = negative || input.take(b'+');
    let year = input.digits(if signed { 6 } else { 4 })?;
    if negative && year == 0 {
        return None;
    }
    let year = if negative { -year } else { year };
    let month = if input.take(b'-') {
        input.digits(2)?
    } else {
        1
    };
    let day = if input.take(b'-') {
        input.digits(2)?
    } else {
        1
    };
    // A day the month does not have is not a date of the format.
    if !(1..=12).contains(&month) || day < 1 || day > month_days(year, month - 1) {
        return None;
    }
    let with_time = input.take(b'T');
    let (hour, minute, second, millis) = if with_time {
        input.time()?
    } else {
        (0, 0, 0, 0)
    };
    let local = with_time && input.0.is_empty();
    let offset = if with_time && !local {
        input.offset()?
    } else {
        0
    };
    if !input.0.is_empty() {
        return None;
    }
    let millis =
        compose_date([year, month - 1, day, hour, minute, second, millis].map(|n| n as f64))
            - offset as f64;
    Some(ParsedDate {
        millis: clip_date(millis),
        local_time: local,
    })
}

fn named_date(bytes: &[u8]) -> Option<ParsedDate> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut fields = text.split(' ');
    let weekday = fields.next()?;
    let first = fields.next()?;
    let second = fields.next()?;
    let is_utc = weekday.ends_with(',');
    let weekday = weekday.strip_suffix(',').unwrap_or(weekday);
    if !WEEKDAYS.contains(&weekday) {
        return None;
    }
    let (month, day) = if is_utc {
        (second, first)
    } else {
        (first, second)
    };
    let month = MONTHS.iter().position(|&m| m == month)?;
    let day = day.parse::<i64>().ok()?;
    let year = fields.next()?.parse::<i64>().ok()?;
    let mut clock = Input(fields.next()?.as_bytes());
    let (hour, minute, second, ms) = clock.time()?;
    if !clock.0.is_empty() || day < 1 || day > month_days(year, month as i64) {
        return None;
    }
    let zone = fields.next()?;
    if is_utc && (zone != "GMT" || fields.next().is_some())
        || !is_utc
            && (zone != "GMT+0000" || fields.next() != Some("(UTC)") || fields.next().is_some())
    {
        return None;
    }
    let millis =
        compose_date([year, month as i64, day, hour, minute, second, ms].map(|n| n as f64));
    Some(ParsedDate {
        millis: clip_date(millis),
        local_time: false,
    })
}

pub fn parse_date(bytes: &[u8]) -> Option<ParsedDate> {
    iso_date(bytes).or_else(|| named_date(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_date_strings_are_checked_before_calendar_conversion() {
        let valid = b"1969-12-31T23:59:59.999Z";
        assert_eq!(
            parse_date(valid),
            Some(ParsedDate {
                millis: -1.,
                local_time: false
            })
        );
        let mut seed = *valid;
        seed[14..16].copy_from_slice(b"60");
        assert_eq!(parse_date(&seed), None);
        for (string, expected) in [
            ("+275760-09-13T00:00:00.000Z", 8.64e15),
            ("-271821-04-20T00:00:00.000Z", -8.64e15),
            ("2000-02-29T24:00:00.000+02:30", 951_859_800_000.),
        ] {
            assert_eq!(parse_date(string.as_bytes()).unwrap().millis, expected);
            let parts = date_parts(expected).unwrap();
            assert_eq!(compose_date(parts.fields.map(|n| n as f64)), expected);
        }
        assert_eq!(parse_date(b"-000000-01-01"), None);
        // A day the month does not have reads as no date; a leap day and a
        // month's last day read.
        for string in [
            "2021-02-29",
            "1900-02-29",
            "2021-04-31",
            "Mon Feb 29 2021 00:00:00 GMT+0000 (UTC)",
        ] {
            assert_eq!(parse_date(string.as_bytes()), None, "{string}");
        }
        assert_eq!(parse_date(b"2000-02-29").unwrap().millis, 951_782_400_000.);
        assert_eq!(
            parse_date(b"2021-12-31T23:59:59.999Z").unwrap().millis,
            1_640_995_199_999.
        );
        // The day offset applies before the range is decided.
        let utc = |year, day| clip_date(compose_date([year, 0., day, 0., 0., 0., 0.]));
        assert_eq!(utc(275_761., -365.), 8_639_977_881_600_000.);
        assert_eq!(utc(275_761., -365.), utc(275_760., 1.));
        assert!(utc(275_761., 1.).is_nan());
        assert!(utc(1e6 + 1., -1e9).is_nan());
        for format in [DateFormat::Utc, DateFormat::Local] {
            let text = format_date(-1000., format).unwrap();
            assert_eq!(parse_date(text.as_bytes()).unwrap().millis, -1000.);
        }
    }
}
