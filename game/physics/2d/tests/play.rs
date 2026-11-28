use exact_game_physics_2d as physics;
#[path = "../../core/tests/shared/play.rs"]
mod play;
#[path = "common/play_surface.rs"]
mod surface;

#[cfg(not(test))]
pub fn digest() -> u64 {
    play::digest()
}
