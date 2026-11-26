//! A picture its producers keep as their own texture (LLP 1183.006 B4, B9)
//! reaches every array it is kept in: decoded once, written once an array,
//! each write counted against the bound. Counted at one, two and eight
//! arrays; the seed writes the first alone.

use exact_game_asset::catalogue::{self, Cells, Entry, Place};
use exact_game_asset::record::{self, Cut, ReadSeed, Sampling};
use exact_game_asset::{Arrival, Kind, Shelf, Target, KEPT, START};
use exact_game_core::data::Hasher;

const SIDE: u32 = 16;

/// A catalogue of one picture of `start` kept as `keepers` producers' own,
/// and its record by digest.
fn kept(keepers: u32) -> (Vec<u8>, (u64, Vec<u8>)) {
    let rgba: Vec<u8> = (0..SIDE * SIDE * 4).map(|i| (i * 7 % 251) as u8).collect();
    let cut = Cut::Grid { cols: 2, rows: 1 };
    let bytes = record::write_picture([SIDE; 2], Sampling::Nearest, 0, cut, &rgba);
    let mut h = Hasher::new();
    h.bytes(&bytes);
    let digest = h.finish();
    let entry = Entry {
        handle: 42,
        digest,
        group: START,
        bytes: bytes.len() as u32,
        kind: Kind::Picture,
        place: Place::Own,
        sampling: Sampling::Nearest,
        border: 0,
        layer: u32::MAX,
        origin: [0, 0],
        size: [SIDE; 2],
        cells: Cells::Grid([2, 1]),
        keepers,
    };
    (
        catalogue::write(SIDE, [0, 0], &[entry], &[]),
        (digest, bytes),
    )
}

/// Arrival with the picture kept in `k` arrays: the rows decoded, and the
/// bytes written into each array, by its name's place in [`KEPT`].
fn arrive(k: usize, seed: Option<ReadSeed>) -> (u64, Vec<usize>) {
    let (catalogue, (digest, bytes)) = kept(k as u32);
    let shelf = Shelf::default();
    let mut arrival = Arrival::begin(&shelf, catalogue, 4096).expect("a catalogue");
    for _ in 0..k {
        shelf.keep(42, [SIDE; 2]);
    }
    #[cfg(debug_assertions)]
    if let Some(seed) = seed {
        shelf.seed(seed);
    }
    #[cfg(not(debug_assertions))]
    assert!(seed.is_none(), "a seed is planted in a development build");
    arrival.record(digest, bytes).expect("the record");
    let mut written = vec![0; KEPT.len()];
    let mut steps = 0;
    while !arrival
        .step(&mut |target, _, rows| match target {
            Target::Own(name) => {
                let at = KEPT.iter().position(|n| *n == name).expect("a kept array");
                written[at] += rows.len();
            }
            Target::Array(..) => panic!("a kept picture written into an array of pictures"),
        })
        .expect("a step")
    {
        steps += 1;
        assert!(steps < 1000, "arrival never ends");
    }
    (arrival.rows, written)
}

#[test]
fn a_kept_picture_is_decoded_once_and_written_into_each_array_it_is_kept_in() {
    let whole = (SIDE * SIDE * 4) as usize;
    for k in [1, 2, 8] {
        let (decoded, written) = arrive(k, None);
        assert_eq!(decoded, u64::from(SIDE), "{k} arrays");
        let mut expected = vec![0; KEPT.len()];
        expected[..k].fill(whole);
        assert_eq!(written, expected, "{k} arrays");
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_kept_picture_written_into_the_first_array_alone_is_refused() {
    let (_, written) = arrive(2, Some(ReadSeed::FirstOwnerOnly));
    assert_eq!(written[1], 0, "the seed writes every array");
}

#[test]
fn a_ninth_kept_array_on_one_shelf_is_refused_with_its_fix() {
    let shelf = Shelf::default();
    let (catalogue, _) = kept(KEPT.len() as u32);
    let _arrival = Arrival::begin(&shelf, catalogue, 4096).expect("a catalogue");
    for _ in 0..KEPT.len() {
        shelf.keep(42, [SIDE; 2]);
    }
    let keep = std::panic::AssertUnwindSafe(|| shelf.keep(42, [SIDE; 2]));
    let refused = std::panic::catch_unwind(keep);
    let why = refused.expect_err("a ninth array is refused");
    let text = why.downcast_ref::<&str>().copied().unwrap_or_default();
    assert!(
        text.contains("bake tiles drawn together into one atlas"),
        "{text}"
    );
}
