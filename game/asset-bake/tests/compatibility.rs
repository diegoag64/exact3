use exact_game_asset_bake::gltf;
mod models;
#[path = "models/skin.rs"]
mod skin;

#[test]
fn accepted_motion_and_rigid_records_keep_their_canonical_bytes() {
    let mut actual = Vec::new();
    for file in [
        skin::ARM.to_vec(),
        skin::interpolation(false),
        skin::interpolation(true),
        skin::translation(0, true),
        skin::translation(1, false),
        models::triangle("", ""),
    ] {
        let baked = gltf::bake_at(&file, "model.gltf", 1).unwrap();
        for bytes in [baked.record, exact_game_core::data::encode(&baked.clips)] {
            actual.extend((bytes.len() as u32).to_le_bytes());
            actual.extend(bytes);
        }
    }
    let mut text = String::new();
    use std::fmt::Write;
    for row in actual.chunks(32) {
        for byte in row {
            write!(text, "{byte:02x}").unwrap();
        }
        text.push('\n');
    }
    assert_eq!(text, include_str!("models/unchanged-records.hex"));
}
