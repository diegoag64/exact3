//! Validation of each class's private state read from an image: every slot an operation reads
//! is present with its type and range, so a restored instance works or the image is refused.
use crate::{collator, date, date_pattern, list, locale, number, plural, relative, segmenter};
use crate::{tag::Tag, zone, Internationalisation, V};
use exact_js_vm::IntlState;

type Check = Result<(), String>;

struct Reader<'a> {
    state: &'a mut dyn IntlState,
    record: V,
}

impl Reader<'_> {
    fn value(&mut self, key: &str) -> Result<V, String> {
        self.state
            .field(self.record, key)
            .ok_or_else(|| format!("{key} missing"))
    }

    fn text(&mut self, key: &str) -> Result<String, String> {
        let value = self.value(key)?;
        self.state
            .text(value)
            .ok_or_else(|| format!("{key} is not a string"))
    }

    fn one_of(&mut self, key: &str, allowed: &[&str]) -> Check {
        let text = self.text(key)?;
        allowed
            .contains(&text.as_str())
            .then_some(())
            .ok_or_else(|| format!("{key} out of range"))
    }

    fn boolean(&mut self, key: &str) -> Check {
        self.value(key)?
            .as_bool()
            .map(|_| ())
            .ok_or_else(|| format!("{key} is not a boolean"))
    }

    fn integer(&mut self, key: &str, low: i32, high: i32) -> Result<Option<i32>, String> {
        let Some(value) = self.state.field(self.record, key) else {
            return Ok(None);
        };
        let n = value
            .as_number()
            .filter(|n| n.fract() == 0. && (f64::from(low)..=f64::from(high)).contains(n))
            .ok_or_else(|| format!("{key} out of range"))?;
        Ok(Some(n as i32))
    }

    fn locale(&mut self, provider: &Internationalisation) -> Check {
        let text = self.text("locale")?;
        provider
            .data(&text)
            .map(|_| ())
            .map_err(|_| "locale outside the slice".into())
    }

    fn digits(&mut self) -> Check {
        self.integer("minimumIntegerDigits", 1, 21)?
            .ok_or("minimumIntegerDigits missing")?;
        let pair = |r: &mut Self, min: &str, max: &str, low, high| match (
            r.integer(min, low, high)?,
            r.integer(max, low, high)?,
        ) {
            (Some(a), Some(b)) if a <= b => Ok(true),
            (None, None) => Ok(false),
            _ => Err(format!("{min} and {max}")),
        };
        let fraction = pair(
            self,
            "minimumFractionDigits",
            "maximumFractionDigits",
            0,
            100,
        )?;
        let significant = pair(
            self,
            "minimumSignificantDigits",
            "maximumSignificantDigits",
            1,
            21,
        )?;
        if !fraction && !significant {
            return Err("no digit options".into());
        }
        let increment = self
            .integer("roundingIncrement", 1, 5000)?
            .ok_or("roundingIncrement missing")?;
        if !crate::digits::INCREMENTS.contains(&(increment as u32)) || increment != 1 && !fraction {
            return Err("roundingIncrement out of range".into());
        }
        self.one_of("roundingMode", crate::digits::MODES)?;
        self.one_of(
            "roundingPriority",
            &["auto", "morePrecision", "lessPrecision"],
        )?;
        self.one_of("trailingZeroDisplay", &["auto", "stripIfInteger"])
    }
}

fn number_format(provider: &Internationalisation, r: &mut Reader<'_>) -> Check {
    r.locale(provider)?;
    r.one_of("numberingSystem", &["latn"])?;
    r.one_of("style", &["decimal", "percent", "currency", "unit"])?;
    if r.text("style")? == "currency" {
        let currency = r.text("currency")?;
        if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err("currency out of range".into());
        }
        r.one_of(
            "currencyDisplay",
            &["symbol", "narrowSymbol", "code", "name"],
        )?;
        r.one_of("currencySign", &["standard", "accounting"])?;
    }
    if r.text("style")? == "unit" {
        let unit = r.text("unit")?;
        let known = |u: &str| number::SANCTIONED.contains(&u);
        let valid = unit
            .split_once("-per-")
            .map_or_else(|| known(&unit), |(a, b)| known(a) && known(b));
        if !valid {
            return Err("unit out of range".into());
        }
        r.one_of("unitDisplay", &["short", "narrow", "long"])?;
    }
    r.digits()?;
    let grouping = r.value("useGrouping")?;
    if grouping.as_bool() != Some(false) {
        r.one_of("useGrouping", &["always", "auto", "min2"])?;
    }
    r.one_of(
        "notation",
        &["standard", "scientific", "engineering", "compact"],
    )?;
    if r.text("notation")? == "compact" {
        r.one_of("compactDisplay", &["short", "long"])?;
    }
    r.one_of(
        "signDisplay",
        &["auto", "never", "always", "exceptZero", "negative"],
    )
}

