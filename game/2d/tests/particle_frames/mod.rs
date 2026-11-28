//! Explicit rectangles and file frames use the sprite's region resolution.
use super::*;
use exact_game_2d::{write_rows, Atlas};
use exact_game_asset::{
    catalogue, record, Arrival, Cells, Entry, Kind, Picture, Place, Sampling, Shelf, Texture, START,
};
use exact_game_fx::{Effect, Frame as Cell};
use exact_gpu_device::{Handle, PresentTarget};

const COLOURS: [[u8; 4]; 3] = [[240, 20, 70, 255], [20, 230, 80, 255], [30, 80, 250, 255]];
const FILE: &[Cell] = &[
    Cell::Picture {
        picture: Picture(42),
        frame: 2,
    },
    Cell::Picture {
        picture: Picture(42),
        frame: 0,
    },
    Cell::Picture {
        picture: Picture(42),
        frame: 1,
    },
];
mod rectangle {
    use super::*;
    exact_game_fx::effects! { hz: 60; pub BURST = Effect::burst(1).life(12).size(2.0, 2.0).frames(&[Cell::Rect([4, 0, 4, 4])]); }
}
mod file {
    use super::*;
    exact_game_fx::effects! { hz: 60; pub BURST = Effect::burst(1).life(12).size(2.0, 2.0).frames(FILE); }
}
mod short {
    use super::*;
    exact_game_fx::effects! { hz: 60; pub BURST = Effect::burst(1).life(1).size(2.0, 2.0).frames(FILE); }
}

#[derive(Clone, Copy, Data)]
struct Card;
components! { saved: [Card], }
struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list()).list(exact_game_fx::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Card, Transform(Pose::IDENTITY)));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Card>(w, |_, _, out| {
            out.look(Emit::burst(Id(0)));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(8.0)));
    }
}

pub(super) fn frames(seed: bool) -> Vec<(Frame, Frame, Vec<u8>)> {
    let _ = (rectangle::BURST, file::BURST, short::BURST);
    let mut cases = Vec::new();
    let side = if std::env::var_os("PARTICLE_EVIDENCE").is_some() {
        640
    } else {
        64
    };
    for (mode, tick, phase, colour) in [
        (0, 1, 1.0, 1),
        (1, 1, 0.0, 2),
        (1, 5, 0.0, 0),
        (1, 9, 0.0, 1),
        (2, 1, 0.0, 2),
        (2, 1, 0.5, 0),
        (2, 1, 0.875, 1),
        (3, 1, 0.0, 2),
        (3, 5, 0.0, 0),
        (3, 9, 0.0, 1),
    ] {
        let atlas = Atlas::flat(4, 3, &COLOURS);
        let shelf = Shelf::default();
        let data = record::write_picture(
            [12, 4],
            Sampling::Nearest,
            0,
            record::Cut::Grid { cols: 3, rows: 1 },
            &atlas_bytes(),
        );
        let mut hash = data::Hasher::new();
        hash.bytes(&data);
        let digest = hash.finish();
        let entry = Entry {
            handle: 42,
            digest,
            group: START,
            bytes: data.len() as u32,
            kind: Kind::Picture,
            place: if mode == 3 {
                Place::Nearest
            } else {
                Place::Own
            },
            sampling: Sampling::Nearest,
            border: 0,
            layer: if mode == 3 { 0 } else { u32::MAX },
            origin: [0, 0],
            size: [12, 4],
            cells: Cells::Grid([3, 1]),
            keepers: u32::from(mode != 3),
        };
        let mut arrival = Arrival::begin(
            &shelf,
            catalogue::write(12, [u32::from(mode == 3), 0], &[entry], &[]),
            4096,
        )
        .unwrap();
        arrival.record(digest, data).unwrap();
        let sprites = if mode == 0 {
            Sprites::new(atlas)
        } else if mode == 3 {
            Sprites::new(atlas).pictures(&shelf)
        } else {
            Sprites::kept(&shelf, Texture(42))
        };
        let effects = match mode {
            0 => rectangle::EFFECTS,
            1 | 3 => file::EFFECTS,
            _ => short::EFFECTS,
        };
        let mut r = new_renderer(sprites.particles(effects), 1);
        while !arrival
            .step(&mut |target, rect, bytes| write_rows(&mut r, target, rect, bytes))
            .unwrap()
        {}
        let mut s = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
        let mut v = view(side, side, 1.0);
        r.advance(&mut s, &mut [&mut v], tick, &Settings::default());
        let mut frame = r.frame(
            &s,
            &v,
            phase,
            PresentTarget::SharedTexture(Handle::new(0, 1)),
        );
        if seed {
            for command in &mut frame.commands {
                if let Command::CreateShaderModule(_, range, _) = command {
                    let text = std::str::from_utf8(
                        &frame.bytes[range.offset as usize..(range.offset + range.length) as usize],
                    )
                    .unwrap();
                    let broken = text.replace("+ particle.frame", "+ 0u");
                    *range = exact_gpu_device::ByteRange {
                        offset: frame.bytes.len() as u32,
                        length: broken.len() as u32,
                    };
                    frame.bytes.extend(broken.bytes());
                }
            }
        }
        frame.commands.pop();
        frame.commands.push(Command::ReadTexture {
            texture: Handle::new(0, 1),
            into: 1,
        });
        let pixels = (0..side)
            .flat_map(|y| {
                (0..side).flat_map(move |x| {
                    if (side * 3 / 8..side * 5 / 8).contains(&x)
                        && (side * 3 / 8..side * 5 / 8).contains(&y)
                    {
                        COLOURS[colour]
                    } else {
                        [0, 0, 0, 255]
                    }
                })
            })
            .collect();
        cases.push((make_target(0, 1, [side, side]), frame, pixels));
    }
    cases
}
fn atlas_bytes() -> Vec<u8> {
    (0..4)
        .flat_map(|_| COLOURS.into_iter().flat_map(|colour| colour.repeat(4)))
        .collect()
}
