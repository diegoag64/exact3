//! A catalogue the model producer is made from: a layer of a pool names one
//! picture, and a model has no more parts than its owner's records leave it.
#![cfg(not(target_arch = "wasm32"))]

use exact_game_3d::{ModelAssets, MODEL_PARTS};
use exact_game_asset::record::ReadSeed;
use exact_game_asset::{Cells, Entry, Kind, Place, Refused, Sampling, Shelf};

/// A picture of 256 on a side, of the colour pool, on `layer`.
fn picture(handle: u64, digest: u64, layer: u32) -> Entry {
    Entry {
        handle,
        digest,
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
    }
}

/// Makes the assets of `entries`, the shelf seeded as asked: the refusal's
/// message, if it panics.
fn made(entries: &[Entry], seed: Option<ReadSeed>) -> Result<Result<(), Refused>, String> {
    let catalogue = exact_game_asset::catalogue::write(256, [0; 2], entries, &[]);
    let shelf = Shelf::default();
    // A seed is a development build's; a release build reads the check alone.
    if let Some(_seed) = seed {
        #[cfg(debug_assertions)]
        shelf.seed(_seed);
    }
    let made = || ModelAssets::new(shelf, &catalogue).map(drop);
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(made));
    made.map_err(|e| e.downcast_ref::<String>().cloned().unwrap_or_default())
}

/// Two pictures of other digests placed on one layer are refused, naming both;
/// one picture named by two rows on its layer is not.
fn layers(seed: Option<ReadSeed>) -> Result<(), String> {
    let shared = [picture(1, 10, 0), picture(2, 10, 0), picture(3, 11, 1)];
    made(&shared, seed)?.map_err(|e| format!("{e:?}"))?;
    let two = [picture(1, 10, 0), picture(2, 11, 0)];
    match made(&two, seed) {
        Err(m) if m.contains("pictures 0x1 and 0x2 are both on layer 0 of models.colour.256") => {
            Ok(())
        }
        other => Err(format!("two pictures on one layer: {other:?}")),
    }
}

#[test]
fn two_pictures_on_one_layer_are_refused_naming_both() {
    layers(None).unwrap();
}

#[test]
fn seeded_places_unchecked_are_refused() {
    let refused = layers(Some(ReadSeed::PlaceUnchecked));
    if cfg!(debug_assertions) {
        assert!(refused
            .unwrap_err()
            .starts_with("two pictures on one layer: Ok"));
    }
}

/// A catalogue of a model of `parts` parts, which its reader refuses past
/// the parts an owner leaves a model's records.
#[test]
fn a_model_of_more_parts_than_its_owner_leaves_is_refused() {
    let model = |parts| Entry {
        kind: Kind::Model,
        bytes: 16384,
        sampling: Sampling::Nearest,
        border: 0,
        size: [24, 36],
        cells: Cells::Grid([parts, 1]),
        ..picture(1, 10, 0)
    };
    assert!(made(&[model(MODEL_PARTS)], None).unwrap().is_ok());
    let past = [model(MODEL_PARTS + 1)];
    let write = || exact_game_asset::catalogue::write(256, [0; 2], &past, &[]);
    let refused = std::panic::catch_unwind(write).unwrap_err();
    let refused = refused.downcast_ref::<String>().unwrap();
    assert!(refused.ends_with("E0824"), "{refused}");
}
