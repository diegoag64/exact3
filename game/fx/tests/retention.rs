use exact_game_fx::*;
mod retention_cases;

macro_rules! gap_case {
    ($name:ident, $index:expr) => {
        #[test]
        fn $name() {
            let (boundary, targets) = retention_cases::GAPS[$index];
            for present_each in [false, true] {
                retention_cases::gap(boundary, targets, present_each, |_| {});
            }
        }
    };
}
gap_case!(restore_gap_to_five_keeps_live_particles, 0);
gap_case!(restore_gap_to_one_keeps_live_particles, 1);
gap_case!(restore_gap_to_nine_keeps_live_particles, 2);
gap_case!(successive_restores_to_eight_and_five_keep_live_particles, 3);
gap_case!(unchanged_sample_at_two_brackets_the_restored_gap, 4);

#[test]
fn bases_expire_without_reinitializing_or_moving_the_restore_horizon() {
    retention_cases::expiry(|_, _| {});
}
