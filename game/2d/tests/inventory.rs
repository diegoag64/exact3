//! Numeric fixture geometry and raster rows at their original sizes.
#![cfg(all(debug_assertions, not(target_arch = "wasm32")))]
mod common;
use common::*;
use exact_game_2d::*;
use exact_game_core::*;
use exact_game_render_core::Place;
use exact_gpu_device::Device;

fn sample(index: u8) -> (&'static str, Number, math::Vec2, [u32; 2], f32) {
    let white = [255; 4];
    let (name, number, x, y, pixels, height) = match index {
        0 => (
            "score",
            Number::new(0, 0.7, white),
            7.5,
            5.6,
            [640, 360],
            13.0,
        ),
        1 => (
            "clock",
            Number::new(180, 0.7, white).minutes_seconds(true),
            -7.5,
            5.6,
            [640, 360],
            13.0,
        ),
        2 => (
            "guide-counter",
            Number::new(0, 0.3, white),
            -1.0,
            1.0,
            [640, 360],
            6.0,
        ),
        3 => (
            "drawing-baseline",
            Number::new(0, 0.44, white),
            1.6,
            0.0,
            [400, 200],
            2.0,
        ),
        4 => (
            "counter-report/gpu",
            Number::new(-1204, 0.875, white),
            0.0,
            0.0,
            [256, 256],
            16.0,
        ),
        5 => (
            "repeat",
            Number::new(-10, 0.75, white).digits(3),
            0.0,
            4.0,
            [256, 256],
            16.0,
        ),
        6 => (
            "link-independent",
            Number::new(-125, 0.875, white)
                .digits(6)
                .zero_pad(true)
                .decimals(1)
                .percent(true)
                .minutes_seconds(true),
            0.0,
            0.0,
            [256, 256],
            16.0,
        ),
        7 => (
            "refused-sync",
            Number::new(7, 1.0, white),
            0.0,
            0.0,
            [64, 64],
            16.0,
        ),
        8 => (
            "refused-sync-resized",
            Number::new(7, 2.0, white),
            0.0,
            0.0,
            [64, 64],
            16.0,
        ),
        9 => (
            "field-initial",
            Number::new(-12, 7.0, white)
                .digits(4)
                .decimals(2)
                .percent(true),
            0.0,
            0.0,
            [256, 256],
            64.0,
        ),
        10 => (
            "field-changed",
            Number::new(1256, 8.0, white)
                .digits(6)
                .zero_pad(true)
                .decimals(1)
                .minutes_seconds(true),
            0.0,
            0.0,
            [256, 256],
            64.0,
        ),
        11 => (
            "fixes-digits",
            Number::new(0, 1.0, white).digits(4),
            0.0,
            65536.0,
            [128, 128],
            16.0,
        ),
        12 => (
            "fixes-percent",
            Number::new(0, 1.0, white).decimals(2).percent(true),
            0.0,
            65536.0,
            [128, 128],
            16.0,
        ),
        _ => (
            "fixes-clock",
            Number::new(0, 1.0, white).decimals(1).minutes_seconds(true),
            0.0,
            65536.0,
            [128, 128],
            16.0,
        ),
    };
    (name, number, math::Vec2::new(x, y), pixels, height)
}
#[derive(Clone, Copy, Data)]
struct Case(u8);
components! { resources: [Case], }
struct Scene;
impl Game for Scene {
    type Args = u8;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, index: &u8) {
        w.insert_resource(Case(*index));
    }
    fn tick(_: &mut World, _: &Input, _: &u8) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let (_, number, anchor, _, _) = sample(out.resource::<Case>(w).0);
            out.instance("number")
                .look(number)
                .look(Place(at(anchor.x, anchor.y, 0.0)));
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(
            math::Pose::IDENTITY,
            Lens::orthographic(sample(w.resource::<Case>().0).4),
        ));
    }
}
#[test]
fn numeric_fixture_rectangles_and_rows() {
    for index in 0..14 {
        let mut device = gpu::open("numeric fixture inventory").expect("an adapter");
        let (name, _, _, size, _) = sample(index);
        gpu::attach(&mut device, index as u32, size).unwrap();
        let mut sim = Sim::new::<Scene>(index, 0, Identity::default()).unwrap();
        let mut renderer = new_renderer(Sprites::without_atlas().numbers(), index as u64 + 1);
        let mut view = view(size[0], size[1], 1.0);
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        let mut rect = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for seen in renderer
            .report(&sim, &view, 1.0)
            .seen
            .iter()
            .filter_map(describe)
        {
            rect = [
                rect[0].min(seen.rect[0]),
                rect[1].min(seen.rect[1]),
                rect[2].max(seen.rect[2]),
                rect[3].max(seen.rect[3]),
            ];
        }
        let frame = renderer.frame(&sim, &view, 1.0, target(index as u32, device.generation()));
        let pixels = gpu::draw(&mut device, frame, index as u32).unwrap();
        let rows: Vec<_> = pixels
            .chunks_exact(size[0] as usize)
            .enumerate()
            .filter(|(_, row)| row.contains(&[255; 4]))
            .map(|(y, _)| y)
            .collect();
        eprintln!(
            "{name}: rect {rect:?}; cap/baseline {:?}/{:?}",
            rows.first(),
            rows.last()
        );
        if index < 11 {
            assert!(!rows.is_empty(), "{name} must draw");
        }
    }
}
