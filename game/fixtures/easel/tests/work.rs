//! Arrival's work through the session and the renderer (LLP 1183.006 §3 law 6 on
//! records, LLP 1177.010 W10): at 4 and 32 pictures, a palette picture among them,
//! under a bound of one row, each record's data is checked once, each row decoded
//! once, and the renderer's queue of layer writes keeps the room of one write
//! whatever the pictures.

use exact_game_asset::catalogue::{self, Cells, Entry, Place};
use exact_game_asset::record::{self, Cut, Sampling};
use exact_game_asset::{Facts, Kind, START};
use exact_game_asset_bake::{bake_dir, Seeds};
use exact_game_core::authoring::describe;
use exact_game_core::data::{self, Hasher};
use exact_game_core::Component;
use exact_game_easel::{Args, Easel, ASSETS, IDENTITY};
use exact_game_native::VIEW;
use exact_game_session::{Origin, Seed, Session};

const SIDE: u32 = 32;

/// Picture `i`: the first of 16 colours, written as a palette; the others of
/// more than 256, as rows of differences.
fn pixels(i: u32) -> Vec<u8> {
    let at = |x: u32, y: u32| match i {
        0 => [x % 4 * 60, y % 4 * 60, 9, 255],
        _ => [x * 7 + i, y * 5, x ^ y ^ i, 255],
    };
    (0..SIDE * SIDE)
        .flat_map(|p| at(p % SIDE, p / SIDE).map(|v| v as u8))
        .collect()
}

/// `n` pictures of `start`, each a layer of the nearest array: the catalogue,
/// and the records by digest.
fn pictures(n: u32) -> (Vec<u8>, Vec<(u64, Vec<u8>)>) {
    let mut records = vec![];
    let entries: Vec<Entry> = (0..n)
        .map(|i| {
            let cut = Cut::Grid { cols: 1, rows: 1 };
            let bytes = record::write_picture([SIDE; 2], Sampling::Nearest, 0, cut, &pixels(i));
            let mut h = Hasher::new();
            h.bytes(&bytes);
            let (digest, len) = (h.finish(), bytes.len() as u32);
            records.push((digest, bytes));
            Entry {
                handle: 1000 + u64::from(i),
                digest,
                group: START,
                bytes: len,
                kind: Kind::Picture,
                place: Place::Nearest,
                sampling: Sampling::Nearest,
                border: 0,
                layer: i,
                origin: [0, 0],
                size: [SIDE; 2],
                cells: Cells::Grid([1, 1]),
                keepers: 0,
            }
        })
        .collect();
    (catalogue::write(SIDE, [n, 0], &entries, &[]), records)
}

/// The facts Easel's world starts from, as its bake writes them.
fn facts(tag: &str) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("easel-work-{}-{tag}", std::process::id()));
    let mut d = describe::<Easel, ()>().expect("a description");
    d.declare(ASSETS);
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let done = bake_dir(&assets, &dir, d.assets, vec![], d.hz, Seeds::default());
    done.unwrap_or_else(|e| panic!("{e:?}"));
    std::fs::read(dir.join("facts")).expect("the facts")
}

/// Sprites that draw the pictures of the arrays alone: the synthetic catalogue
/// holds no tile atlas or glyph set for Easel's other producers.
fn sprites(renderer: &mut exact_game_render_core::Renderer, shelf: &exact_game_asset::Shelf) {
    let atlas = exact_game_2d::Atlas::flat(4, 1, &[[255; 4]]);
    renderer.add(exact_game_2d::Sprites::new(atlas).pictures(shelf));
}

/// Arrives `n` pictures under a bound of one row: the rows decoded, the visits of
/// checks of records' data, and the room of the queue of layer writes.
fn work(n: u32, seed: Option<Seed>) -> (u64, u64, usize) {
    let mut session = Session::new(1, 0);
    #[cfg(debug_assertions)]
    {
        session.seed = seed;
    }
    assert!(cfg!(debug_assertions) || seed.is_none());
    let mut made = data::Writer::new();
    made.u32(1);
    made.u64(Facts::ID);
    made.bytes(&facts(&format!("{n}-{seed:?}")));
    made.raw(&data::encode(&Args::default()));
    let made = made.into_bytes();
    let origin = || Ok(Origin::supplied::<Easel>(IDENTITY, made, 0, |_| {}));
    session.make(origin).expect("a world");
    let (catalogue, records) = pictures(n);
    let arrive = exact_game_2d::arrive;
    session.shelve(catalogue, sprites, arrive).expect("shelved");
    for (digest, bytes) in records {
        session.record(digest, bytes).expect("a record");
    }
    session.attach(VIEW, [64.0, 64.0], 1.0).expect("a view");
    session.layer_bound(SIDE * 4).expect("a bound");
    let mut room = 0;
    while !session.arrived() {
        session.advance(0).expect("a step");
        session.upload().expect("an upload");
        room = room.max(session.arrival_work().expect("shelved").2);
    }
    let (rows, visits, _) = session.arrival_work().expect("shelved");
    (rows, visits, room)
}

/// Stated before the run: the palette picture's indices, and for each picture
/// its one cell and the one past it.
fn checked_once(n: u32) -> u64 {
    u64::from(SIDE * SIDE) + 2 * u64::from(n)
}

#[test]
fn arrival_checks_each_record_once_and_its_queue_keeps_one_writes_room() {
    for n in [4, 32] {
        let (rows, visits, room) = work(n, None);
        assert_eq!(
            rows,
            u64::from(n * SIDE),
            "{n} pictures: each row decoded once"
        );
        assert_eq!(
            visits,
            checked_once(n),
            "{n} pictures: each record checked once"
        );
        eprintln!("{n} pictures: rows {rows}, visits {visits}, room {room}");
        assert!(room <= 4, "{n} pictures: the queue's room is {room}");
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_record_checked_each_step_is_refused_by_its_visits() {
    let (_, visits, _) = work(4, Some(Seed::ChecksEachStep));
    assert!(visits > checked_once(4), "{visits}");
}
