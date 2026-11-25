//! The supplied bundle reader agrees with the canonical codec on every field.
use exact_game_core::data::{self, Data};
use exact_game_scene::{Bundle, Scenes};

fn fixture() -> Vec<u8> {
    include_str!("field.bundle.hex")
        .trim()
        .as_bytes()
        .chunks(2)
        .map(|p| {
            let digit = |b: u8| (b as char).to_digit(16).unwrap() as u8;
            digit(p[0]) * 16 + digit(p[1])
        })
        .collect()
}

fn agrees(seed: bool) -> Result<(), &'static str> {
    let bytes = fixture();
    let want: Bundle = data::decode(&bytes).unwrap();
    let got: Scenes = data::decode(&bytes).unwrap();
    let mut got = got.bundle().clone();
    if seed {
        got.hz = got.hz.wrapping_add(1);
    }
    if got != want || data::encode(&got) != bytes {
        return Err("the supplied reader changed a bundle field");
    }
    Ok(())
}

#[test]
fn supplied_bundle_keeps_every_field_and_its_bytes() {
    agrees(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_supplied_reader_that_changes_a_field_is_refused() {
    assert_eq!(
        agrees(true),
        Err("the supplied reader changed a bundle field")
    );
}

#[test]
fn supplied_bundle_refuses_truncation_and_bad_counts() {
    let bytes = fixture();
    for end in 0..bytes.len() {
        assert_eq!(
            data::decode::<Bundle>(&bytes[..end]).is_ok(),
            data::decode::<Scenes>(&bytes[..end]).is_ok(),
            "prefix {end}"
        );
    }
    for at in [8, 20] {
        let mut corrupt = bytes.clone();
        corrupt[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let a = Bundle::decode(&mut data::Reader::new(&corrupt));
        let b = Scenes::decode(&mut data::Reader::new(&corrupt));
        assert!(a.is_err() && b.is_err());
    }
}
