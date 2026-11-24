use exact_game_core::{Identity, Sim};
use exact_game_guide::{GuideArgs, GuideGame};

#[test]
fn tick_600_save_preserves_the_content_layout() {
    let mut sim = Sim::new::<GuideGame>(GuideArgs::default(), 7, Identity::default()).unwrap();
    sim.step(600);
    assert_eq!(
        sim.save(),
        unhex(include_str!("fixtures/content-600.save.hex"))
    );
}

/// A fixture's bytes. It is kept as hexadecimal text: the tree holds no file with a NUL.
fn unhex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    digits.chunks(2).map(byte).collect()
}
