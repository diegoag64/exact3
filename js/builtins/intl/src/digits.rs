use crate::{decimal::Decimal, locale, range, Cx, Run, V};

pub(crate) struct Digits {
    pub integer: i32,
    pub fraction: Option<(i32, i32)>,
    pub significant: Option<(i32, i32)>,
    pub increment: u32,
    pub mode: String,
    pub priority: String,
    pub trailing: String,
}

pub(crate) fn numeric(
    cx: &mut Cx<'_>,
    value: V,
    key: &str,
    low: i32,
    high: i32,
) -> Run<Option<i32>> {
    if value == V::UNDEFINED {
        return Ok(None);
    }
    let number = cx.number(value)?;
    if !(f64::from(low)..=f64::from(high)).contains(&number) {
        return Err(range(key));
    }
    Ok(Some(number.floor() as i32))
}

pub(crate) const INCREMENTS: &[u32] = &[
    1, 2, 5, 10, 20, 25, 50, 100, 200, 250, 500, 1000, 2000, 2500, 5000,
];

pub(crate) const MODES: &[&str] = &[
    "ceil",
    "floor",
    "expand",
    "trunc",
    "halfCeil",
    "halfFloor",
    "halfExpand",
    "halfTrunc",
    "halfEven",
];

impl Digits {
    pub fn read(cx: &mut Cx<'_>, object: V, defaults: (i32, i32), compact: bool) -> Run<Self> {
        let value = locale::option(cx, object, b"minimumIntegerDigits")?;
        let integer = numeric(cx, value, "minimumIntegerDigits", 1, 21)?.unwrap_or(1);
        let min_f = locale::option(cx, object, b"minimumFractionDigits")?;
        let max_f = locale::option(cx, object, b"maximumFractionDigits")?;
        let min_s = locale::option(cx, object, b"minimumSignificantDigits")?;
        let max_s = locale::option(cx, object, b"maximumSignificantDigits")?;
        let inc = locale::option(cx, object, b"roundingIncrement")?;
        let increment = numeric(cx, inc, "roundingIncrement", 1, 5000)?.unwrap_or(1) as u32;
        if !INCREMENTS.contains(&increment) {
            return Err(range("roundingIncrement"));
        }
        let mode = locale::enumeration(cx, object, "roundingMode", MODES)?
            .unwrap_or_else(|| "halfExpand".into());
        let mut priority = locale::enumeration(
            cx,
            object,
            "roundingPriority",
            &["auto", "morePrecision", "lessPrecision"],
        )?
        .unwrap_or_else(|| "auto".into());
        let trailing = locale::enumeration(
            cx,
            object,
            "trailingZeroDisplay",
            &["auto", "stripIfInteger"],
        )?
        .unwrap_or_else(|| "auto".into());
        let has_s = min_s != V::UNDEFINED || max_s != V::UNDEFINED;
        let has_f = min_f != V::UNDEFINED || max_f != V::UNDEFINED;
        let (fraction, significant) = if compact && !has_s && !has_f && priority == "auto" {
            priority = "morePrecision".into();
            (Some((0, 0)), Some((1, 2)))
        } else {
            let significant = if has_s || priority != "auto" {
                let min = numeric(cx, min_s, "minimumSignificantDigits", 1, 21)?.unwrap_or(1);
                let max = numeric(cx, max_s, "maximumSignificantDigits", min, 21)?.unwrap_or(21);
                Some((min, max))
            } else {
                None
            };
            let fraction = if !has_s || priority != "auto" {
                let (min_default, max_default) = if increment != 1 {
                    (defaults.0, defaults.0)
                } else {
                    defaults
                };
                let min = numeric(cx, min_f, "minimumFractionDigits", 0, 100)?;
                let max = numeric(cx, max_f, "maximumFractionDigits", 0, 100)?;
                let min = min.unwrap_or_else(|| max.map_or(min_default, |n| n.min(min_default)));
                let max = max.unwrap_or_else(|| max_default.max(min));
                if min > max {
                    return Err(range("fraction digit order"));
                }
                Some((min, max))
            } else {
                None
            };
            (fraction, significant)
        };
        if increment != 1 {
            if significant.is_some() || priority != "auto" {
                return Err(crate::type_error(
                    "roundingIncrement with significant digits or roundingPriority",
                ));
            }
            if fraction.is_none_or(|(min, max)| min != max) {
                return Err(range("roundingIncrement requires equal fraction digits"));
            }
        }
        Ok(Self {
            integer,
            fraction,
            significant,
            increment,
            mode,
            priority,
            trailing,
        })
    }

