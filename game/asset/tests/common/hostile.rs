//! Records and catalogues that did not come from the bake (LLP 1183.006 §3 law 9),
//! each with the code its reader refuses it with and, where one exists, the
//! seed that breaks the check refusing it. The native test and the wasm example
//! read the same list.

use exact_game_asset::catalogue::{self, Catalogue, Cells, Entry, Place};
use exact_game_asset::record::{self, Cut, ReadSeed, Rect, Sampling};
use exact_game_asset::{Kind, Refused};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Picture,
    Sound,
    Catalogue,
}

pub struct Case {
    pub name: &'static str,
    pub what: What,
    pub bytes: Vec<u8>,
    pub refused: Refused,
    /// Read by the development build's seeded test alone.
    #[allow(dead_code)]
    pub seed: Option<ReadSeed>,
}

/// A picture 4 by 2 cells of 8 pixels, each inside a border of one, of 257
/// colours: rows as differences.
pub fn grid() -> Vec<u8> {
    let pixels: Vec<u8> = (0..32 * 16 * 4).map(|i| (i * 7 % 257) as u8).collect();
    let cut = Cut::Grid { cols: 4, rows: 2 };
    record::write_picture([32, 16], Sampling::Linear, 1, cut, &pixels)
}

/// A picture of two named rectangles.
pub fn named() -> Vec<u8> {
    let pixels = vec![9; 32 * 16 * 4];
    let rect = |name, x| Rect {
        name,
        x,
        y: 0,
        w: 8,
        h: 16,
        pivot: [4, 15],
    };
    let rects = [rect(1, 0), rect(2, 8)];
    record::write_picture([32, 16], Sampling::Nearest, 0, Cut::Rects(&rects), &pixels)
}

/// A picture 8 by 4 of three colours, cut by a grid of 2 by 2: a palette.
pub fn paletted() -> Vec<u8> {
    let colours = [[200, 10, 10, 255], [0, 0, 0, 0], [10, 10, 200, 128]];
    let pixels: Vec<u8> = (0..32).flat_map(|i| colours[i * 5 / 7 % 3]).collect();
    let cut = Cut::Grid { cols: 2, rows: 2 };
    record::write_picture([8, 4], Sampling::Nearest, 0, cut, &pixels)
}

pub fn stereo() -> Vec<u8> {
    record::write_sound(48_000, 2, &[1, -1, 300, -300, i16::MIN, i16::MAX])
}

/// A catalogue of a grid picture, a named one and a sound, in a layer of 64.
pub fn entries() -> (Vec<Entry>, Vec<Rect>) {
    let picture = |handle, cells, place: Place, origin| Entry {
        handle,
        digest: handle ^ 0xff,
        group: 7,
        bytes: 100,
        kind: Kind::Picture,
        place,
        sampling: [Sampling::Nearest, Sampling::Linear][place as usize & 1],
        border: (place == Place::Linear) as u32,
        layer: 0,
        origin,
        size: [32, 16],
        cells,
        keepers: u32::from(place == Place::Own),
    };
    let rects = vec![
        Rect {
            name: 5,
            x: 0,
            y: 16,
            w: 8,
            h: 16,
            pivot: [4, 15],
        },
        Rect {
            name: 6,
            x: 8,
            y: 16,
            w: 8,
            h: 8,
            pivot: [0, 0],
        },
    ];
    let named = Cells::Rects { first: 0, count: 2 };
    let sound = Entry {
        kind: Kind::Sound,
        place: Place::Unplaced,
        sampling: Sampling::Nearest,
        border: 0,
        origin: [0, 0],
        size: [6, 2],
        cells: Cells::Sound { rate: 48_000 },
        ..picture(30, named, Place::Nearest, [0, 0])
    };
    let entries = vec![
        picture(10, Cells::Grid([4, 2]), Place::Linear, [0, 0]),
        picture(20, named, Place::Nearest, [0, 16]),
        sound,
    ];
    (entries, rects)
}

pub fn catalogue() -> Vec<u8> {
    let (entries, rects) = entries();
    catalogue::write(64, [1, 1], &entries, &rects)
}

