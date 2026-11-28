//! A pending frame is resolved by the same producer after file arrival.
use super::*;
use exact_game_2d::write_rows;
use exact_game_asset::{
    catalogue, record, Arrival, Cells, Entry, Kind, Picture, Place, Sampling, Shelf, Texture, START,
};
use exact_game_fx::{Effect, Frame as PictureFrame};
use exact_gpu_device::{Handle, PresentTarget};

#[derive(Clone, Copy, Data)]
struct Card;
components! { saved: [Card], }
pub(super) struct Pair;
impl Game for Pair {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_fx::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Card, Transform(at(-2.0, 0.0, 0.0))));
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

pub(super) fn frames(seed: u8, before: bool) -> Vec<(Frame, Frame, Vec<u8>)> {
    let colour = [12, 230, 60, 255];
    let mut cases = Vec::new();
    for (kept, count) in [(false, 1), (false, 8), (true, 1), (true, 8)] {
        let data = record::write_picture(
            [4, 4],
            Sampling::Nearest,
            0,
            record::Cut::Grid { cols: 1, rows: 1 },
            &colour.repeat(16),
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
            place: if kept { Place::Own } else { Place::Nearest },
            sampling: Sampling::Nearest,
            border: 0,
            layer: if kept { u32::MAX } else { 0 },
            origin: [0, 0],
            size: [4, 4],
            cells: Cells::Grid([1, 1]),
            keepers: u32::from(kept),
        };
        let shelf = Shelf::default();
        let mut arrival = Arrival::begin(
            &shelf,
            catalogue::write(4, [u32::from(!kept), 0], &[entry], &[]),
            4096,
        )
        .unwrap();
        let sprites = if kept {
            Sprites::kept(&shelf, Texture(42))
        } else {
            Sprites::without_atlas().pictures(&shelf)
        };
        const FRAMES: [PictureFrame; 8] = [PictureFrame::Picture {
            picture: Picture(42),
            frame: 0,
        }; 8];
        let rows = [Named::new(
            "late-frame",
            Effect::burst(1)
                .life(12)
                .size(2.0, 2.0)
                .frames(&FRAMES[..count])
                .definition(),
        )];
        let mut sprites = sprites.particles_reported_with(&rows, Default::default());
        inject(
            &mut sprites,
            (seed == 3).then_some(exact_game_2d::Fault2d::ArrivalAsleep),
        );
        let mut r = new_renderer(sprites, 1);
        let mut s = Sim::new::<Pair>((), 1, Identity::default()).unwrap();
        let mut v = view(64, 64, 1.0);
        r.advance(&mut s, &mut [&mut v], 0, &Settings::default());
        #[cfg(target_arch = "wasm32")]
        assert_eq!(
            r.pending_scopes(0),
            vec![None],
            "file picture waits on its shelf"
        );
        #[cfg(debug_assertions)]
        let initial = r.counters();
        if !before {
            arrival.record(digest, data).unwrap();
            while !arrival
                .step(&mut |target, rect, bytes| write_rows(&mut r, target, rect, bytes))
                .unwrap()
            {}
        }
        r.sync(&s, &[&v]);
        #[cfg(target_arch = "wasm32")]
        assert_eq!(
            r.pending_scopes(0).is_empty(),
            !before,
            "arrival retires its shelf wait"
        );
        #[cfg(debug_assertions)]
        assert_eq!(
            r.counters().payloads_written - initial.payloads_written,
            if before { 0 } else { count as u64 },
            "arrival alone resolves each pending frame once"
        );
        #[cfg(debug_assertions)]
        let resolved = r.counters();
        for _ in 0..8 {
            r.sync(&s, &[&v]);
        }
        #[cfg(debug_assertions)]
        assert_eq!(
            r.counters().payloads_written,
            resolved.payloads_written,
            "no resolution after arrival sync"
        );
        assert_eq!(s.tick(), Tick(0));
        let report = r.report(&s, &v, 1.0);
        assert_eq!(
            report.seen.len(),
            if before && !cfg!(debug_assertions) {
                0
            } else {
                1
            },
            "pending report follows the picture"
        );
        if before && cfg!(debug_assertions) {
            assert!(
                report
                    .seen
                    .iter()
                    .all(|r| r.placed.tint == [255, 0, 255, 255]),
                "pending placeholder tint"
            );
        }
        if !before {
            assert_eq!(
                report.seen[0].placed.tint, [255; 4],
                "arrived report has no placeholder"
            );
            assert_eq!(report.particles.as_deref().unwrap_or_default().len(), 1);
        }
        let mut frame = r.frame(&s, &v, 1.0, PresentTarget::SharedTexture(Handle::new(0, 1)));
        if seed == 1 || seed == 2 {
            for command in &mut frame.commands {
                if let Command::CreateShaderModule(_, range, _) = command {
                    let text = std::str::from_utf8(
                        &frame.bytes[range.offset as usize..(range.offset + range.length) as usize],
                    )
                    .unwrap();
                    let broken = if seed == 1 {
                        text.replace("out.meta_word = fx_word(f, 11u);", "out.meta_word = 15u;")
                    } else {
                        text.replace("if out.meta_word == 13u", "if out.meta_word == 99u")
                    };
                    assert_ne!(text, broken, "late-frame seed matched nothing");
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
        let pixels = (0..64)
            .flat_map(|y| {
                (0..64).flat_map(move |x| {
                    if (24..40).contains(&y) && (8..24).contains(&x) {
                        if !before {
                            colour
                        } else if cfg!(debug_assertions) {
                            [255, 0, 255, 255]
                        } else {
                            [0, 0, 0, 255]
                        }
                    } else {
                        [0, 0, 0, 255]
                    }
                })
            })
            .collect();
        cases.push((make_target(0, 1, [64, 64]), frame, pixels));
    }
    cases
}
