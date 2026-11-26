//! Break membership is a binary search: comparisons logarithmic in the breaks.
use super::break_search;

fn law(linear: bool) -> Result<Vec<(usize, u64, u64)>, String> {
    [1_000usize, 64_000]
        .into_iter()
        .map(|n| {
            let breaks = (0..n as u32).collect::<Vec<_>>();
            let comparisons = (0..n as u32)
                .map(|index| break_search(&breaks, index, linear).1)
                .sum();
            let bound = n as u64 * (usize::BITS - n.leading_zeros()) as u64;
            if comparisons > bound {
                return Err(format!("N = {n}: {comparisons} comparisons exceed {bound}"));
            }
            Ok((n, comparisons, bound))
        })
        .collect()
}

#[test]
fn break_membership_is_logarithmic_at_both_sizes() {
    let readings = law(false).unwrap();
    eprintln!("break membership: {readings:?}");
}
#[test]
fn seeded_linear_break_membership_is_refused() {
    assert!(law(true).unwrap_err().contains("comparisons exceed"));
}