    pub fn resolve(
        &self,
        cx: &mut Cx<'_>,
        decimal: &Decimal,
        negative: bool,
    ) -> Run<(Decimal, usize)> {
        // ToRawPrecision's rounding magnitude is that of its rounded result: rounding 0.99999
        // to three significant digits gives 1.00, whose magnitude is -2, not -3.
        let significant = match self.significant {
            Some((min, max)) => {
                let power = decimal.exponent() - max + 1;
                let value = decimal.round(cx, power, 1, &self.mode, negative)?;
                let magnitude = if value.zero_value() {
                    power
                } else {
                    value.exponent() - max + 1
                };
                let minimum = (min - value.exponent() - 1).max(0) as usize;
                Some((value, magnitude, minimum))
            }
            None => None,
        };
        let fraction = match self.fraction {
            Some((min, max)) if significant.is_none() || self.priority != "auto" => {
                let value = decimal.round(cx, -max, self.increment, &self.mode, negative)?;
                Some((value, -max, min as usize))
            }
            _ => None,
        };
        let (value, min) = match (significant, fraction) {
            (Some((s, sm, smin)), Some((f, fm, fmin))) => {
                let fixed_more_precise = if self.priority == "morePrecision" {
                    sm > fm
                } else {
                    sm <= fm
                };
                if fixed_more_precise {
                    (f, fmin)
                } else {
                    (s, smin)
                }
            }
            (Some((s, _, smin)), None) => (s, smin),
            (None, Some((f, _, fmin))) => (f, fmin),
            (None, None) => return Err(range("digit options")),
        };
        let minimum = if self.trailing == "stripIfInteger" && value.fractional_digits() == 0 {
            0
        } else {
            min
        };
        Ok((value, minimum))
    }

    pub fn fields(&self, out: &mut Vec<(&'static [u8], V)>) {
        out.push((b"minimumIntegerDigits", V::int(self.integer)));
        if let Some((min, max)) = self.fraction {
            out.extend([
                (b"minimumFractionDigits".as_slice(), V::int(min)),
                (b"maximumFractionDigits", V::int(max)),
            ]);
        }
        if let Some((min, max)) = self.significant {
            out.extend([
                (b"minimumSignificantDigits".as_slice(), V::int(min)),
                (b"maximumSignificantDigits", V::int(max)),
            ]);
        }
    }

    pub fn rounding_fields(&self, cx: &mut Cx<'_>, out: &mut Vec<(&'static [u8], V)>) -> Run<()> {
        out.push((b"roundingIncrement", V::int(self.increment as i32)));
        for (key, text) in [
            ("roundingMode", &self.mode),
            ("roundingPriority", &self.priority),
            ("trailingZeroDisplay", &self.trailing),
        ] {
            out.push((key.as_bytes(), cx.text(text)?));
        }
        Ok(())
    }

    pub fn from_state(cx: &mut Cx<'_>, state: V) -> Run<Self> {
        let read = |cx: &mut Cx<'_>, key| {
            Ok::<_, exact_js_vm_api::Failure>(cx.get(state, key)?.as_number().map(|x| x as i32))
        };
        let pair = |cx: &mut Cx<'_>, min, max| {
            let a = read(cx, min)?;
            let b = read(cx, max)?;
            Ok::<_, exact_js_vm_api::Failure>(a.zip(b))
        };
        Ok(Self {
            integer: read(cx, b"minimumIntegerDigits")?.unwrap_or(1),
            fraction: pair(cx, b"minimumFractionDigits", b"maximumFractionDigits")?,
            significant: pair(cx, b"minimumSignificantDigits", b"maximumSignificantDigits")?,
            increment: read(cx, b"roundingIncrement")?.unwrap_or(1) as u32,
            mode: crate::read_text(cx, state, b"roundingMode")?,
            priority: crate::read_text(cx, state, b"roundingPriority")?,
            trailing: crate::read_text(cx, state, b"trailingZeroDisplay")?,
        })
    }
}
