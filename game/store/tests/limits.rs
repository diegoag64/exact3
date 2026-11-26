#[path = "common/limits.rs"]
mod limits;
#[path = "common/public_limits.rs"]
mod public_limits;

#[test]
#[cfg_attr(
    miri,
    ignore = "streams large blobs through the hasher; exercised as wasm"
)]
fn shared_rows_hash_past_the_32_bit_byte_count() {
    public_limits::hash_large_shared_rows();
    limits::hash_large_shared_rows();
}

#[test]
fn impossible_staging_is_refused_before_allocation() {
    public_limits::exhausted_staging();
    limits::exhausted_staging();
}

#[test]
fn exhausted_generations_never_resolve_stale_handles() {
    public_limits::terminal_generation();
    limits::terminal_generation();
}

#[test]
#[cfg(debug_assertions)]
fn retiring_slots_costs_one_index_and_one_generation_each() {
    limits::retirement_cost();
}