fn set(mut bytes: Vec<u8>, at: usize, value: &[u8]) -> Vec<u8> {
    bytes[at..at + value.len()].copy_from_slice(value);
    bytes
}

pub fn cases() -> Vec<Case> {
    let case = |name, what, bytes, refused, seed| Case {
        name,
        what,
        bytes,
        refused,
        seed,
    };
    let huge = [u32::MAX.to_le_bytes(), u32::MAX.to_le_bytes()].concat();
    let decoded = [32768u32.to_le_bytes(), 32768u32.to_le_bytes()].concat();
    let mut truncated = grid();
    truncated.truncate(truncated.len() - 5);
    let row = |i: usize| catalogue::HEADER + i * catalogue::ROW;
    let swapped = {
        let c = catalogue();
        let (a, b) = (c[row(0)..row(1)].to_vec(), c[row(1)..row(2)].to_vec());
        set(set(c, row(0), &b), row(1), &a)
    };
    // The palette's count is at 28, its three entries at 32, the indices at 44.
    let mut short_palette = paletted();
    short_palette.pop();
    // A header alone whose rectangles end at 0xfffffffc, where a palette's
    // count would start: past a 32-bit reader's addresses once four is added.
    let far_palette = [
        &record::MAGIC[..],
        &[1, record::VERSION, 0, 1],
        &1u32.to_le_bytes(),
        &1u32.to_le_bytes(),
        &[1, 0, 0, 0],
        &0x07ff_ffffu32.to_le_bytes(),
        &[0; 4],
    ]
    .concat();
    use What::*;
    vec![
        case(
            "coding",
            Picture,
            set(grid(), 7, &[2]),
            Refused::Field,
            None,
        ),
        case(
            "palette empty",
            Picture,
            set(paletted(), 28, &0u32.to_le_bytes()),
            Refused::Palette,
            Some(ReadSeed::PaletteUnchecked),
        ),
        case(
            "palette over 256",
            Picture,
            set(paletted(), 28, &257u32.to_le_bytes()),
            Refused::Palette,
            Some(ReadSeed::PaletteUnchecked),
        ),
        case(
            "palette body",
            Picture,
            short_palette,
            Refused::Length,
            None,
        ),
        case(
            "palette index",
            Picture,
            set(paletted(), 44 + 13, &[3]),
            Refused::Index,
            Some(ReadSeed::IndexUnchecked),
        ),
        case(
            "palette offset",
            Picture,
            far_palette,
            Refused::Length,
            None,
        ),
        case(
            "short",
            Picture,
            record::MAGIC.to_vec(),
            Refused::Short,
            None,
        ),
        case(
            "magic",
            Picture,
            set(grid(), 0, b"PNG!"),
            Refused::Magic,
            None,
        ),
        case("kind", Sound, grid(), Refused::Kind, None),
        case(
            "version",
            Picture,
            set(grid(), 5, &[1]),
            Refused::Version,
            Some(ReadSeed::VersionUnchecked),
        ),
        case(
            "sampling",
            Picture,
            set(grid(), 6, &[2]),
            Refused::Field,
            None,
        ),
        case(
            "zero width",
            Picture,
            set(grid(), 8, &[0; 4]),
            Refused::Empty,
            None,
        ),
        case(
            "overflow",
            Picture,
            set(grid(), 8, &huge),
            Refused::Overflow,
            Some(ReadSeed::WrappingSize),
        ),
        case(
            "palette decoded overflow",
            Picture,
            set(paletted(), 8, &decoded),
            Refused::Overflow,
            Some(ReadSeed::DecodedSizeUnchecked),
        ),
        case(
            "truncated",
            Picture,
            truncated,
            Refused::Length,
            Some(ReadSeed::LengthUnchecked),
        ),
        case(
            "trailing",
            Picture,
            [grid(), vec![0]].concat(),
            Refused::Length,
            None,
        ),
        case(
            "grid",
            Picture,
            set(grid(), 20, &3u32.to_le_bytes()),
            Refused::Grid,
            None,
        ),
        case(
            "rect outside",
            Picture,
            set(named(), 28 + 32 + 8, &30u32.to_le_bytes()),
            Refused::Rect,
            Some(ReadSeed::RectsUnchecked),
        ),
        case(
            "empty rect",
            Picture,
            set(named(), 28 + 16, &[0; 4]),
            Refused::Rect,
            Some(ReadSeed::RectsUnchecked),
        ),
        case(
            "channels",
            Sound,
            set(stereo(), 6, &[3]),
            Refused::Field,
            None,
        ),
        case(
            "odd samples",
            Sound,
            set(stereo(), 12, &5u32.to_le_bytes())[..26].to_vec(),
            Refused::Samples,
            Some(ReadSeed::ChannelsUnchecked),
        ),
        case(
            "sound overflow",
            Sound,
            set(stereo(), 12, &0xffff_fffeu32.to_le_bytes()),
            Refused::Length,
            None,
        ),
        case(
            "catalogue order",
            Catalogue,
            swapped,
            Refused::Order,
            Some(ReadSeed::OrderUnchecked),
        ),
        case(
            "catalogue place",
            Catalogue,
            set(catalogue(), row(1) + 40, &40u32.to_le_bytes()),
            Refused::Place,
            Some(ReadSeed::PlaceUnchecked),
        ),
        case(
            "catalogue pool",
            Catalogue,
            set(catalogue(), row(0) + 36, &1u32.to_le_bytes()),
            Refused::Place,
            Some(ReadSeed::PlaceUnchecked),
        ),
        case(
            "catalogue rows",
            Catalogue,
            set(catalogue(), 8, &u32::MAX.to_le_bytes()),
            Refused::Length,
            Some(ReadSeed::LengthUnchecked),
        ),
        case(
            "catalogue rect",
            Catalogue,
            set(catalogue(), row(3) + 8, &60u32.to_le_bytes()),
            Refused::Rect,
            None,
        ),
        case(
            "catalogue decoded overflow",
            Catalogue,
            set(
                set(
                    set(catalogue(), 16, &u32::MAX.to_le_bytes()),
                    row(0) + 48,
                    &(1u32 << 31).to_le_bytes(),
                ),
                row(0) + 52,
                &(1u32 << 31).to_le_bytes(),
            ),
            Refused::Overflow,
            Some(ReadSeed::DecodedSizeUnchecked),
        ),
        case(
            "catalogue arrival capacity",
            Catalogue,
            set(
                set(
                    set(
                        set(
                            set(catalogue(), 16, &u32::MAX.to_le_bytes()),
                            row(0) + 32,
                            &[0],
                        ),
                        row(0) + 48,
                        &536_870_912u32.to_le_bytes(),
                    ),
                    row(0) + 52,
                    &1u32.to_le_bytes(),
                ),
                row(0) + 56,
                &[1, 0, 0, 0, 1, 0, 0, 0],
            ),
            Refused::Overflow,
            Some(ReadSeed::DecodedSizeUnchecked),
        ),
    ]
}

/// Every row of a picture, as a host reads them.
pub fn rows(p: record::PictureRecord) -> Result<(), Refused> {
    p.pixels_into(&mut vec![0; p.pixel_bytes()])
}

/// What the reader a game links gives for `bytes`: a picture's header and
/// every row.
pub fn read(what: What, bytes: &[u8]) -> Result<(), Refused> {
    match what {
        What::Picture => record::picture(bytes).and_then(rows),
        What::Sound => record::sound(bytes).map(drop),
        What::Catalogue => Catalogue::read(bytes).map(drop),
    }
}

/// Every case's name and code, as one hash: the same natively and as wasm.
pub fn verdicts() -> u64 {
    let mut text = Vec::new();
    for c in cases() {
        let code = match read(c.what, &c.bytes) {
            Ok(()) => "read",
            Err(e) => e.code(),
        };
        text.extend_from_slice(c.name.as_bytes());
        text.extend_from_slice(code.as_bytes());
    }
    exact_game_core::data::fnv1a(&text)
}
