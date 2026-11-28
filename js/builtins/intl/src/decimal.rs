use crate::{Cx, Meter, Run, V};
use exact_js_builtins_core::number_to_string;
use std::cmp::Ordering;

#[derive(Clone)]
pub(crate) enum Magnitude {
    Finite(Decimal),
    Infinity,
    Nan,
}

pub(crate) struct Number {
    pub negative: bool,
    pub magnitude: Magnitude,
}

#[derive(Clone)]
pub(crate) struct Decimal {
    // The decimal point follows this position, including implied zeroes.
    digits: Vec<u8>,
    position: i32,
}

fn space(c: char) -> bool {
    matches!(c, '\x09'..='\x0d' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}'
        | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

impl Number {
    pub fn input(cx: &mut Cx<'_>, value: V) -> Run<Self> {
        let (input, exact_integer) = cx.numeric_input(value)?;
        if let Some(number) = input.as_number() {
            return Self::from_f64(cx, number);
        }
        let text = cx.string(input)?;
        parse(cx, text.trim_matches(space), exact_integer)
    }

    pub fn from_f64(cx: &mut Cx<'_>, number: f64) -> Run<Self> {
        let negative = number.is_sign_negative() && !number.is_nan();
        if !number.is_finite() {
            return Ok(Self {
                negative,
                magnitude: if number.is_nan() {
                    Magnitude::Nan
                } else {
                    Magnitude::Infinity
                },
            });
        }
        let mut value = parse(cx, &number_to_string(number.abs()), false)?;
        value.negative = negative;
        Ok(value)
    }
}

fn parse(cx: &mut Cx<'_>, text: &str, exact_integer: bool) -> Run<Number> {
    cx.pay(1)?;
    cx.reserve(text.len())?;
    let zero = || Magnitude::Finite(Decimal::zero());
    let (negative, unsigned) = if let Some(s) = text.strip_prefix('-') {
        (true, s)
    } else {
        (false, text.strip_prefix('+').unwrap_or(text))
    };
    let magnitude = if unsigned == "Infinity" {
        Magnitude::Infinity
    } else if text.is_empty() {
        zero()
    } else if matches!(
        text.as_bytes(),
        [b'0', b'x' | b'X' | b'o' | b'O' | b'b' | b'B', ..]
    ) {
        match radix(cx, text)? {
            None => Magnitude::Nan,
            Some(Ok(decimal)) => Magnitude::Finite(decimal),
            Some(Err(())) => Magnitude::Infinity,
        }
    } else if let Some(decimal) = Decimal::parse(cx, unsigned)? {
        if !exact_integer
            && (decimal.position > 309
                || decimal.position == 309
                    && text.parse::<f64>().is_ok_and(|value| value.is_infinite()))
        {
            Magnitude::Infinity
        } else if decimal.position < -323 && text.parse::<f64>().is_ok_and(|value| value == 0.) {
            zero()
        } else {
            Magnitude::Finite(decimal)
        }
    } else {
        Magnitude::Nan
    };
    Ok(Number {
        negative: negative && !matches!(magnitude, Magnitude::Nan),
        magnitude,
    })
}

/// A non-decimal string's value: `None` when it is not a number, `Some(Err(()))` when its value
/// rounds to infinity as a Number.
fn radix(cx: &mut Cx<'_>, text: &str) -> Run<Option<Result<Decimal, ()>>> {
    let radix = match text.as_bytes()[1].to_ascii_lowercase() {
        b'x' => 16,
        b'o' => 8,
        _ => 2,
    };
    let mut reversed = vec![0u8];
    if text.len() == 2 {
        return Ok(None);
    }
    let mut infinite = false;
    for byte in text[2..].chars() {
        let Some(digit) = byte.to_digit(radix) else {
            return Ok(None);
        };
        cx.pay(1)?;
        if infinite {
            continue;
        }
        cx.pay(reversed.len())?;
        cx.reserve(2)?;
        let mut carry = digit;
        for d in &mut reversed {
            carry += u32::from(*d) * radix;
            *d = (carry % 10) as u8;
            carry /= 10;
        }
        while carry != 0 {
            reversed.push((carry % 10) as u8);
            carry /= 10;
        }
        // Its value rounds to infinity as a Number, as ToIntlMathematicalValue specifies.
        infinite = reversed.len() > 309;
    }
    if infinite {
        return Ok(Some(Err(())));
    }
    let position = reversed.len() as i32;
    reversed.reverse();
    Ok(Some(Ok(Decimal::normalized(reversed, position))))
}

impl Decimal {
    fn zero() -> Self {
        Self {
            digits: vec![],
            position: 1,
        }
    }

    /// One metered pass over a StrDecimalLiteral without its sign.
    fn parse(cx: &mut Cx<'_>, raw: &str) -> Run<Option<Self>> {
        let bytes = raw.as_bytes();
        let mut meter = Meter::new();
        let mut digits = Vec::with_capacity(bytes.len());
        let (mut int_len, mut point, mut exponent) = (0i64, false, None::<(bool, i64, usize)>);
        let (mut first, mut last) = (None, 0);
        let mut i = 0;
        while i < bytes.len() {
            meter.step(cx, 1)?;
            match (bytes[i], exponent.as_mut()) {
                (b @ b'0'..=b'9', None) => {
                    if b != b'0' {
                        first.get_or_insert(digits.len());
                        last = digits.len();
                    }
                    digits.push(b - b'0');
                    int_len += i64::from(!point);
                }
                (b'.', None) if !point => point = true,
                (b'e' | b'E', None) if !digits.is_empty() => {
                    let negative = bytes.get(i + 1) == Some(&b'-');
                    i += usize::from(matches!(bytes.get(i + 1), Some(b'-' | b'+')));
                    exponent = Some((negative, 0, 0));
                }
                // Saturates far beyond any position the mantissa can bring back into range.
                (b @ b'0'..=b'9', Some((_, value, count))) => {
                    *value = (*value * 10 + i64::from(b - b'0')).min(1 << 40);
                    *count += 1;
                }
                _ => return meter.done(cx).map(|()| None),
            }
            i += 1;
        }
        meter.done(cx)?;
        if digits.is_empty() || exponent.is_some_and(|(_, _, count)| count == 0) {
            return Ok(None);
        }
        let Some(first) = first else {
            return Ok(Some(Self::zero()));
        };
        let magnitude = exponent.map_or(
            0,
            |(negative, value, _)| if negative { -value } else { value },
        );
        // The mantissa's length and the exponent are combined before the position is bounded,
        // so a long mantissa with a long negative exponent keeps its exact value.
        let position = (int_len + magnitude - first as i64).clamp(-(1 << 30), 1 << 30);
        cx.reserve(last + 1 - first)?;
        Ok(Some(Self {
            digits: digits[first..=last].to_vec(),
            position: position as i32,
        }))
    }

    fn normalized(mut digits: Vec<u8>, position: i32) -> Self {
        let Some(first) = digits.iter().position(|&digit| digit != 0) else {
            return Self::zero();
        };
        let last = digits.iter().rposition(|&digit| digit != 0).unwrap();
        digits.truncate(last + 1);
        digits.drain(..first);
        Self {
            digits,
            position: position - first as i32,
        }
    }

    pub fn zero_value(&self) -> bool {
        self.digits.is_empty()
    }

    pub fn exponent(&self) -> i32 {
        self.position - 1
    }

    pub fn scale(&mut self, powers: i32) {
        if !self.zero_value() {
            self.position += powers;
        }
    }

    pub fn fractional_digits(&self) -> usize {
        (self.digits.len() as i32 - self.position).max(0) as usize
    }

    pub fn integer_mod(&self, divisor: u32) -> u32 {
        (0..self.position.max(0) as usize)
            .fold(0, |n, i| (n * 10 + u32::from(self.digit(i))) % divisor)
    }

    pub fn one(&self) -> bool {
        self.position == 1 && self.digits == [1]
    }

    fn digit(&self, index: usize) -> u8 {
        self.digits.get(index).copied().unwrap_or(0)
    }

    pub fn round(
        &self,
        cx: &mut Cx<'_>,
        power: i32,
        increment: u32,
        mode: &str,
        negative: bool,
    ) -> Run<Self> {
        let count = self.position - power;
        let len = count.max(0) as usize;
        cx.reserve(len.saturating_add(8))?;
        let mut meter = Meter::new();
        let mut integer = Vec::with_capacity(len);
        let mut rem = 0u32;
        for i in 0..len {
            meter.step(cx, 1)?;
            let digit = self.digit(i);
            integer.push(digit);
            rem = (rem * 10 + u32::from(digit)) % (increment * 2);
        }
        meter.done(cx)?;
        let odd = rem >= increment;
        let rem = rem % increment;
        let nonzero = self.digits.len() > len;
        if rem == 0 && !nonzero {
            return Ok(self.clone());
        }
        let half = match (rem * 2).cmp(&increment) {
            Ordering::Equal if nonzero => Ordering::Greater,
            Ordering::Less if rem * 2 + 1 == increment && count >= 0 => {
                match self.digit(len).cmp(&5) {
                    Ordering::Equal if self.digits.len() > len + 1 => Ordering::Greater,
                    other => other,
                }
            }
            other => other,
        };
        let up = match mode {
            "ceil" => !negative,
            "floor" => negative,
            "expand" => true,
            "trunc" => false,
            half_mode => match half {
                Ordering::Less => false,
                Ordering::Greater => true,
                Ordering::Equal => match half_mode {
                    "halfCeil" => !negative,
                    "halfFloor" => negative,
                    "halfTrunc" => false,
                    "halfEven" => odd,
                    _ => true,
                },
            },
        };
        let mut carry = if up { increment as i32 } else { 0 } - rem as i32;
        let mut meter = Meter::new();
        for digit in integer.iter_mut().rev() {
            if carry == 0 {
                break;
            }
            meter.step(cx, 1)?;
            let value = i32::from(*digit) + carry;
            *digit = value.rem_euclid(10) as u8;
            carry = value.div_euclid(10);
        }
        let mut leading = 0;
        while carry > 0 {
            integer.insert(0, (carry % 10) as u8);
            carry /= 10;
            leading += 1;
        }
        // Normalising: the first and last nonzero digits, found by metered scans.
        let mut first = None;
        let mut last = 0;
        for (index, &digit) in integer.iter().enumerate() {
            meter.step(cx, 1)?;
            if digit != 0 {
                first.get_or_insert(index);
                last = index;
            }
        }
        meter.done(cx)?;
        let Some(first) = first else {
            return Ok(Self::zero());
        };
        Ok(Self {
            digits: integer[first..=last].to_vec(),
            position: power + len as i32 + leading - first as i32,
        })
    }

    pub fn strings(
        &self,
        cx: &mut Cx<'_>,
        minimum_integer: usize,
        minimum_fraction: usize,
    ) -> Run<(String, String)> {
        let integer_width = self.position.max(0) as usize;
        let integer_len = integer_width.max(minimum_integer);
        let fraction_len = self.fractional_digits().max(minimum_fraction);
        cx.reserve(integer_len.saturating_add(fraction_len))?;
        let mut meter = Meter::new();
        let mut integer = String::with_capacity(integer_len);
        for i in 0..integer_len {
            meter.step(cx, 1)?;
            let digit = (i + integer_width)
                .checked_sub(integer_len)
                .map_or(0, |at| self.digit(at));
            integer.push(char::from(b'0' + digit));
        }
        let mut fraction = String::with_capacity(fraction_len);
        for i in 0..fraction_len {
            meter.step(cx, 1)?;
            let at = self.position + i as i32;
            fraction.push(char::from(
                b'0' + usize::try_from(at).ok().map_or(0, |at| self.digit(at)),
            ));
        }
        meter.done(cx)?;
        Ok((integer, fraction))
    }
}
