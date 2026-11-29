//! Wharf's keys, as its page binds them.
use exact_game_core::Player;
use exact_game_native::Bindings;

pub fn bindings() -> Bindings {
    let mut bindings = Bindings::new();
    for (action, key) in [
        ("left", "ArrowLeft"),
        ("left", "KeyA"),
        ("right", "ArrowRight"),
        ("right", "KeyD"),
        ("drop", "Space"),
        ("drop", "ArrowDown"),
        ("drop", "KeyS"),
    ] {
        let bound = bindings.bind_action(Player(0), action, key);
        bound.expect("Wharf's keys are distinct");
    }
    bindings
}

/// Wharf's picture in points.
pub const SIZE: [f32; 2] = [
    exact_game_wharf::PICTURE.width,
    exact_game_wharf::PICTURE.height,
];
