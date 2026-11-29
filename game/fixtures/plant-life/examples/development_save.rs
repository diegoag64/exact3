//! Applies the stress command to a page save in a native development build.
fn main() {
    if exact_game_core::development::DELIVERY {
        panic!("build with --cfg=exact_game_development to apply the stress command");
    }
    exact_game_core::development! { apply(); }
}

#[exact_game_core::development_only]
fn apply() {
    use exact_game_core::{development, Sim};
    use exact_game_plant_life::{Development, Drawn};
    use std::io::Read;
    let mut hex = String::new();
    std::io::stdin().read_to_string(&mut hex).unwrap();
    assert!(
        hex.trim().len().is_multiple_of(2),
        "write complete hex bytes"
    );
    let bytes: Vec<u8> = hex
        .trim()
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let mut sim = Sim::load::<Drawn>(&bytes).unwrap();
    sim.input(development::event(sim.tick(), Development::DevFill(400)))
        .unwrap();
    sim.step(1);
    for byte in sim.save() {
        print!("{byte:02x}");
    }
    println!();
}
