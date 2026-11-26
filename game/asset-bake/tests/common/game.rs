//! A generated game's assets: `n` pictures in four groups and both samplings,
//! some cut by a grid, some by named rectangles, some tiles, and a sound every
//! tenth, each declared, some asking facts. A function of `n` and of the one
//! picture `changed` repaints.

#![allow(dead_code)]

use super::encode::{rgba_png, wav};
use exact_game_asset_bake::{Baked, Inputs, Named};
use exact_game_core::authoring::Asset;
use exact_game_core::data::Hasher;

/// A picture `w` by `h` whose pixels are a function of `seed`, its corners clear.
pub fn picture(w: u32, h: u32, seed: u32) -> Vec<u8> {
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let v = x.wrapping_mul(31) ^ y.wrapping_mul(17) ^ seed.wrapping_mul(2_654_435_761);
            let clear = (x == 0 || x == w - 1) && (y == 0 || y == h - 1);
            rgba.extend([
                v as u8,
                (v >> 8) as u8,
                (v >> 16) as u8,
                if clear { 0 } else { 255 },
            ]);
        }
    }
    rgba_png(w, h, &rgba)
}

pub fn declared(path: &str, kind: u8, facts: &[&str], line: u32) -> Asset {
    Asset {
        name: format!("A{line}"),
        kind,
        code: false,
        path: path.into(),
        facts: facts.iter().map(|f| f.to_string()).collect(),
        file: "src/assets.rs".into(),
        line,
    }
}

pub fn game(n: usize, changed: Option<usize>) -> Inputs {
    let mut files = vec![(
        "manifest".to_string(),
        b"layer 128\n// the default filter\nfilter linear\n".to_vec(),
    )];
    let mut assets = Vec::new();
    for i in 0..n {
        let path = format!("art/p{i:04}.png");
        let seed = i as u32 + u32::from(changed == Some(i));
        files.push((path.clone(), picture(16, 8, seed)));
        let settings = match i % 4 {
            0 => "grid 2 1\n".to_string(),
            1 => "filter nearest\ngroup \"camp\"\n".into(),
            2 => "rect \"a\" 0 0 8 8 pivot 4 7\nrect \"b\" 8 0 8 8\ngroup \"night\"\n".into(),
            _ => "tiles\ngrid 2 1\n".into(),
        };
        files.push((format!("{path}.import"), settings.into_bytes()));
        let facts: &[&str] = if i % 5 == 0 { &["frames", "size"] } else { &[] };
        // A picture kept whole is its producer's own texture, declared so.
        let kind = [1, 4][usize::from(i % 4 == 3)];
        assets.push(declared(&path, kind, facts, 10 + i as u32));
        if i % 10 == 0 {
            let path = format!("sfx/s{i:04}.wav");
            let data: Vec<u8> = (0..64).map(|j| (i + j) as u8).collect();
            files.push((path.clone(), wav(1, 1, 8_000, 16, &data)));
            assets.push(declared(&path, 2, &["ticks"], 5_000 + i as u32));
        }
    }
    files.sort();
    Inputs {
        root: "assets".into(),
        files,
        declared: assets,
        named: Vec::<Named>::new(),
        hz: 60,
    }
}

/// The hash of everything a bake writes: what `tests/laws.rs` pins natively and
/// `--example asset_bake_wasm` gives as wasm.
pub fn outputs(b: &Baked) -> u64 {
    let mut h = Hasher::new();
    for part in [&b.catalogue[..], &b.facts, b.paths.as_bytes()] {
        h.bytes(part);
    }
    b.records.iter().for_each(|(_, r)| h.bytes(r));
    h.finish()
}
