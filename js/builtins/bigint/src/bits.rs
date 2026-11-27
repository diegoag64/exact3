use super::arithmetic::Integer;
use super::{range, BigIntMeter, BigIntOp, BuiltinResult};

impl Integer {
    pub fn bit_length(&self) -> usize {
        self.words.last().map_or(0, |word| {
            self.words.len() * 32 - word.leading_zeros() as usize
        })
    }

    pub fn bit(&self, bit: usize) -> u32 {
        (self.words.get(bit / 32).copied().unwrap_or(0) >> (bit % 32)) & 1
    }

    pub fn magnitude_u64(&self) -> Option<u64> {
        match &self.words[..] {
            [] => Some(0),
            [low] => Some(u64::from(*low)),
            [low, high] => Some((u64::from(*high) << 32) | u64::from(*low)),
            _ => None,
        }
    }

    pub fn from_number(number: f64, meter: &mut BigIntMeter<'_>) -> BuiltinResult<Self> {
        if !number.is_finite() || number.fract() != 0. {
            return Err(range());
        }
        if number == 0. {
            return Ok(Self::default());
        }
        let bits = number.abs().to_bits();
        let shift = ((bits >> 52) as i32 & 0x7ff) - 1023 - 52;
        let significand = (bits & ((1 << 52) - 1)) | (1 << 52);
        let mut value = if shift < 0 {
            Self::scalar(significand >> -shift)
        } else {
            Self::scalar(significand).shift(Some(shift as u64), true, 33, meter)?
        };
        value.negative = number < 0.;
        Ok(value)
    }

    pub fn to_number(&self, meter: &mut BigIntMeter<'_>) -> BuiltinResult<f64> {
        let n = self.bit_length();
        if n <= 53 {
            let value = self.magnitude_u64().unwrap() as f64;
            return Ok(if self.negative { -value } else { value });
        }
        if n > 1024 {
            return Ok(if self.negative {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            });
        }
        let shift = n - 53;
        let mut significand = 0_u64;
        for bit in (shift..n).rev() {
            significand = (significand << 1) | u64::from(self.bit(bit));
        }
        meter((shift / 32 + 4) as u64)?;
        let below_midpoint = shift - 1;
        if self.bit(below_midpoint) != 0 {
            let each_word = self.words[..below_midpoint / 32].iter().any(|&w| w != 0);
            let mask = (1_u32 << (below_midpoint % 32)) - 1;
            let low_bits = self.words[below_midpoint / 32] & mask != 0;
            if each_word || low_bits || significand & 1 != 0 {
                significand += 1;
            }
        }
        let number = (significand as f64) * 2_f64.powi(shift as i32);
        Ok(if self.negative { -number } else { number })
    }

    pub fn shift(
        self,
        count: Option<u64>,
        left: bool,
        maximum: usize,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Self> {
        if self.words.is_empty() || count == Some(0) {
            return Ok(self);
        }
        if left {
            let count = count
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(range)?;
            let whole = count / 32;
            let bits = count % 32;
            let need = self
                .words
                .len()
                .checked_add(whole)
                .and_then(|n| n.checked_add(usize::from(bits != 0)))
                .filter(|&n| n <= maximum)
                .ok_or_else(range)?;
            meter(need as u64)?;
            let mut words = vec![0; need];
            let mut carry = 0;
            for (i, &word) in self.words.iter().enumerate() {
                words[whole + i] = (word << bits) | carry;
                carry = if bits == 0 { 0 } else { word >> (32 - bits) };
            }
            if bits != 0 {
                words[need - 1] = carry;
            }
            return Ok(Self::new(self.negative, words));
        }
        let bits = self.bit_length();
        let count = count
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n < bits);
        let Some(count) = count else {
            return Ok(Self::new(self.negative, vec![u32::from(self.negative)]));
        };
        let whole = count / 32;
        let bits = count % 32;
        let need = self.words.len() - whole;
        meter(self.words.len() as u64 + need as u64)?;
        let mut words = Vec::with_capacity(need);
        for i in whole..self.words.len() {
            let next = self.words.get(i + 1).copied().unwrap_or(0);
            words.push((self.words[i] >> bits) | if bits == 0 { 0 } else { next << (32 - bits) });
        }
        if self.negative
            && (self.words[..whole].iter().any(|&w| w != 0)
                || self.words[whole] & ((1 << bits) - 1) != 0)
        {
            let mut carry = true;
            for word in &mut words {
                (*word, carry) = word.overflowing_add(u32::from(carry));
            }
            words.extend(carry.then_some(1));
        }
        Ok(Self::new(self.negative, words))
    }

    fn twos(mut self, words: usize) -> Vec<u32> {
        self.words.resize(words, 0);
        if self.negative {
            complement(&mut self.words);
        }
        self.words
    }

    pub fn bitwise(
        self,
        other: Self,
        op: BigIntOp,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Self> {
        let size = self.words.len().max(other.words.len()) + 1;
        meter((size as u64).saturating_mul(5))?;
        let mut lhs = self.twos(size);
        let rhs = other.twos(size);
        for (word, value) in lhs.iter_mut().zip(rhs) {
            *word = match op {
                BigIntOp::And => *word & value,
                BigIntOp::Or => *word | value,
                _ => *word ^ value,
            };
        }
        let negative = lhs.last().unwrap() >> 31 != 0;
        if negative {
            complement(&mut lhs);
        }
        Ok(Self::new(negative, lhs))
    }

    pub fn truncate(
        self,
        bits: u64,
        signed: bool,
        maximum: usize,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Self> {
        if bits == 0 || self.words.is_empty() {
            return Ok(Self::default());
        }
        let length = self.bit_length() as u64;
        if (!self.negative && !signed && length <= bits) || signed && length < bits {
            return Ok(self);
        }
        let size = usize::try_from(bits.div_ceil(32))
            .ok()
            .filter(|&n| n <= maximum)
            .ok_or_else(range)?;
        meter((size as u64).saturating_mul(3))?;
        let mut words = self.twos(size);
        let high_bit = ((bits - 1) % 32) as u32;
        let mask = u32::MAX >> (31 - high_bit);
        let last = words.len() - 1;
        let negative = signed && words[last] & (1 << high_bit) != 0;
        if negative {
            words[last] |= !mask;
            complement(&mut words);
        } else {
            words[last] &= mask;
        }
        Ok(Self::new(negative, words))
    }
}

fn complement(words: &mut [u32]) {
    let mut carry = true;
    for word in words {
        (*word, carry) = (!*word).overflowing_add(u32::from(carry));
    }
}
