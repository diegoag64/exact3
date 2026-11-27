use super::{range, type_error, BigIntMeter, BuiltinResult};
use std::cmp::Ordering;

#[derive(Clone, Default)]
pub(super) struct Integer {
    pub negative: bool,
    pub words: Vec<u32>,
}

impl Integer {
    pub fn new(negative: bool, mut words: Vec<u32>) -> Self {
        while words.last() == Some(&0) {
            words.pop();
        }
        Self {
            negative: negative && !words.is_empty(),
            words,
        }
    }

    pub fn scalar(value: u64) -> Self {
        Self::new(false, vec![value as u32, (value >> 32) as u32])
    }

    pub fn decode(bytes: &[u8], meter: &mut BigIntMeter<'_>) -> BuiltinResult<Self> {
        let (chunks, rest) = bytes.as_chunks::<4>();
        let (sign, words) = chunks.split_first().ok_or_else(type_error)?;
        let sign = u32::from_le_bytes(*sign);
        if !rest.is_empty()
            || sign > 1
            || words.last() == Some(&[0; 4])
            || words.is_empty() && sign != 0
        {
            return Err(type_error());
        }
        meter(words.len() as u64)?;
        Ok(Self {
            negative: sign == 1,
            words: words.iter().map(|w| u32::from_le_bytes(*w)).collect(),
        })
    }

    pub fn encode(self) -> Vec<u8> {
        let mut result = Vec::with_capacity(4 + 4 * self.words.len());
        result.extend(u32::from(self.negative).to_le_bytes());
        for word in self.words {
            result.extend(word.to_le_bytes());
        }
        result
    }

