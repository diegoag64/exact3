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

/// The save of tick 600, made before the touching pairs were paged, loads and
/// runs on as a world that never stopped: the pairs it held are the pairs the
/// world holds, and their hash is the same function of them.
#[test]
fn a_save_from_before_the_pairs_were_paged_loads_and_runs_on() {
    let mut sim = Sim::new::<GuideGame>(GuideArgs::default(), 7, Identity::default()).unwrap();
    sim.step(600);
    let before = unhex(include_str!("fixtures/content-600.save.hex"));
    let mut loaded = Sim::load::<GuideGame>(&before).unwrap();
    for _ in 0..120 {
        assert_eq!(
            loaded.hash(),
            sim.hash(),
            "at tick {}",
            sim.world().tick().0
        );
        loaded.step(1);
        sim.step(1);
    }
}

/// A fixture's bytes. It is kept as hexadecimal text: the tree holds no file with a NUL.
fn unhex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    digits.chunks(2).map(byte).collect()
}
