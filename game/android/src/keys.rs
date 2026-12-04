//! Physical Android `AKEYCODE_*` -> W3C physical key-name mapping verified
//! against `exact_game_input::Control::parse` (LLP 1183.014 N6, LLP 1183.026 A3).

/// Authoritative `(android_keycode, w3c_physical_name)` mapping table.
pub const KEY_TABLE: &[(i32, &str)] = &[
    // Letters (AKEYCODE_A = 29 .. AKEYCODE_Z = 54)
    (29, "KeyA"),
    (30, "KeyB"),
    (31, "KeyC"),
    (32, "KeyD"),
    (33, "KeyE"),
    (34, "KeyF"),
    (35, "KeyG"),
    (36, "KeyH"),
    (37, "KeyI"),
    (38, "KeyJ"),
    (39, "KeyK"),
    (40, "KeyL"),
    (41, "KeyM"),
    (42, "KeyN"),
    (43, "KeyO"),
    (44, "KeyP"),
    (45, "KeyQ"),
    (46, "KeyR"),
    (47, "KeyS"),
    (48, "KeyT"),
    (49, "KeyU"),
    (50, "KeyV"),
    (51, "KeyW"),
    (52, "KeyX"),
    (53, "KeyY"),
    (54, "KeyZ"),
    // Digits (AKEYCODE_0 = 7 .. AKEYCODE_9 = 16)
    (7, "Digit0"),
    (8, "Digit1"),
    (9, "Digit2"),
    (10, "Digit3"),
    (11, "Digit4"),
    (12, "Digit5"),
    (13, "Digit6"),
    (14, "Digit7"),
    (15, "Digit8"),
    (16, "Digit9"),
    // Navigation & editing
    (19, "ArrowUp"),
    (20, "ArrowDown"),
    (21, "ArrowLeft"),
    (22, "ArrowRight"),
    (61, "Tab"),
    (62, "Space"),
    (66, "Enter"),
    (67, "Backspace"),
    (111, "Escape"),
    // Modifiers
    (59, "ShiftLeft"),
    (60, "ShiftRight"),
    (113, "ControlLeft"),
    (114, "ControlRight"),
    (57, "AltLeft"),
    (58, "AltRight"),
];

/// Maps an Android `AKEYCODE_*` integer to its physical Exact key name.
pub fn android_keycode_to_physical(keycode: i32) -> Option<&'static str> {
    KEY_TABLE
        .iter()
        .find(|&&(code, _)| code == keycode)
        .map(|&(_, name)| name)
}
