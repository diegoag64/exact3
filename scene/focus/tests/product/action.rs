pub fn pressed() -> u64 {
    let buttons = std::hint::black_box([21, 22]);
    buttons[0]
}