fn date_format(provider: &Internationalisation, r: &mut Reader<'_>) -> Check {
    let options = r.value("options")?;
    let pattern = r.text("pattern")?;
    let mut o = Reader {
        state: &mut *r.state,
        record: options,
    };
    o.locale(provider)?;
    o.one_of("calendar", &["gregory"])?;
    o.one_of("numberingSystem", &["latn"])?;
    let zone = o.text("timeZone")?;
    match r.state.field(r.record, "zoneRules") {
        Some(rules) => {
            let text = r.state.text(rules).ok_or("zoneRules is not a string")?;
            let data = date::unhex(&text).ok_or("zoneRules is not hex")?;
            zone::check_rules(&data)?;
        }
        None if !zone::known(&zone) => return Err("timeZone outside the slice".into()),
        None => {}
    }
    let mut renderable = true;
    date_pattern::tokens(&pattern, |token, _| {
        if let Some((c, n)) = token {
            renderable &= date_pattern::field(c).is_some()
                && "EecGyMLdhkKHmsSaBbOzv".contains(c)
                && (c != 'S' || (1..=3).contains(&n));
        }
        Ok(())
    })
    .map_err(|_| "pattern".to_string())?;
    renderable
        .then_some(())
        .ok_or_else(|| "pattern field".into())
}

fn segments(r: &mut Reader<'_>) -> Check {
    let input = r.value("input")?;
    let length = r.state.units(input).ok_or("input is not a string")?;
    let offsets = r.value("offsets")?;
    let offsets = r.state.elements(offsets).ok_or("offsets")?;
    let mut previous = 0.;
    for (index, offset) in offsets.iter().enumerate() {
        let offset = offset.as_number().ok_or("offset")?;
        if offset.fract() != 0. || offset < previous || (index == 0) != (offset == 0.) {
            return Err("offsets out of order".into());
        }
        previous = offset;
    }
    (previous == length as f64)
        .then_some(())
        .ok_or_else(|| "offsets do not end the input".into())
}

impl Internationalisation {
    pub(crate) fn validate_state(&self, state: &mut dyn IntlState, class: u16, value: V) -> Check {
        if class == locale::ID {
            let text = state.text(value).ok_or("Locale state is not a string")?;
            return Tag::check(&text)
                .filter(|tag| tag.full() == text)
                .map(|_| ())
                .ok_or_else(|| "Locale state is not a canonical tag".into());
        }
        let r = &mut Reader {
            state,
            record: value,
        };
        match class {
            date::ID => date_format(self, r),
            number::ID => number_format(self, r),
            plural::ID => {
                r.locale(self)?;
                r.one_of("type", &["cardinal", "ordinal"])?;
                r.digits()
            }
            relative::ID => {
                r.locale(self)?;
                r.one_of("style", &["long", "short", "narrow"])?;
                r.one_of("numeric", &["always", "auto"])?;
                r.one_of("numberingSystem", &["latn"])
            }
            collator::ID => {
                r.locale(self)?;
                r.one_of("usage", &["sort", "search"])?;
                r.one_of("sensitivity", &["base", "accent", "case", "variant"])?;
                r.boolean("ignorePunctuation")?;
                r.boolean("numeric")?;
                r.one_of("caseFirst", &["upper", "lower", "false"])
            }
            list::ID => {
                r.locale(self)?;
                r.one_of("type", &["conjunction", "disjunction", "unit"])?;
                r.one_of("style", &["long", "short", "narrow"])
            }
            segmenter::ID => {
                r.locale(self)?;
                r.one_of("granularity", &["grapheme"])
            }
            segmenter::SEGMENTS => segments(r),
            segmenter::ITERATOR => {
                r.integer("next", 0, i32::MAX)?.ok_or("next missing")?;
                let contents = r.value("contents")?;
                segments(&mut Reader {
                    state: &mut *r.state,
                    record: contents,
                })
            }
            _ => Err(format!("unknown class {class}")),
        }
    }
}
