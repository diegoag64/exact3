//! Sprites from layers written after start (LLP 1183.006 B9, laws 6 and 8): one
//! ordered batch across the computed atlas and the two arrays, writes bounded a
//! frame and carried over the frames after in the order asked, and a rebuilt device
//! written again from what the producer kept.

mod common;

use common::*;
use exact_game_2d::{Atlas, Blend, Fault2d, Order, Sprite, Sprites};
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;
use exact_game_render_core::{Filter, RenderFault, Renderer};
use exact_gpu_device::{Command, Frame};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

/// Where a sprite's picture is: the computed atlas's cell, or a layer of an array.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Card {
    /// 0: the atlas; 1: the nearest array; 2: the linear array.
    source: u8,
    index: u8,
    key: i32,
}

components! { saved: [Card], }

/// Three overlapping translucent sprites ordered A, B, A by key; A red, B green.
struct Stack;

impl Game for Stack {
    type Args = [[u8; 2]; 2];
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, [a, b]: &[[u8; 2]; 2]) {
        for (key, [source, index]) in [*a, *b, *a].into_iter().enumerate() {
            let card = Card {
                source,
                index,
                key: key as i32,
            };
            w.spawn((card, Transform(at(key as f32 * 0.5, 0.0, 0.0))));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &[[u8; 2]; 2]) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Card>(w, |_, c, out| {
            let size = Vec2::splat(4.0);
            let sprite = match c.source {
                0 => Sprite::cell(c.index.into(), size),
                1 => Sprite::in_layer(Filter::Nearest, c.index.into(), [0, 0, 8, 8], size),
                _ => Sprite::in_layer(Filter::Linear, c.index.into(), [0, 0, 8, 8], size),
            };
            let tint = [255, 255, 255, 160];
            out.look(
                sprite
                    .tint(tint)
                    .blend(Blend::Alpha)
                    .order(Order::Key(c.key)),
            );
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

fn flat(colour: [u8; 4], pixels: u32) -> Vec<u8> {
    colour.repeat(pixels as usize)
}

/// Sprites with the atlas's red and green cells and, in each array, a red layer
/// then a green one, all written before the first sync.
fn stacked(pair: [[u8; 2]; 2], fault: Option<Fault2d>) -> (Sim, View, Renderer) {
    let mut sprites = Sprites::new(Atlas::flat(8, 2, &[RED, GREEN]))
        .layers(Filter::Nearest, 2, [8, 8])
        .layers(Filter::Linear, 2, [8, 8]);
    inject(&mut sprites, fault);
    let mut renderer = new_renderer(sprites, 1);
    for filter in [Filter::Nearest, Filter::Linear] {
        for (layer, colour) in [RED, GREEN].into_iter().enumerate() {
            let rgba = flat(colour, 64);
            exact_game_2d::write(&mut renderer, filter, layer as u32, [0, 0, 8, 8], &rgba);
        }
    }
    let sim = Sim::new::<Stack>(pair, 1, Identity::default()).unwrap();
    let mut v = view(64, 64, 1.0);
    let mut sim = sim;
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    (sim, v, renderer)
}

/// The pairs whose order must be the atlas's: two layers of one array, the two
/// arrays, and an array and the atlas.
const PAIRS: [[[u8; 2]; 2]; 3] = [[[1, 0], [1, 1]], [[1, 0], [2, 1]], [[1, 0], [0, 1]]];
const REFERENCE: [[u8; 2]; 2] = [[0, 0], [0, 1]];

/// What the look report says is drawn, in its order: each sprite's colour and rectangle.
fn reported(pair: [[u8; 2]; 2], fault: Option<Fault2d>) -> Vec<([u8; 4], [f32; 4])> {
    let (sim, view, renderer) = stacked(pair, fault);
    let report = renderer.report(&sim, &view, 1.0);
    let seen = report.seen.iter().filter_map(exact_game_2d::describe);
    seen.map(|s| (s.colour, s.rect)).collect()
}

fn order_in_report(fault: Option<Fault2d>) -> Check {
    let reference = reported(REFERENCE, None);
    let colours: Vec<_> = reference.iter().map(|r| r.0[1]).collect();
    ensure!(
        colours == [0, 255, 0],
        "the reference is not red, green, red: {reference:?}"
    );
    for pair in PAIRS {
        let found = reported(pair, fault);
        ensure!(
            found == reference,
            "{pair:?} reports {found:?}, not the atlas's order {reference:?}"
        );
    }
    Ok(())
}

#[test]
fn sprites_of_layers_arrays_and_the_atlas_report_in_one_order() {
    order_in_report(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_batch_a_binding_is_refused_by_the_report() {
    refused(
        order_in_report(Some(Fault2d::BatchPerBinding)),
        "not the atlas's order",
    );
}

#[cfg(not(target_arch = "wasm32"))]
mod gpu {
    use super::*;
    use common::gpu::{attach, draw, open, submit};
    use exact_gpu_device::Device;

    fn picture(test: &str, pair: [[u8; 2]; 2], fault: Option<Fault2d>) -> Option<Vec<[u8; 4]>> {
        let mut device = open(test)?;
        attach(&mut device, 0, [64, 64]).unwrap();
        let (sim, view, mut renderer) = stacked(pair, fault);
        Some(
            draw(
                &mut device,
                renderer.frame(&sim, &view, 1.0, target(0, 1)),
                0,
            )
            .unwrap(),
        )
    }

    fn order_in_frames(test: &str, fault: Option<Fault2d>) -> Check {
        let Some(reference) = picture(test, REFERENCE, None) else {
            return Ok(());
        };
        let centre = reference[32 * 64 + 34];
        ensure!(
            centre[0] > centre[1],
            "the reference's last sprite is not red: {centre:?}"
        );
        for pair in PAIRS {
            let drawn = picture(test, pair, fault).expect("an adapter");
            let at = drawn[32 * 64 + 34];
            ensure!(
                drawn == reference,
                "{pair:?} draws {at:?} where the atlas's order draws {centre:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn sprites_of_layers_arrays_and_the_atlas_draw_in_one_order() {
        order_in_frames(
            "sprites_of_layers_arrays_and_the_atlas_draw_in_one_order",
            None,
        )
        .unwrap();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn seeded_batch_a_binding_is_refused_by_the_frames() {
        let test = "seeded_batch_a_binding_is_refused_by_the_frames";
        if open(test).is_some() {
            refused(
                order_in_frames(test, Some(Fault2d::BatchPerBinding)),
                "where the atlas's order",
            );
        }
    }

    /// A rebuilt device draws what it drew: its layers written again, within a bound
    /// of `bound` bytes, in `expected` frames.
    fn rebuilt(test: &str, fault: Option<RenderFault>, bound: u32, expected: u32) -> Check {
        let Some(mut device) = open(test) else {
            return Ok(());
        };
        attach(&mut device, 0, [64, 64])?;
        let (sim, view, mut renderer) = stacked(PAIRS[1], None);
        #[cfg(debug_assertions)]
        if let Some(fault) = fault {
            renderer.inject(fault);
        }
        let _ = fault;
        let before = draw(
            &mut device,
            renderer.frame(&sim, &view, 1.0, target(0, 1)),
            0,
        )?;
        device.simulate_loss();
        let _ = device.poll();
        device.recover()?;
        let generation = device.generation();
        submit(&mut device, &make_target(0, generation, [64, 64]))?;
        renderer.layer_bound(bound);
        renderer.rebuild(generation);
        let mut frames = 0;
        let after = loop {
            let written = renderer.counters().layer_bytes;
            let frame = renderer.frame(&sim, &view, 1.0, target(0, generation));
            let written = renderer.counters().layer_bytes - written;
            ensure!(
                written <= u64::from(bound),
                "a frame writes {written} bytes, past the bound"
            );
            frames += 1;
            let drawn = draw(&mut device, frame, 0)?;
            if !renderer.writing() {
                break drawn;
            }
        };
        ensure!(
            after == before,
            "after a rebuild, {frames} frames draw another picture"
        );
        ensure!(
            frames == expected,
            "the rebuild took {frames} frames to write four layers again"
        );
        Ok(())
    }

    #[test]
    fn a_rebuilt_device_writes_its_layers_again_within_the_bound() {
        // Four layers of 8 rows, three rows a frame.
        let test = "a_rebuilt_device_writes_its_layers_again_within_the_bound";
        rebuilt(test, None, 8 * 4 * 3, 11).unwrap();
    }

    #[test]
    fn a_rebuilt_device_writes_its_layers_again_a_texel_a_frame() {
        // Four layers of 64 texels, one a frame: each row is cut to the bound.
        let test = "a_rebuilt_device_writes_its_layers_again_a_texel_a_frame";
        rebuilt(test, None, 4, 4 * 64).unwrap();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn seeded_rebuild_that_asks_nobody_is_refused() {
        let test = "seeded_rebuild_that_asks_nobody_is_refused";
        if open(test).is_some() {
            refused(
                rebuilt(test, Some(RenderFault::RebuildAsksNobody), 8 * 4 * 3, 11),
                "another picture",
            );
        }
    }
}

/// The bytes of each layer write a frame holds.
fn layer_bytes(frame: &Frame) -> Vec<u64> {
    let writes = frame.commands.iter().filter_map(|c| match c {
        Command::WriteTexture(_, _, bytes, _, _) => Some(u64::from(bytes.length)),
        _ => None,
    });
    writes.collect()
}

/// The rows each frame wrote, as (layer, first row, rows, x, width), in order.
type Rows = Vec<(u32, u32, u32, u32, u32)>;

/// Asks for `rects` writes of a layer each (a rectangle a layer, layers in turn) and
/// one whole layer larger than the bound, in one frame, then draws until nothing
/// is left and once more; returns each frame's bytes and rows, and what the steady
/// frame's counters moved.
fn bounded(rects: u32, fault: Option<RenderFault>) -> (Vec<u64>, Vec<Rows>, u64, u64, u64) {
    let atlas = Atlas::flat(8, 2, &[RED, GREEN]);
    let sprites = Sprites::new(atlas).layers(Filter::Nearest, 33, [64, 64]);
    let mut renderer = new_renderer(sprites, 1);
    #[cfg(debug_assertions)]
    if let Some(fault) = fault {
        renderer.inject(fault);
    }
    let _ = fault;
    renderer.layer_bound(BOUND);
    let mut host = Host::new(&[[64, 64]]);
    let mut sim = Sim::new::<Stack>(REFERENCE, 1, Identity::default()).unwrap();
    let mut v = view(64, 64, 1.0);
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    host.submit(&renderer.frame(&sim, &v, 1.0, target(0, 1)))
        .unwrap();
    for (layer, rect, rgba) in asked(rects) {
        exact_game_2d::write(&mut renderer, Filter::Nearest, layer, rect, &rgba);
    }
    let (mut bytes, mut rows, mut warm) = (Vec::new(), Vec::new(), None);
    while renderer.writing() && bytes.len() < 1000 {
        let frame = renderer.frame(&sim, &v, 1.0, target(0, 1));
        host.submit(&frame).unwrap();
        warm.get_or_insert(renderer.counters().arenas_grown);
        bytes.push(layer_bytes(&frame).iter().sum());
        let written = frame.commands.iter().filter_map(|c| match c {
            Command::WriteTexture(_, r, _, _, layer) => Some((*layer, r.y, r.height, r.x, r.width)),
            _ => None,
        });
        rows.push(written.collect());
    }
    let before = renderer.counters().layer_bytes;
    let steady = renderer.frame(&sim, &v, 1.0, target(0, 1));
    host.submit(&steady).unwrap();
    let after = renderer.counters();
    let grown = after.arenas_grown - warm.unwrap_or(after.arenas_grown);
    let writes = layer_bytes(&steady).len() as u64;
    (bytes, rows, after.layer_bytes - before, writes, grown)
}

const BOUND: u32 = 3000;

/// The writes asked for: `rects` rectangles of 16 by 8 pixels at a column of layers
/// 0 to 31, then layer 32 whole (16,384 bytes, more than the bound).
fn asked(rects: u32) -> Vec<(u32, [u32; 4], Vec<u8>)> {
    let mut out = Vec::new();
    for i in 0..rects {
        let rect = [(i % 4) * 16, (i / 4 % 8) * 8, 16, 8];
        out.push((i % 32, rect, flat([i as u8, 1, 2, 255], 16 * 8)));
    }
    out.push((32, [0, 0, 64, 64], flat([9, 9, 9, 255], 64 * 64)));
    out
}

fn bounded_law(fault: Option<RenderFault>) -> Check {
    for rects in [4, 32] {
        let (bytes, rows, steady, steady_writes, grown) = bounded(rects, fault);
        ensure!(
            grown == 0,
            "{rects} rectangles: frame arenas grew {grown} times once warm"
        );
        let asked = asked(rects);
        let total: u64 = asked.iter().map(|a| a.2.len() as u64).sum();
        ensure!(
            bytes.iter().all(|&b| b <= u64::from(BOUND)),
            "{rects} rectangles: a frame writes {bytes:?}, past the bound {BOUND}"
        );
        ensure!(
            bytes.iter().sum::<u64>() == total,
            "{rects} rectangles: frames wrote {} of {total} bytes",
            bytes.iter().sum::<u64>()
        );
        // No frame but the last leaves a whole row of the write in front unwritten.
        let frames = bytes.len() as u64;
        ensure!(
            frames <= total.div_ceil(u64::from(BOUND) - 256),
            "{rects} rectangles: {frames} frames to write {total} bytes"
        );
        // Each rectangle's rows arrive in order, and the rectangles in the order asked.
        let mut expected = Vec::new();
        for (layer, [x, y, w, h], _) in &asked {
            expected.extend((0..*h).map(|row| (*layer, y + row, *x, *w)));
        }
        let mut arrived = Vec::new();
        for (layer, y, h, x, w) in rows.into_iter().flatten() {
            arrived.extend((0..h).map(|row| (layer, y + row, x, w)));
        }
        ensure!(
            arrived == expected,
            "{rects} rectangles: rows arrive out of the order asked"
        );
        ensure!(
            steady == 0 && steady_writes == 0,
            "{rects} rectangles: a steady frame writes {steady} bytes in {steady_writes} writes"
        );
    }
    Ok(())
}

#[test]
fn layer_writes_are_bounded_a_frame_and_arrive_whole_in_order() {
    bounded_law(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_write_sent_whole_is_refused() {
    refused(
        bounded_law(Some(RenderFault::LayerWriteWhole)),
        "past the bound",
    );
}

#[allow(dead_code)]
mod layered;

/// The layered example runs on this machine's device and validation: every frame
/// committed, each hostile command refused with its code. With `LAYERED_RECORD` set
/// it writes the frames' digests, the refusals and the picture for the browser check.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_layered_example_draws_and_its_hostile_commands_are_refused() {
    use exact_gpu_device::{Device, Recorder, ReplyBody, Size as Extent, SubmissionId, SurfaceId};
    let Some(mut device) = common::gpu::open("the_layered_example_draws") else {
        return;
    };
    let mut recorder = Recorder::new(1, exact_gpu_device::Capabilities::default());
    recorder.attach(SurfaceId(0));
    let size = Extent {
        width: layered::SIZE,
        height: layered::SIZE,
    };
    let texture = exact_gpu_device::Handle::new(0, 1);
    device.attach(SurfaceId(0), texture, size).unwrap();
    let frames = layered::frames(layered::BOUND);
    let mut picture = None;
    for frame in &frames {
        recorder.submit(SubmissionId(1), frame);
        let refused = recorder
            .poll()
            .into_iter()
            .find(|r| matches!(r.body, ReplyBody::Refused(_)));
        assert!(refused.is_none(), "{refused:?}");
        picture = common::gpu::submit(&mut device, frame).unwrap().or(picture);
    }
    let picture = picture.expect("the last frame reads its target");
    let mut refusals = Vec::new();
    for (frame, index, code) in layered::hostile() {
        for host in [&mut recorder as &mut dyn Device, &mut device] {
            host.submit(SubmissionId(2), &frame);
            let replies = host.poll();
            let refusal = replies.iter().find_map(|r| match &r.body {
                ReplyBody::Refused(refusal) => Some(refusal.clone()),
                _ => None,
            });
            let refusal = refusal.expect("a hostile frame is refused");
            assert!(
                refusal.command_index == index && refusal.reason.starts_with(code),
                "{refusal:?}"
            );
        }
        refusals.push((index, code));
    }
    if let Ok(path) = std::env::var("LAYERED_RECORD") {
        let digests: Vec<String> = frames
            .iter()
            .map(|f| format!("\"{:016x}\"", layered::fnv(&exact_gpu_device::encode(f))))
            .collect();
        let refused: Vec<String> = layered::hostile()
            .iter()
            .map(|(frame, index, _)| {
                let mut table = exact_gpu_device::ResourceTable::new(
                    1,
                    exact_gpu_device::Capabilities::default(),
                );
                table.attach(SurfaceId(0));
                let refusal = exact_gpu_device::validate(frame, &table).unwrap_err();
                assert_eq!(refusal.command_index, *index);
                format!("[{}, {:?}]", refusal.command_index, refusal.reason)
            })
            .collect();
        let pixels: Vec<String> = picture.iter().map(u8::to_string).collect();
        let json = format!(
            "{{\"frames\": [{}], \"refusals\": [{}], \"picture\": [{}]}}\n",
            digests.join(", "),
            refused.join(", "),
            pixels.join(",")
        );
        std::fs::write(path, json).unwrap();
    }
    let _ = refusals;
}
