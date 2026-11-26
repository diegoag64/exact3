//! `hostile <baked> <out>`: writes each case of what a host must refuse
//! (`exact_game_easel::hostile`) into `<out>/<case>`, for the page's check;
//! and into `<out>/shrunk`, Easel's assets baked again with the tile atlas cut
//! to its first two cells, which a host must draw with the ground's other
//! tiles as the placeholder (LLP 1183.006 §3 law 9).

use exact_game_asset_bake::{bake_dir, inflate::adler32, png, Seeds};
use exact_game_core::authoring::describe;
use std::path::Path;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let [baked, out] = &argv[..] else {
        panic!("usage: hostile <baked> <out>");
    };
    exact_game_easel::hostile::write(baked.as_ref(), out.as_ref()).expect("the cases are written");
    shrunk(&Path::new(out).join("shrunk"));
}

/// A PNG of `rgba` pixels, its rows unfiltered in stored deflate blocks.
fn encode(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let raw: Vec<u8> = (rgba.chunks(w as usize * 4))
        .flat_map(|r| [&[0][..], r].concat())
        .collect();
    let mut z = vec![0x78, 0x01];
    let blocks = raw.chunks(65_535).collect::<Vec<_>>();
    for (i, b) in blocks.iter().enumerate() {
        let n = b.len() as u16;
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend(n.to_le_bytes().into_iter().chain((!n).to_le_bytes()));
        z.extend_from_slice(b);
    }
    z.extend(adler32(&raw).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let header = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    for (kind, data) in [(&b"IHDR"[..], header), (b"IDAT", z), (b"IEND", vec![])] {
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(kind);
        out.extend(&data);
        out.extend(png::crc32(&[kind, &data]).to_be_bytes());
    }
    out
}

/// Easel's assets, the tile atlas cut to its first two cells, baked into `out`.
fn shrunk(out: &Path) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let to = out.with_extension("assets");
    let _ = std::fs::remove_dir_all(&to);
    for dir in ["", "art"] {
        std::fs::create_dir_all(to.join(dir)).expect("a directory");
    }
    for file in std::fs::read_dir(from.join("art"))
        .expect("the art")
        .flatten()
    {
        std::fs::copy(file.path(), to.join("art").join(file.file_name())).expect("a copy");
    }
    std::fs::copy(from.join("manifest"), to.join("manifest")).expect("the manifest");
    let tiles = std::fs::read(from.join("art/tiles.png")).expect("the tiles");
    let tiles = png::decode(&tiles, Seeds::default()).expect("a picture");
    let (w, pitch) = (tiles.width / 2, tiles.width as usize * 4);
    let rows = tiles
        .rgba
        .chunks(pitch)
        .flat_map(|row| &row[..w as usize * 4]);
    let half: Vec<u8> = rows.copied().collect();
    std::fs::write(to.join("art/tiles.png"), encode(w, tiles.height, &half)).expect("written");
    std::fs::write(to.join("art/tiles.png.import"), b"tiles\ngrid 2 1\n").expect("written");
    let mut d = describe::<exact_game_easel::Easel, ()>().expect("a description");
    d.declare(exact_game_easel::ASSETS);
    let _ = std::fs::remove_dir_all(out);
    bake_dir(&to, out, d.assets, vec![], d.hz, Seeds::default()).expect("baked again");
}
