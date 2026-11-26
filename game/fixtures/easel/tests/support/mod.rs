//! What the example's checks of pictures share: a PNG writer, a bake into a
//! directory of the test's own, and a session drawn on this machine's adapter.

#![allow(dead_code)]

use exact_game_asset_bake::{bake_dir, Named, Report, Seeds};
use exact_game_core::authoring::{describe, Declared};
use exact_game_core::Game;
use exact_game_native::{Display, Gpu, Shown, Start, VIEW};
use exact_gpu_device::Frame;
use std::path::PathBuf;

/// A PNG of `rgba` pixels, its rows unfiltered in stored deflate blocks.
pub fn png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    use exact_game_asset_bake::{inflate::adler32, png::crc32};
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
        out.extend(crc32(&[kind, &data]).to_be_bytes());
    }
    out
}

/// Pixels each of their own colour, opaque, so a texel's place shows.
pub fn pixels(w: u32, h: u32) -> Vec<u8> {
    (0..w * h)
        .flat_map(|i| {
            [
                (i * 53 % 256) as u8,
                (i * 97 % 256) as u8,
                255 - i as u8,
                255,
            ]
        })
        .collect()
}

/// A fresh directory of the test's own under the system's temporary one.
pub fn temp(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("easel-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("a directory");
    root
}

/// `files` written into an `assets` directory of `tag`'s, and baked for `G`
/// with `declared` and the handles `named` as a scene would name them: the
/// directory the bake wrote, and its report.
pub fn bake<G: Game>(
    tag: &str,
    files: &[(&str, Vec<u8>)],
    declared: &[Declared],
    named: Vec<Named>,
    seeds: Seeds,
) -> Result<(PathBuf, Report), Vec<String>> {
    let root = temp(tag);
    let (assets, out) = (root.join("assets"), root.join("out"));
    std::fs::create_dir_all(&assets).expect("a directory");
    for (name, bytes) in files {
        let path = assets.join(name);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
        std::fs::write(path, bytes).expect("a file");
    }
    let mut d = describe::<G, ()>().expect("a description");
    d.declare(declared);
    let report = bake_dir(&assets, &out, d.assets, named, d.hz, seeds)?;
    Ok((out, report))
}

/// A session of `start` arrived on this machine's adapter, `side` pixels
/// square: what its first frame draws, and every frame the device was given.
/// None where there is no adapter.
pub fn drawn<G: Game>(start: Start<G>, side: u32) -> Option<(Vec<u8>, Vec<Frame>)> {
    let mut gpu = Gpu::offscreen([side; 2]).ok()?;
    let mut s = start.session(None).expect("a session");
    s.attach(VIEW, [side as f32; 2], 1.0).expect("a view");
    let mut frames = vec![];
    while !s.arrived() {
        s.advance(0).expect("a step");
        let upload = s.upload().expect("an upload");
        frames.push(upload.clone());
        gpu.show(upload, false).expect("shown");
    }
    let frame = s.frame(VIEW, 1.0).expect("a frame").0;
    frames.push(frame.clone());
    match gpu.show(frame, true) {
        Ok(Shown::Done(Some(picture))) => Some((picture, frames)),
        other => panic!("no picture: {other:?}"),
    }
}

/// Whether this machine has an adapter; a check that needs one and has none
/// says so.
pub fn adapter(test: &str) -> bool {
    let found = Gpu::offscreen([4, 4]).is_ok();
    if !found {
        eprintln!("NOT RUN: {test}: this machine has no adapter");
    }
    found
}

/// What `run` panics with, or none.
pub fn refused(run: impl FnOnce()) -> Option<String> {
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
    let payload = caught.err()?;
    let text = payload.downcast_ref::<String>().cloned();
    Some(
        text.or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default(),
    )
}

/// What a development build's placeholder draws: a rectangle of its tint.
pub const MAGENTA: [u8; 4] = [255, 0, 255, 255];

/// Whether the rectangle `[x, y, width, height]` of a picture `side` pixels
/// square is drawn as the placeholder: magenta at every pixel in a
/// development build, and in a delivery nothing, the colour of the picture's
/// first pixel (where nothing is drawn). The first pixel otherwise, if any.
pub fn placeholder(picture: &[u8], side: u32, [x, y, w, h]: [u32; 4]) -> Result<(), String> {
    let empty: [u8; 4] = picture[..4].try_into().expect("a pixel");
    let want = if cfg!(debug_assertions) {
        MAGENTA
    } else {
        empty
    };
    for py in y..y + h {
        for px in x..x + w {
            let at = ((py * side + px) * 4) as usize;
            let found: [u8; 4] = picture[at..at + 4].try_into().expect("a pixel");
            if found != want {
                return Err(format!("[{px}, {py}] is {found:?}, not {want:?}"));
            }
        }
    }
    Ok(())
}

/// The bytes of every texture the device was asked to make that a shader
/// samples and nothing draws into.
pub fn sampled(frames: &[Frame]) -> u64 {
    use exact_gpu_device::{Command, TextureUsage};
    let made = frames.iter().flat_map(|f| &f.commands);
    let sampled = made.filter_map(|c| match c {
        Command::CreateTexture(_, d)
            if d.usage.contains(TextureUsage::TEXTURE_BINDING)
                && !d.usage.contains(TextureUsage::RENDER_ATTACHMENT) =>
        {
            Some(u64::from(
                d.size.width * d.size.height * 4 * d.layers.max(1),
            ))
        }
        _ => None,
    });
    sampled.sum()
}

/// The GPU bytes the bake's ledger counts for pictures.
pub fn ledger_gpu(ledger: &str) -> u64 {
    let line = ledger.lines().find(|l| l.contains("kind picture:"));
    let line = line.unwrap_or_else(|| panic!("no picture line: {ledger}"));
    line.rsplit("gpu ")
        .next()
        .and_then(|n| n.trim().parse().ok())
        .expect("gpu bytes")
}