    pub fn parse(text: &[u8], meter: &mut BigIntMeter<'_>) -> BuiltinResult<Option<Self>> {
        meter(text.len() as u64)?;
        let Ok(text) = std::str::from_utf8(text) else {
            return Ok(None);
        };
        let text = text.trim_matches(|c: char| {
            matches!(c, '\u{0009}'..='\u{000d}' | '\u{0020}' | '\u{00a0}' | '\u{1680}'
                | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}'
                | '\u{205f}' | '\u{3000}' | '\u{feff}')
        });
        if text.is_empty() {
            return Ok(Some(Self::default()));
        }
        let (negative, radix, digits) = match text.as_bytes() {
            [b'-', tail @ ..] => (true, 10, tail),
            [b'+', tail @ ..] => (false, 10, tail),
            [b'0', b'x' | b'X', tail @ ..] => (false, 16, tail),
            [b'0', b'o' | b'O', tail @ ..] => (false, 8, tail),
            [b'0', b'b' | b'B', tail @ ..] => (false, 2, tail),
            digits => (false, 10, digits),
        };
        if digits.is_empty() {
            return Ok(None);
        }
        let mut words = Vec::<u32>::new();
        for &digit in digits {
            let Some(digit) = char::from(digit).to_digit(radix) else {
                return Ok(None);
            };
            meter(words.len() as u64 + 1)?;
            let mut carry = u64::from(digit);
            for word in &mut words {
                let product = u64::from(*word) * u64::from(radix) + carry;
                *word = product as u32;
                carry = product >> 32;
            }
            if carry != 0 {
                words.push(carry as u32);
            }
        }
        Ok(Some(Self::new(negative, words)))
    }

    pub fn format(mut self, radix: u32, meter: &mut BigIntMeter<'_>) -> BuiltinResult<Vec<u8>> {
        const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        if !(2..=36).contains(&radix) {
            return Err(range());
        }
        if self.words.is_empty() {
            return Ok(vec![b'0']);
        }
        let mut out = Vec::new();
        while !self.words.is_empty() {
            meter(self.words.len() as u64 + 1)?;
            let digit = divide_small(&mut self.words, radix);
            out.push(DIGITS[digit as usize]);
        }
        if self.negative {
            out.push(b'-');
        }
        meter(out.len() as u64)?;
        out.reverse();
        Ok(out)
    }

    pub fn unsigned_cmp(a: &[u32], b: &[u32]) -> Ordering {
        a.len()
            .cmp(&b.len())
            .then_with(|| a.iter().rev().cmp(b.iter().rev()))
    }

    pub fn add(
        mut self,
        mut other: Self,
        subtract: bool,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Self> {
        meter((self.words.len() + other.words.len()) as u64)?;
        other.negative ^= subtract;
        if self.negative == other.negative {
            if self.words.len() < other.words.len() {
                std::mem::swap(&mut self, &mut other);
            }
            let mut carry = 0;
            for (i, word) in self.words.iter_mut().enumerate() {
                let addend = other.words.get(i).copied().unwrap_or(0);
                let sum = u64::from(*word) + u64::from(addend) + carry;
                *word = sum as u32;
                carry = sum >> 32;
            }
            self.words.extend((carry != 0).then_some(carry as u32));
        } else {
            if Self::unsigned_cmp(&self.words, &other.words).is_lt() {
                std::mem::swap(&mut self, &mut other);
            }
            subtract_words(&mut self.words, &other.words);
        }
        Ok(Self::new(self.negative, self.words))
    }

    pub fn multiply(
        &self,
        other: &Self,
        maximum: usize,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Self> {
        let (n, m) = (self.words.len(), other.words.len());
        if n == 0 || m == 0 {
            return Ok(Self::default());
        }
        let extent = n
            .checked_add(m)
            .filter(|&n| n <= maximum)
            .ok_or_else(range)?;
        meter(
            (n as u64)
                .saturating_mul(m as u64)
                .saturating_add(extent as u64),
        )?;
        let mut words = vec![0; extent];
        for (i, &left) in self.words.iter().enumerate() {
            let mut carry = 0;
            for (j, &right) in other.words.iter().enumerate() {
                let result = u64::from(left) * u64::from(right) + u64::from(words[i + j]) + carry;
                words[i + j] = result as u32;
                carry = result >> 32;
            }
            words[i + m] = carry as u32;
        }
        Ok(Self::new(self.negative != other.negative, words))
    }

    pub fn divide(
        mut self,
        other: Self,
        remainder: bool,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Self> {
        if other.words.is_empty() {
            return Err(range());
        }
        let negative = if remainder {
            self.negative
        } else {
            self.negative != other.negative
        };
        meter((self.words.len() + other.words.len()) as u64)?;
        if Self::unsigned_cmp(&self.words, &other.words).is_lt() {
            return Ok(if remainder { self } else { Self::default() });
        }
        if let [divisor] = other.words[..] {
            let rest = divide_small(&mut self.words, divisor);
            return Ok(Self::new(
                negative,
                if remainder { vec![rest] } else { self.words },
            ));
        }
        let mut rest = Vec::new();
        let mut quotient = vec![0; self.words.len()];
        for index in (0..self.bit_length()).rev() {
            meter((rest.len() + other.words.len() + 1) as u64)?;
            let mut carry = self.bit(index);
            for word in &mut rest {
                let top = *word >> 31;
                *word = (*word << 1) | carry;
                carry = top;
            }
            rest.extend((carry != 0).then_some(carry));
            if !Self::unsigned_cmp(&rest, &other.words).is_lt() {
                subtract_words(&mut rest, &other.words);
                quotient[index / 32] |= 1 << (index % 32);
            }
        }
        Ok(Self::new(negative, if remainder { rest } else { quotient }))
    }

    pub fn power(
        mut self,
        exponent: &Self,
        maximum: usize,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Self> {
        if exponent.negative {
            return Err(range());
        }
        if exponent.words.is_empty() {
            return Ok(Self::scalar(1));
        }
        if self.words.is_empty() || self.words == [1] {
            self.negative &= exponent.bit(0) == 1;
            return Ok(self);
        }
        let power = exponent.magnitude_u64().ok_or_else(range)?;
        if power >= (maximum as u64).saturating_mul(32) {
            return Err(range());
        }
        let mut power = power;
        let mut result = Self::scalar(1);
        while power != 0 {
            if power & 1 != 0 {
                result = result.multiply(&self, maximum, meter)?;
            }
            power >>= 1;
            if power != 0 {
                self = self.multiply(&self, maximum, meter)?;
            }
        }
        Ok(result)
    }
}

fn subtract_words(left: &mut Vec<u32>, right: &[u32]) {
    let mut borrow = false;
    for (i, word) in left.iter_mut().enumerate() {
        let (value, underflow) = word.overflowing_sub(right.get(i).copied().unwrap_or(0));
        let (value, carried) = value.overflowing_sub(u32::from(borrow));
        *word = value;
        borrow = underflow || carried;
    }
    while left.last() == Some(&0) {
        left.pop();
    }
}

fn divide_small(words: &mut Vec<u32>, divisor: u32) -> u32 {
    let mut remainder = 0;
    for word in words.iter_mut().rev() {
        let value = (remainder << 32) | u64::from(*word);
        *word = (value / u64::from(divisor)) as u32;
        remainder = value % u64::from(divisor);
    }
    while words.last() == Some(&0) {
        words.pop();
    }
    remainder as u32
}
