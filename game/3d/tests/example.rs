//! The example drawn on this machine's adapter: its first picture against the one
//! kept (`example.hex`), within LLP 1183 D14's band. With `LIT3D_RECORD` set, it
//! writes its encoded frames and pictures there for the page's comparison; with
//! `LIT3D_KEEP`, it keeps its first picture as the reference.
#![cfg(not(target_arch = "wasm32"))]
mod device;
mod scene;

use exact_gpu_device::Frame;

/// The largest difference of a channel between two pictures of one frame.
const BAND: u8 = 2;
const KEPT: &str = include_str!("example.hex");

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    let digit = |d: u8| (d as char).to_digit(16).unwrap() as u8;
    digits
        .chunks(2)
        .map(|p| digit(p[0]) << 4 | digit(p[1]))
        .collect()
}

/// How far a picture is from the kept one, by the largest channel difference.
fn from_kept(picture: &[u8]) -> u8 {
    let kept = unhex(KEPT);
    assert_eq!(kept.len(), picture.len(), "the kept picture's size");
    let pixels = picture.iter().zip(&kept);
    pixels.map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

fn pictures(frames: &[Frame]) -> Option<Vec<Vec<u8>>> {
    let mut gpu = device::device()?;
    Some(device::draw(&mut gpu, frames))
}

#[test]
fn the_example_is_its_kept_picture() {
    let frames = scene::frames();
    let Some(pictures) = pictures(&frames) else {
        return eprintln!("not run: no adapter");
    };
    assert_eq!(pictures.len(), 2);
    if std::env::var_os("LIT3D_KEEP").is_some() {
        let lines: Vec<String> = pictures[0].chunks(48).map(hex).collect();
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/example.hex");
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }
    if let Ok(path) = std::env::var("LIT3D_RECORD") {
        let rows: Vec<String> = frames
            .iter()
            .zip(&pictures)
            .map(|(frame, picture)| {
                let frame = hex(&exact_gpu_device::encode(frame));
                format!("{{\"frame\":\"{frame}\",\"picture\":\"{}\"}}", hex(picture))
            })
            .collect();
        std::fs::write(path, format!("[{}]", rows.join(","))).unwrap();
    }
    let band = from_kept(&pictures[0]);
    assert!(
        band <= BAND,
        "the first picture is {band} from the kept one"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_shading_change_is_refused_by_the_kept_picture() {
    let mut solids = scene::solids();
    solids.inject(exact_game_3d::SolidsFault::SkyLinear);
    let Some(pictures) = pictures(&scene::frames_with(solids)) else {
        return;
    };
    let band = from_kept(&pictures[0]);
    eprintln!("seeded: the first picture is {band} from the kept one");
    assert!(band > BAND);
}

/// The frames a host draws, the same from one build to the next: two builds of
/// the example agree byte for byte.
#[test]
fn the_example_frames_are_a_function_of_the_example() {
    let encode = |frames: Vec<Frame>| frames.iter().map(exact_gpu_device::encode).collect();
    let (a, b): (Vec<Vec<u8>>, Vec<Vec<u8>>) = (encode(scene::frames()), encode(scene::frames()));
    assert_eq!(a, b);
}
