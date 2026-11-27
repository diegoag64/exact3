#![forbid(unsafe_code)]

mod arithmetic;
mod bits;
mod views;

pub use views::BigIntTypedArrays;

use arithmetic::Integer;
use exact_js_vm::{BigIntMeter, BigIntOp, BigIntProvider, BuiltinResult};
use exact_js_vm_api::Failure;

pub struct BigInts;

fn type_error() -> Failure {
    Failure::Thrown("TypeError".into())
}

fn range() -> Failure {
    Failure::Thrown("RangeError".into())
}

impl BigIntProvider for BigInts {
    fn parse(&self, text: &[u8], meter: &mut BigIntMeter<'_>) -> BuiltinResult<Option<Vec<u8>>> {
        Ok(Integer::parse(text, meter)?.map(Integer::encode))
    }

    fn format(
        &self,
        value: &[u8],
        radix: u32,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Vec<u8>> {
        Integer::decode(value, meter)?.format(radix, meter)
    }

    fn from_number(&self, number: f64, meter: &mut BigIntMeter<'_>) -> BuiltinResult<Vec<u8>> {
        Ok(Integer::from_number(number, meter)?.encode())
    }

    fn to_number(&self, value: &[u8], meter: &mut BigIntMeter<'_>) -> BuiltinResult<f64> {
        Integer::decode(value, meter)?.to_number(meter)
    }

    fn binary(
        &self,
        op: BigIntOp,
        left: &[u8],
        right: &[u8],
        maximum: usize,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Vec<u8>> {
        let a = Integer::decode(left, meter)?;
        let b = Integer::decode(right, meter)?;
        use BigIntOp::*;
        let value = match op {
            Add | Subtract => a.add(b, matches!(op, Subtract), meter)?,
            Multiply => a.multiply(&b, maximum, meter)?,
            Divide | Remainder => a.divide(b, matches!(op, Remainder), meter)?,
            Power => a.power(&b, maximum, meter)?,
            And | Or | Xor => a.bitwise(b, op, meter)?,
            LeftShift | RightShift => a.shift(
                b.magnitude_u64(),
                matches!(op, LeftShift) != b.negative,
                maximum,
                meter,
            )?,
        };
        Ok(value.encode())
    }

    fn truncate(
        &self,
        bits: u64,
        signed: bool,
        value: &[u8],
        maximum: usize,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Vec<u8>> {
        Ok(Integer::decode(value, meter)?
            .truncate(bits, signed, maximum, meter)?
            .encode())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Binary = fn(&[u8], usize, &mut BigIntMeter<'_>) -> BuiltinResult<Vec<u8>>;

    /// Squaring `n` limbs debits exactly `n² + 4n`, at 8 and 64 limbs.
    fn multiplication_law(square: Binary) -> Result<(), String> {
        for words in [8, 64] {
            let mut value = vec![0; 4];
            value.extend(std::iter::repeat_n(255, words * 4));
            let expected = (words * words + 4 * words) as u64;
            let mut work = 0;
            let start = std::time::Instant::now();
            let result = square(&value, words * 4, &mut |count| {
                work += count;
                Ok(())
            })
            .map_err(|e| format!("{e:?}"))?;
            let elapsed = start.elapsed();
            if result.len() != 4 + words * 8 || work != expected {
                return Err(format!("{words} words: {work} work, expected {expected}"));
            }
            eprintln!("{words} words, {expected} work, {elapsed:?}");
        }
        Ok(())
    }

    #[test]
    fn seeded_limb_multiplication_law() {
        let square: Binary = |value, maximum, meter| {
            BigInts.binary(BigIntOp::Multiply, value, value, maximum, meter)
        };
        assert_eq!(multiplication_law(square), Ok(()));
        // Seed: one more unit per limb of the left operand.
        let seeded: Binary = |value, maximum, meter| {
            meter((value.len() / 4 - 1) as u64)?;
            BigInts.binary(BigIntOp::Multiply, value, value, maximum, meter)
        };
        let refused = multiplication_law(seeded).unwrap_err();
        assert!(refused.starts_with("8 words: 104 work"), "{refused}");
    }
}
