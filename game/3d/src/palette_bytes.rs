//! The three affine rows of each matrix, in device byte order.
use exact_game_asset::skeleton::Matrix;

pub(super) fn encode_into<'a>(rows: impl Iterator<Item = &'a Matrix>, out: &mut [u8]) {
    for (matrix, bytes) in rows.zip(out.chunks_exact_mut(48)) {
        for (value, bytes) in matrix.0.iter().flatten().zip(bytes.chunks_exact_mut(4)) {
            bytes.copy_from_slice(&value.to_le_bytes());
        }
    }
}
