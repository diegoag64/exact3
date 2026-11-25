#![cfg(all(debug_assertions, not(target_arch = "wasm32")))]
mod common;
use common::*;
use exact_game_2d::*;
use exact_game_core::*;
use exact_game_render_core::Place;
use exact_gpu_device::Device;
struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            out.instance("text")
                .look(Text::new("00", 0.8, [255; 4]).alignment(Alignment::End))
                .look(Place(at(0.0, 0.0, 0.0)));
            out.instance("number")
                .look(Number::new(0, 0.8, [255; 4]).digits(2).zero_pad(true))
                .look(Place(at(2.0, 0.0, 0.0)));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(2.0)));
    }
}
fn check(separate: bool) -> Check {
    let mut moved = Vec::new();
    for advance in [6.0, 8.0] {
        let mut producer = Sprites::without_atlas().text().numbers();
        producer.seed_builtin_advance(advance, separate);
        let mut device = gpu::open("shared built-in advance").expect("an adapter");
        let mut renderer = new_renderer(producer, 1);
        let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
        let mut view = view(400, 200, 1.0);
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        gpu::attach(&mut device, 0, [400, 200])?;
        let frame = renderer.frame(&sim, &view, 1.0, target(0, device.generation()));
        let pixels = gpu::draw(&mut device, frame, 0)?;
        let first = |start: usize, end: usize| {
            (start..end)
                .find(|&x| (0..200).any(|y| pixels[y * 400 + x] == [255; 4]))
                .unwrap()
        };
        moved.push([first(0, 200) as i32, first(200, 400) as i32]);
    }
    let delta = [moved[1][0] - moved[0][0], moved[1][1] - moved[0][1]];
    ensure!(
        delta == [-40, -40],
        "shared advance moves text and number alike: {moved:?}, delta {delta:?}"
    );
    Ok(())
}
#[test]
fn builtin_advance_moves_text_and_number_alike() {
    check(false).unwrap();
}
#[test]
fn seeded_separate_number_metrics_are_refused() {
    refused(check(true), "shared advance");
}
