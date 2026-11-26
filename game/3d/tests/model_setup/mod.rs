//! Catalogue limits through the model producer, shared with wasm acceptance.
use exact_game_3d::ModelAssets;
use exact_game_asset::{Catalogue, Cells, Entry, Kind, Place, Refused, Sampling, Shelf};

fn catalogue(layer: u32) -> Vec<u8> {
    let entry = Entry {
        handle: 1,
        digest: 0,
        group: 0,
        bytes: 349540,
        kind: Kind::ModelPicture,
        place: Place::Unplaced,
        sampling: Sampling::Linear,
        border: 1,
        layer,
        origin: [0; 2],
        size: [256; 2],
        cells: Cells::Grid([9, 1]),
        keepers: 0,
    };
    exact_game_asset::catalogue::write(256, [0; 2], &[entry], &[])
}

pub fn verdicts() -> u64 {
    let mut bytes = Vec::new();
    for layer in [u32::MAX, 256, 4095] {
        let catalogue = catalogue(layer);
        Catalogue::read(&catalogue).unwrap();
        let result = ModelAssets::new(Shelf::default(), &catalogue);
        assert!(matches!(result, Err(Refused::Bound | Refused::Overflow)));
        bytes.extend(result.err().unwrap().code().as_bytes());
    }
    ModelAssets::new(Shelf::default(), &catalogue(255)).unwrap();
    exact_game_core::data::fnv1a(&bytes)
}
