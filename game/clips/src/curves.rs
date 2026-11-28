//! Shared interpolation without a library or an owned channel.

use crate::{clip, Key, Kind, UNSEEDED};

/// Samples ordered keys at a 16.16 tick position, holding their ends.
/// Returns None for an empty run. The reader supplies finite, validated keys.
pub fn sample(
    kind: Kind,
    len: usize,
    key: impl FnMut(usize) -> Key,
    position: u64,
) -> Option<([f32; 4], bool)> {
    (len > 0).then(|| clip::value_from(kind, len, key, position, UNSEEDED))
}

/// Blends values by their positive weights; rotations use their mean.
/// Returns None for an empty run, more than three entries, or invalid weights.
pub fn blend(kind: Kind, values: &[([f32; 4], f32, bool)]) -> Option<[f32; 4]> {
    if values.is_empty()
        || values.len() > 3
        || values.iter().any(|v| !v.1.is_finite() || v.1 <= 0.0)
    {
        return None;
    }
    Some(clip::blend(kind, values, UNSEEDED))
}

#[cfg(test)]
#[path = "../tests/common/key_forms.rs"]
mod key_forms;
