use exact_game_asset::animation::AnimatedModel;
use exact_game_asset::Refused;

pub fn refusals() -> u32 {
    let text = include_str!("../../../clips/tests/fixtures/indexed.hex");
    let bytes: Vec<u8> = text
        .split_whitespace()
        .flat_map(|line| {
            (0..line.len())
                .step_by(2)
                .map(move |i| u8::from_str_radix(&line[i..i + 2], 16).unwrap())
        })
        .collect();
    AnimatedModel::read(&bytes).unwrap();
    let geometry = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let count = 40 + geometry + 64 * 56 * 2 + 24 + 8 + 4;
    for value in [0x1000_0000u32, 0x2000_0002, u32::MAX] {
        let mut changed = bytes.clone();
        changed[count..count + 4].copy_from_slice(&value.to_le_bytes());
        assert_eq!(AnimatedModel::read(&changed).unwrap_err(), Refused::Length);
    }
    3
}
