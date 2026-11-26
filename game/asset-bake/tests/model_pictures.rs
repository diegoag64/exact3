#[path = "common/encode.rs"]
mod encode;
use exact_game_asset::model_picture::Mips;
use exact_game_asset_bake::{model_picture, Seeds};

#[test]
fn a_constant_picture_keeps_its_colour_through_every_mip() {
    let png = encode::rgba_png(2, 2, &[40, 80, 120, 200].repeat(4));
    let bytes = model_picture::bake(&png, true, Seeds::default()).expect("picture mips bake");
    let mips = Mips::read(&bytes).unwrap();
    assert_eq!(mips.size, 256);
    assert!(mips.srgb);
    assert_eq!(bytes.len(), 16 + 349524);
    assert_eq!(mips.levels(), 9);
    for mip in 0..mips.levels() {
        let (size, bytes) = mips.level(mip).unwrap();
        assert_eq!(size, 256 >> mip);
        assert!(bytes.chunks_exact(4).all(|p| p == [40, 80, 120, 200]));
    }
    assert!(mips.level(9).is_none());
}
