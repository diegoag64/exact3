use super::*;

fn fill(limit: usize, cache_limit: usize) -> Result<isize, String> {
    let (_, allocated, _) = crate::measure::measured(0, || {
        let mut cache = Blocks {
            limit: cache_limit,
            ..Blocks::default()
        };
        for at in 0..(limit as u64 / 32) {
            cache.insert((1, at), &[0]);
        }
    });
    assert_eq!(allocated.bytes, 0, "the measured cache leaked");
    let peak = allocated.peak;
    if peak as usize > limit {
        return Err(format!(
            "memory held {peak} B exceeds the {limit} B cache bound"
        ));
    }
    Ok(peak)
}

#[test]
fn tiny_blocks_hold_at_most_the_cache_budget_in_allocations() {
    for limit in [BLOCK_CACHE / 8, BLOCK_CACHE] {
        let kept = fill(limit, limit).unwrap();
        let refusal = fill(limit, usize::MAX).unwrap_err();
        assert!(refusal.contains("exceeds the"), "{refusal}");
        println!("{limit} B budget: measured peak {kept} B; unbounded seed: {refusal}");
    }
}
