#[no_mangle]
pub extern "C" fn text_layout_hash() -> u64 {
    exact_game_2d::text_layout_digest()
}
