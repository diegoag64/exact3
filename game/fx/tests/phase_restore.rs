use exact_game_fx::*;
mod phase_cases;
#[test]
fn fractional_birth_keeps_base_at_last_reachable_live_tick() {
    phase_cases::fractional_base(|_| {});
}
#[test]
fn unchanged_sample_then_second_restore_rebuilds_the_line() {
    phase_cases::unchanged_restore(|_| {});
}
