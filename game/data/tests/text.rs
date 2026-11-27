//! Numbers as text without the formatting machinery: `decimal` writes what
//! `to_string` writes and `hex16` what `{:016x}` writes, for every width of
//! number, and `text` joins parts as `concat` does, so text built from them (a
//! shader's names, a hash for a host) is the same bytes either way.

use exact_game_data::{decimal, hex16, text};

/// Each edge of each decimal width, its neighbours, and a spread between.
fn numbers() -> Vec<u64> {
    let mut all = vec![0, 1, u64::MAX, u64::MAX - 1, 0x9e37_79b9_7f4a_7c15];
    let mut power = 1u64;
    loop {
        all.extend([power - 1, power, power + 1]);
        match power.checked_mul(10) {
            Some(next) => power = next,
            None => break,
        }
    }
    all.extend((0..64).map(|bit| 1u64 << bit));
    all.extend((0..4096u64).map(|n| n.wrapping_mul(0x2545_f491_4f6c_dd1d)));
    all
}

/// The first number on which `ours` writes other text than `reference`.
fn first_difference(ours: fn(u64) -> String, reference: fn(u64) -> String) -> Option<u64> {
    numbers().into_iter().find(|&n| ours(n) != reference(n))
}

#[test]
fn decimal_writes_what_to_string_writes() {
    assert_eq!(first_difference(decimal, |n| n.to_string()), None);
}

#[test]
fn hex16_writes_what_a_padded_hex_format_writes() {
    assert_eq!(first_difference(hex16, |n| format!("{n:016x}")), None);
}

#[test]
#[cfg(debug_assertions)]
fn seeded_decimal_that_drops_a_leading_digit_is_refused() {
    let dropped = |n: u64| {
        let text = decimal(n);
        text[usize::from(text.len() > 1)..].to_string()
    };
    assert_eq!(first_difference(dropped, |n| n.to_string()), Some(u64::MAX));
}

#[test]
#[cfg(debug_assertions)]
fn seeded_hex16_unpadded_is_refused() {
    let unpadded = |n: u64| hex16(n).trim_start_matches('0').to_string();
    assert_eq!(first_difference(unpadded, |n| format!("{n:016x}")), Some(0));
}

/// The first list of parts that `ours` joins otherwise than `concat`.
fn first_join_difference(ours: fn(&[&str]) -> String) -> Option<Vec<&'static str>> {
    let lists: [&[&str]; 6] = [
        &[],
        &[""],
        &["a"],
        &["{\"tick\":", "7", ",\"hash\":\""],
        &["post_", "12", "_effect"],
        &["", "é", "", "ab"],
    ];
    lists
        .into_iter()
        .find(|parts| ours(parts) != parts.concat())
        .map(<[&str]>::to_vec)
}

#[test]
fn text_joins_as_concat_does() {
    assert_eq!(first_join_difference(text), None);
}

#[test]
#[cfg(debug_assertions)]
fn seeded_text_in_reverse_is_refused() {
    let reversed = |parts: &[&str]| parts.iter().rev().copied().collect::<String>();
    assert_eq!(
        first_join_difference(reversed),
        Some(vec!["{\"tick\":", "7", ",\"hash\":\""])
    );
}
