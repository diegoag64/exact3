//! Easel: a picture from a file, drawn by handle (LLP 1183.006 §6 step 2). A keeper
//! sheet of four frames is in `assets/art/keeper.png`, declared once below with the
//! fact a tick reads; the bake writes its record, the catalogue and the facts;
//! the page and the window fetch them, and the keeper turns through the frames
//! the bake counted, one every `every` ticks.

#![forbid(unsafe_code)]

use exact_game_2d::{Atlas, Blend, Sprite, Sprites};
use exact_game_asset::{assets, Facts, Picture, Shelf};
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::{
    components, Camera, Data, Game, Identity, Input, Lens, Present, Read, Registration, Settings,
    Transform, ViewTick, World,
};
use exact_game_render_core::Renderer;
use exact_game_web::WebGame;
use exact_game_web_pictures::Pictured;

assets! {
    pub KEEPER: Picture = "art/keeper.png", facts(frames);
}

/// The keeper's frame of its sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Keeper {
    pub frame: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub struct Args {
    /// Ticks a frame is shown.
    pub every: u32,
}

impl Default for Args {
    fn default() -> Args {
        Args { every: 8 }
    }
}

components! {
    saved: [Keeper],
}

pub struct Easel;

impl Game for Easel {
    type Args = Args;

    fn registration() -> Registration {
        let registration = Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list());
        exact_game_asset::register(registration)
    }

    fn setup(w: &mut World, _: &Args) {
        w.spawn((Keeper::default(), Transform(Pose::IDENTITY)));
    }

    fn tick(w: &mut World, _: &Input, args: &Args) {
        if !(w.tick().0 + 1).is_multiple_of(u64::from(args.every.max(1))) {
            return;
        }
        let frames = w.resource::<Facts>().frames(KEEPER);
        let keepers: Vec<_> = w.query::<&Keeper>().iter().map(|(e, _)| e).collect();
        for e in keepers {
            let mut k = w.require_mut::<Keeper>(e);
            k.frame = (k.frame + 1) % frames.max(1);
        }
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Keeper>(w, |_, keeper, out| {
            let sprite = Sprite::of(KEEPER).frame(keeper.frame);
            out.look(sprite.size(Vec2::splat(4.0)).blend(Blend::Alpha));
        });
    }

    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(6.0)));
    }
}

/// The game's identity (LLP 1183.000 F7): the number of its logic. Its facts
/// are content its saves name by digest.
pub const IDENTITY: Identity = Identity {
    logic: 0x6561_7365_6c01,
    content: 0,
};

/// What draws the keeper: sprites from the pictures `shelf` places.
pub fn pictures(renderer: &mut Renderer, shelf: &Shelf) {
    renderer.add(Sprites::new(Atlas::flat(4, 1, &[[255; 4]])).pictures(shelf));
}

impl WebGame for Easel {
    fn producers(_: &mut Renderer) {}
    fn identity() -> Identity {
        IDENTITY
    }
}

impl Pictured for Easel {
    fn pictures(renderer: &mut Renderer, shelf: &Shelf) {
        pictures(renderer, shelf);
    }
}

exact_game_web::export!(Easel, supplied);
exact_game_web_pictures::export!(Easel);

/// The window: the keeper drawn from what the bake wrote into `baked`.
#[cfg(not(target_arch = "wasm32"))]
pub fn window(baked: std::path::PathBuf) -> exact_game_native::Options<Easel> {
    let start = exact_game_native::Start::new(IDENTITY, Args::default()).pictures(baked, pictures);
    exact_game_native::Options {
        title: "Easel",
        start,
        bindings: None,
        size: [320.0, 320.0],
    }
}

/// What the bake wrote, broken as a host must refuse it (LLP 1183.006 §3 law 9,
/// on both hosts): each case a copy of a baked directory with its one record
/// broken, and the code the refusal carries.
#[cfg(not(target_arch = "wasm32"))]
pub mod hostile {
    use exact_game_core::data::Hasher;
    use std::path::Path;

    /// The cases, each by name with the code it is refused with: the last three
    /// a catalogue row that names the record and disagrees with it.
    pub const CASES: [(&str, &str); 7] = [
        ("digest", "E0835"),
        ("truncated", "E0835"),
        ("absent", "E0837"),
        ("version", "E0823"),
        ("bytes", "E0836"),
        ("border", "E0836"),
        ("grid", "E0836"),
    ];

    /// Replaces the `u32` at `at` of a catalogue row.
    fn put(catalogue: &mut [u8], row: usize, at: usize, value: u32) {
        catalogue[row + at..row + at + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Writes each case into `out/<name>`, from `baked`.
    pub fn write(baked: &Path, out: &Path) -> std::io::Result<()> {
        let catalogue = std::fs::read(baked.join("catalogue"))?;
        let record = std::fs::read_dir(baked.join("records"))?
            .next()
            .expect("a record")?;
        let (name, bytes) = (record.file_name(), std::fs::read(record.path())?);
        let digest = u64::from_str_radix(&name.to_string_lossy(), 16).expect("a digest");
        for (case, _) in CASES {
            let dir = out.join(case);
            std::fs::create_dir_all(dir.join("records"))?;
            for file in ["facts", "catalogue.paths"] {
                std::fs::copy(baked.join(file), dir.join(file))?;
            }
            let (mut catalogue, mut bytes) = (catalogue.clone(), bytes.clone());
            let mut named = digest;
            let row = catalogue.windows(8).position(|w| w == digest.to_le_bytes());
            let row = row.expect("the catalogue names the record") - 8;
            match case {
                "bytes" => put(&mut catalogue, row, 24, bytes.len() as u32 + 1),
                "border" => catalogue[row + 32] = 1,
                "grid" => put(&mut catalogue, row, 56, 2),
                "digest" => bytes[40] ^= 1,
                "truncated" => bytes.truncate(bytes.len() - 9),
                "version" => {
                    bytes[5] = 1;
                    let mut h = Hasher::new();
                    h.bytes(&bytes);
                    named = h.finish();
                    let at = catalogue.windows(8).position(|w| w == digest.to_le_bytes());
                    let at = at.expect("the catalogue names the record");
                    catalogue[at..at + 8].copy_from_slice(&named.to_le_bytes());
                }
                _ => {}
            }
            std::fs::write(dir.join("catalogue"), &catalogue)?;
            if case != "absent" {
                std::fs::write(dir.join(format!("records/{named:016x}")), &bytes)?;
            }
        }
        Ok(())
    }
}
