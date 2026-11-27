use super::*;

/// Limbs are unsigned 32-bit words, least significant first, read and
/// written in little-endian order. A separate first word holds the sign.
pub type BigIntMeter<'a> = dyn FnMut(u64) -> BuiltinResult<()> + 'a;

#[derive(Clone, Copy)]
pub enum BigIntOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Power,
    And,
    Or,
    Xor,
    LeftShift,
    RightShift,
}

/// The optional archive supplies arithmetic. The realm owns storage,
/// coercion, admission, and fuel, including all work before publication.
pub trait BigIntProvider: Sync {
    fn parse(&self, text: &[u8], meter: &mut BigIntMeter<'_>) -> BuiltinResult<Option<Vec<u8>>>;
    fn format(
        &self,
        value: &[u8],
        radix: u32,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Vec<u8>>;
    fn from_number(&self, number: f64, meter: &mut BigIntMeter<'_>) -> BuiltinResult<Vec<u8>>;
    fn to_number(&self, value: &[u8], meter: &mut BigIntMeter<'_>) -> BuiltinResult<f64>;
    fn binary(
        &self,
        op: BigIntOp,
        left: &[u8],
        right: &[u8],
        max_words: usize,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Vec<u8>>;
    fn truncate(
        &self,
        bits: u64,
        signed: bool,
        value: &[u8],
        max_words: usize,
        meter: &mut BigIntMeter<'_>,
    ) -> BuiltinResult<Vec<u8>>;
}
