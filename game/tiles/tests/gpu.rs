#![forbid(unsafe_code)]
#![cfg(not(target_arch = "wasm32"))]
mod common;
#[path = "../../2d/tests/common/mod.rs"]
mod host;
use exact_game_core::*;
use exact_game_render_core::Renderer;
use exact_gpu_device::Device;
#[test]
fn level_pixels_match_the_tile_and_chunk_reports() {
    let mut device = host::gpu::open("tile level").expect("the tile fixture needs a GPU");
    let mut sim = Sim::new::<common::Level>((), 7, Identity::default()).unwrap();
    let mut renderer = Renderer::new(Default::default(), device.generation(), 1);
    let tiles = common::tiles();
    let index = tiles.report_index();
    renderer.add(tiles);
    renderer.add(exact_game_2d::Sprites::without_atlas());
    let mut view = host::view(640, 240, 1.0);
    sim.present(&Settings::default());
    sim.view(&mut view, &Settings::default());
    renderer.sync(&sim, &[&view]);
    host::gpu::attach(&mut device, 0, [640, 240]).unwrap();
    let report = renderer.report(&sim, &view, 1.0);
    let chunks = exact_game_tiles::chunk_report(&report.seen, &index);
    assert_eq!(chunks.iter().map(|c| c.tiles).sum::<u32>(), 80);
    let frame = renderer.frame(&sim, &view, 1.0, host::target(0, device.generation()));
    let pixels = host::gpu::draw(&mut device, frame, 0).unwrap();
    let mut wanted = vec![[0, 0, 0, 255]; 640 * 240];
    for seen in &report.seen {
        let [x0, y0, x1, y1] = seen.placed.rect;
        for y in 0..240 {
            for x in 0..640 {
                if x as f32 + 0.5 >= x0
                    && (x as f32 + 0.5) < x1
                    && y as f32 + 0.5 >= y0
                    && (y as f32 + 0.5) < y1
                {
                    wanted[y * 640 + x] = seen.placed.tint;
                }
            }
        }
    }
    assert_eq!(
        pixels, wanted,
        "pixels must agree with every reported rectangle and colour"
    );
    eprintln!(
        "tile GPU: {} chunks, {} tiles, {} pixels agree",
        chunks.len(),
        chunks.iter().map(|c| c.tiles).sum::<u32>(),
        pixels.len()
    );
}
