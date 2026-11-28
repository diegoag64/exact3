use exact_game_asset::animation::AnimatedModel;
use exact_game_asset::{Arrival, Cells, Entry, Kind, Place, Refused, Sampling, Shelf, START};
use exact_game_core::data::Hasher;

fn digest(bytes: &[u8]) -> u64 {
    let mut h = Hasher::new();
    h.bytes(bytes);
    h.finish()
}

fn model() -> Vec<u8> {
    let text = include_str!("../../clips/tests/fixtures/indexed.hex");
    let mut bytes: Vec<u8> = text
        .split_whitespace()
        .flat_map(|line| {
            (0..line.len())
                .step_by(2)
                .map(move |i| u8::from_str_radix(&line[i..i + 2], 16).unwrap())
        })
        .collect();
    let n = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    bytes.splice(40 + n as usize..40 + n as usize, 3u64.to_le_bytes());
    bytes[8..12].copy_from_slice(&(n + 8).to_le_bytes());
    bytes[68..72].copy_from_slice(&1u32.to_le_bytes());
    AnimatedModel::read(&bytes).unwrap();
    bytes
}

fn entry(bytes: &[u8]) -> Entry {
    let n = AnimatedModel::read(bytes).unwrap().geometry.counts();
    Entry {
        handle: 1,
        digest: digest(bytes),
        group: START,
        bytes: bytes.len() as u32,
        kind: Kind::Model,
        place: Place::Unplaced,
        sampling: Sampling::Nearest,
        border: 0,
        layer: 0,
        origin: [0; 2],
        size: [n[0], n[1]],
        cells: Cells::Grid([n[2], n[3]]),
        keepers: 0,
    }
}

fn picture() -> (Entry, Vec<u8>) {
    let bytes = exact_game_asset::model_picture::write(
        256,
        true,
        &vec![0; ((256 * 256 * 4 - 1) / 3 * 4) as usize],
    )
    .unwrap();
    (
        Entry {
            handle: 3,
            digest: digest(&bytes),
            // A dependency can be shared across groups.
            group: 99,
            bytes: bytes.len() as u32,
            kind: Kind::ModelPicture,
            place: Place::Unplaced,
            sampling: Sampling::Linear,
            border: 1,
            layer: 0,
            origin: [0; 2],
            size: [256; 2],
            cells: Cells::Grid([9, 1]),
            keepers: 0,
        },
        bytes,
    )
}

fn arrival(entries: &[Entry]) -> Arrival {
    Arrival::models(
        &Shelf::default(),
        exact_game_asset::catalogue::write(256, [0; 2], entries, &[]),
        START,
        256,
    )
    .unwrap()
}

#[test]
fn animation_admission_keeps_group_and_picture_dependencies() {
    let bytes = model();
    let e = entry(&bytes);
    let (p, pixels) = picture();
    let other = Entry {
        handle: 2,
        group: 99,
        ..e
    };
    let mut a = arrival(&[e, other, p]);
    assert_eq!(a.wanted().collect::<Vec<_>>(), [e.digest]);
    assert_eq!(
        a.record(e.digest, bytes.clone()),
        Err((Refused::Version, e.handle))
    );
    a.animated_record(e.digest, bytes.clone()).unwrap();
    assert!(
        a.take_record().is_none(),
        "pictures must arrive before any record leaves"
    );
    assert_eq!(a.wanted().collect::<Vec<_>>(), [p.digest]);
    a.animated_record(p.digest, pixels.clone()).unwrap();
    assert_eq!(a.take_record(), Some((e, bytes)));
    assert_eq!(a.take_record(), Some((p, pixels)));
    assert!(a.is_complete());
}

#[test]
#[cfg(debug_assertions)]
fn hostile_animation_arrivals_refuse_before_exposing_a_record() {
    let bytes = model();
    let e = entry(&bytes);
    let (p, _) = picture();
    let mut broken = bytes.clone();
    broken[36] = 1;
    for (row, data, code) in [
        (e, broken.clone(), Refused::Digest),
        (
            Entry {
                digest: digest(&broken),
                ..e
            },
            broken,
            Refused::Field,
        ),
        (
            Entry {
                size: [e.size[0] + 1, e.size[1]],
                ..e
            },
            bytes.clone(),
            Refused::Unlike,
        ),
        (
            Entry {
                cells: Cells::Grid([2, 1]),
                ..e
            },
            bytes.clone(),
            Refused::Unlike,
        ),
        (
            Entry {
                bytes: e.bytes + 1,
                ..e
            },
            bytes.clone(),
            Refused::Unlike,
        ),
    ] {
        let mut a = arrival(&[row, p]);
        assert_eq!(a.animated_record(row.digest, data), Err((code, e.handle)));
        assert!(a.take_record().is_none());
        assert_eq!(a.wanted().collect::<Vec<_>>(), [row.digest]);
    }
    for (rows, code) in [
        (vec![e], Refused::Absent),
        (vec![e, Entry { handle: 3, ..e }], Refused::Kind),
    ] {
        let mut a = arrival(&rows);
        assert_eq!(
            a.animated_record(e.digest, bytes.clone()),
            Err((code, e.handle))
        );
        assert!(a.take_record().is_none());
    }
}
