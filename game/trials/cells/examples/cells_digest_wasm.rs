#[no_mangle]
pub extern "C" fn cells_digest() -> u64 {
    exact_game_cells_trial::scripted_digest()
}
