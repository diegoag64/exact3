//! What a layer write uploads, and when (LLP 1183.006 B8): each row a frame writes
//! holds what the producer was asked to hold by that frame and the device ends with
//! it; a view left with part of an upload draws again; a rebuild and a lowered
//! bound keep every row within the bound; the queue of writes does not grow once
//! warm; two arrays of one name are refused; and the look report reads a layer as
//! it is now.

mod common;

use common::*;
use exact_game_2d::{Atlas, PixelArt, Sprite, Sprites};
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;
use exact_game_render_core::{
    Changes, Filter, Pass, Producer, Records, Registrar, RenderFault, Renderer, Reported, Role,
    ViewMath,
};
use exact_gpu_device::{Command, Frame, Handle, Texture};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// The side of each layer, in pixels.
const SIDE: u32 = 16;
/// One row of a layer, in bytes.
const ROW: u32 = SIDE * 4;
/// What a refusal of a row past the bound says (E0278).
const BOUND_REFUSED: &str = "keep a row within the renderer's bound";

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Card {
    layer: u8,
}

/// A look a second producer draws, so two producers can be added to one renderer.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Badge {
    layer: u8,
}

components! { saved: [Card], looks: [Badge], }

/// One sprite showing layer 0 of the nearest array whole.
struct One;

impl Game for One {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Card { layer: 0 }, Transform(at(0.0, 0.0, 0.0))));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Card>(w, |_, c, out| {
            let rect = [0, 0, SIDE, SIDE];
            out.look(Sprite::in_layer(
                Filter::Nearest,
                c.layer.into(),
                rect,
                Vec2::splat(4.0),
            ));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

fn sprites(layers: u32) -> Sprites {
    let atlas = Atlas::flat(8, 2, &[[255, 0, 0, 255], [0, 255, 0, 255]]);
    Sprites::new(atlas).layers(Filter::Nearest, layers, [SIDE, SIDE])
}

fn second_view() -> View {
    let size = Size {
        width: 64.0,
        height: 64.0,
    };
    View::new(ViewId(1), size, 1.0)
}

/// A renderer of sprites with `layers` layers, synced once, with `fault` injected.
fn started(layers: u32, fault: Option<RenderFault>) -> (Sim, View, Renderer) {
    let mut renderer = new_renderer(sprites(layers), 1);
    #[cfg(debug_assertions)]
    if let Some(fault) = fault {
        renderer.inject(fault);
    }
    let _ = fault;
    let mut sim = Sim::new::<One>((), 1, Identity::default()).unwrap();
    let mut v = view(64, 64, 1.0);
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    (sim, v, renderer)
}

/// Pixels of a rectangle, each telling the write and the pixel apart.
fn pattern(write: u8, [x, y, w, h]: [u32; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    for row in y..y + h {
        for column in x..x + w {
            out.extend([write, column as u8, row as u8, 255]);
        }
    }
    out
}

/// What the test asked each layer to hold, kept apart from the producer, and what
/// the device holds from the frames it was given.
struct Model {
    asked: Vec<Vec<u8>>,
    device: Vec<Vec<u8>>,
    array: Option<Handle<Texture>>,
}

impl Model {
    fn new(layers: u32) -> Model {
        let layer = vec![0; (SIDE * SIDE * 4) as usize];
        Model {
            asked: vec![layer.clone(); layers as usize],
            device: vec![layer; layers as usize],
            array: None,
        }
    }

    fn write(&mut self, renderer: &mut Renderer, layer: u32, rect: [u32; 4], rgba: &[u8]) {
        let [x, y, w, _] = rect;
        for (row, from) in rgba.chunks_exact((w * 4) as usize).enumerate() {
            let at = (((y + row as u32) * SIDE + x) * 4) as usize;
            self.asked[layer as usize][at..at + from.len()].copy_from_slice(from);
        }
        exact_game_2d::write(renderer, Filter::Nearest, layer, rect, rgba);
    }

    /// Checks each row the frame writes into the array against what was asked by
    /// now, and keeps it as the device would; returns the layer bytes written. A
    /// frame that makes the array makes it transparent.
    fn frame(&mut self, frame: &Frame) -> Result<u32, String> {
        let mut written = 0;
        for command in &frame.commands {
            match command {
                Command::CreateTexture(handle, desc) if desc.layers > 0 => {
                    self.array = Some(*handle);
                    self.device.iter_mut().for_each(|l| l.fill(0));
                }
                Command::WriteTexture(handle, region, bytes, pitch, layer)
                    if Some(*handle) == self.array =>
                {
                    let width = (region.width * 4) as usize;
                    for row in 0..region.height {
                        let from = (bytes.offset + row * pitch) as usize;
                        let got = &frame.bytes[from..from + width];
                        let y = region.y + row;
                        let at = ((y * SIDE + region.x) * 4) as usize;
                        let want = &self.asked[*layer as usize][at..at + width];
                        ensure!(
                            got == want,
                            "row {y} of layer {layer} from x {} uploads {:?}, and {:?} was asked",
                            region.x,
                            &got[..4],
                            &want[..4]
                        );
                        self.device[*layer as usize][at..at + width].copy_from_slice(got);
                    }
                    written += bytes.length;
                }
                _ => {}
            }
        }
        Ok(written)
    }

    fn whole(&self) -> Check {
        for (layer, (device, asked)) in self.device.iter().zip(&self.asked).enumerate() {
            ensure!(
                device == asked,
                "layer {layer} on the device is not what was asked"
            );
        }
        Ok(())
    }
}

/// Draws frames of the view until no row waits, checking each with the model.
fn drain(renderer: &mut Renderer, sim: &Sim, v: &View, model: &mut Model, g: u32) -> Check {
    for _ in 0..10_000 {
        if !renderer.writing() {
            return Ok(());
        }
        model.frame(&renderer.frame(sim, v, 1.0, target(0, g)))?;
    }
    Err("rows still wait after 10,000 frames".into())
}

/// The panic of `run` as an error, so a check can refuse a seed that panics.
fn unwound<T>(run: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(run)).map_err(|panic| {
        let text = panic.downcast_ref::<String>().cloned();
        let text = text.or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()));
        text.unwrap_or_default()
    })
}

/// Overlapping writes, a write carried over frames whose later rows a later write
/// changes, a write carried across a rebuilt device: every row uploaded holds what
/// was asked by its frame, and the device ends with every layer as asked.
fn rows_as_asked(fault: Option<RenderFault>) -> Check {
    let (sim, v, mut renderer) = started(2, fault);
    let mut model = Model::new(2);
    model.frame(&renderer.frame(&sim, &v, 1.0, target(0, 1)))?;
    renderer.layer_bound(3 * ROW);
    let a = [0, 0, SIDE, 8];
    model.write(&mut renderer, 0, a, &pattern(1, a));
    let b = [4, 4, 8, 8];
    model.write(&mut renderer, 0, b, &pattern(2, b));
    // Rows 0 to 2 of the first write.
    model.frame(&renderer.frame(&sim, &v, 1.0, target(0, 1)))?;
    // Row 3 of the first write is not yet written: it goes with this write's pixels.
    let c = [0, 0, SIDE, 4];
    model.write(&mut renderer, 0, c, &pattern(3, c));
    model.frame(&renderer.frame(&sim, &v, 1.0, target(0, 1)))?;
    let d = [0, 0, SIDE, SIDE];
    model.write(&mut renderer, 1, d, &pattern(4, d));
    model.frame(&renderer.frame(&sim, &v, 1.0, target(0, 1)))?;
    model.frame(&renderer.frame(&sim, &v, 1.0, target(0, 1)))?;
    renderer.rebuild(2);
    let e = [2, 6, 5, 9];
    model.write(&mut renderer, 1, e, &pattern(5, e));
    drain(&mut renderer, &sim, &v, &mut model, 2)?;
    model.whole()
}

#[test]
fn every_row_uploaded_is_what_was_asked_by_its_frame() {
    rows_as_asked(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_rows_taken_from_the_first_are_refused() {
    refused(rows_as_asked(Some(RenderFault::LayerRowFirst)), "uploads");
}

/// Two views drawn in turn through a write of `rows` rows, one row a frame: the
/// view that drew the last row wants no frame, the other wants one, and after it,
/// neither wants another.
fn part_left(rows: u32, fault: Option<RenderFault>) -> Check {
    let (mut sim, mut a, mut renderer) = started(1, fault);
    let mut b = second_view();
    renderer.advance(&mut sim, &mut [&mut a, &mut b], 1, &Settings::default());
    let _ = renderer.frame(&sim, &a, 1.0, target(0, 1));
    let _ = renderer.frame(&sim, &b, 1.0, target(1, 1));
    renderer.layer_bound(ROW);
    let rect = [0, 0, SIDE, rows];
    exact_game_2d::write(&mut renderer, Filter::Nearest, 0, rect, &pattern(1, rect));
    let mut turn = 0;
    while renderer.writing() {
        let v = [&a, &b][turn % 2];
        let _ = renderer.frame(&sim, v, 1.0, target((turn % 2) as u32, 1));
        turn += 1;
    }
    let (last, other) = match turn % 2 {
        1 => (&a, &b),
        _ => (&b, &a),
    };
    ensure!(
        !renderer.wants_frame(&sim, last),
        "{rows} rows: the view that drew the last row wants another frame"
    );
    ensure!(
        renderer.wants_frame(&sim, other),
        "{rows} rows: the view that drew all but the last row wants no frame"
    );
    let _ = renderer.frame(&sim, other, 1.0, target(1, 1));
    for v in [&a, &b] {
        ensure!(
            !renderer.wants_frame(&sim, v),
            "{rows} rows: a view wants a third frame"
        );
    }
    Ok(())
}

#[test]
fn a_view_left_with_part_of_an_upload_wants_one_frame_more() {
    // Two rows leave the first view behind, three the second.
    part_left(2, None).unwrap();
    part_left(3, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_epoch_left_alone_is_refused() {
    refused(
        part_left(2, Some(RenderFault::LayerEpochStill)),
        "wants no frame",
    );
}

/// A bound of one texel, a write of one texel, then a lost device: the rebuild
/// writes each layer again in rows the bound holds, and the layer is as it was.
fn rebuilt_in_texels(fault: Option<RenderFault>) -> Check {
    let (sim, v, mut renderer) = started(1, fault);
    let mut model = Model::new(1);
    model.frame(&renderer.frame(&sim, &v, 1.0, target(0, 1)))?;
    let whole = [0, 0, SIDE, SIDE];
    model.write(&mut renderer, 0, whole, &pattern(1, whole));
    drain(&mut renderer, &sim, &v, &mut model, 1)?;
    renderer.layer_bound(4);
    let texel = [3, 5, 1, 1];
    model.write(&mut renderer, 0, texel, &pattern(2, texel));
    drain(&mut renderer, &sim, &v, &mut model, 1)?;
    model.whole()?;
    renderer.rebuild(2);
    let mut frames = 0;
    while renderer.writing() {
        let frame = unwound(|| renderer.frame(&sim, &v, 1.0, target(0, 2)))?;
        let written = model.frame(&frame)?;
        ensure!(written <= 4, "a rebuilt frame writes {written} bytes");
        frames += 1;
    }
    ensure!(
        frames == SIDE * SIDE,
        "the rebuild took {frames} frames for a layer of 256 texels"
    );
    model.whole()
}

#[test]
fn a_rebuild_writes_rows_a_bound_of_one_texel_holds() {
    rebuilt_in_texels(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_rebuild_in_whole_rows_is_refused() {
    refused(
        rebuilt_in_texels(Some(RenderFault::RebuildWholeRows)),
        BOUND_REFUSED,
    );
}

#[test]
fn a_bound_under_a_row_waiting_is_refused_and_the_bound_kept() {
    let (sim, v, mut renderer) = started(1, None);
    let mut model = Model::new(1);
    model
        .frame(&renderer.frame(&sim, &v, 1.0, target(0, 1)))
        .unwrap();
    renderer.layer_bound(2 * ROW);
    let rect = [0, 0, SIDE, 4];
    model.write(&mut renderer, 0, rect, &pattern(1, rect));
    let lowered = unwound(|| renderer.layer_bound(ROW / 2));
    let why = lowered.expect_err("a bound under a waiting row is accepted");
    assert!(
        why.contains(BOUND_REFUSED) && why.contains("(0, 0, 16x4)"),
        "{why}"
    );
    // The bound is two rows still: the frames write two rows each.
    for _ in 0..2 {
        let frame = renderer.frame(&sim, &v, 1.0, target(0, 1));
        assert_eq!(model.frame(&frame).unwrap(), 2 * ROW);
    }
    assert!(!renderer.writing());
    model.whole().unwrap();
    let why = unwound(|| renderer.layer_bound(3)).expect_err("a bound under a texel");
    assert!(why.contains(BOUND_REFUSED), "{why}");
    renderer.layer_bound(4);
}

/// Two one-row writes ahead, one row a frame, one more asked each frame, so the
/// queue never empties: once warm its room never changes.
fn steady_queue(fault: Option<RenderFault>) -> Check {
    let (sim, v, mut renderer) = started(1, fault);
    let _ = renderer.frame(&sim, &v, 1.0, target(0, 1));
    renderer.layer_bound(ROW);
    let row = |n: u32| [0, n % SIDE, SIDE, 1];
    for n in 0..2 {
        exact_game_2d::write(
            &mut renderer,
            Filter::Nearest,
            0,
            row(n),
            &pattern(1, row(n)),
        );
    }
    let mut seen = Vec::new();
    for n in 2..500 {
        let _ = renderer.frame(&sim, &v, 1.0, target(0, 1));
        seen.push(renderer.layer_queue_capacity());
        exact_game_2d::write(
            &mut renderer,
            Filter::Nearest,
            0,
            row(n),
            &pattern(1, row(n)),
        );
        seen.push(renderer.layer_queue_capacity());
        ensure!(renderer.writing(), "the queue emptied at frame {n}");
    }
    let warm = seen[20];
    let changed = seen[20..].iter().filter(|&&c| c != warm).count();
    ensure!(
        changed == 0,
        "the queue's room differs from its warm room at {changed} readings, from {warm} to {}",
        seen.last().unwrap()
    );
    Ok(())
}

#[test]
fn the_queue_of_writes_keeps_its_room_once_warm() {
    steady_queue(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_queue_that_gives_back_its_room_is_refused() {
    refused(
        steady_queue(Some(RenderFault::LayerQueueShrinks)),
        "differs from its warm room",
    );
}

/// Sprites registered for another look, so a second producer asks for the arrays.
struct Twin(Sprites);

impl Producer for Twin {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.0.register_for::<Badge>(r, "twin");
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        self.0.sync(changes, out);
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.0.draw(role, pass);
    }
    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        self.0.report(view, out);
    }
    fn layer(&mut self, binding: u32, layer: u32) -> &mut [u8] {
        self.0.layer(binding, layer)
    }
}

#[test]
#[should_panic(expected = "array `sprites.nearest`")]
fn a_second_array_of_one_name_is_refused() {
    let mut renderer = new_renderer(sprites(1), 1);
    renderer.add(Twin(sprites(2)));
}

/// The colour the look report gives the sprite.
fn reported(renderer: &Renderer, sim: &Sim, v: &View) -> [u8; 4] {
    let report = renderer.report(sim, v, 1.0);
    let mut seen = report.seen.iter().filter_map(exact_game_2d::describe);
    seen.next().expect("the sprite is reported").colour
}

/// A layer written red and synced, then written blue and uploaded with no sync:
/// the report says blue, through the plain report and the pixel-art one.
fn rewritten(pixel_art: bool) -> Check {
    let mut renderer = match pixel_art {
        false => new_renderer(sprites(1), 1),
        true => new_renderer(sprites(1).pixel_art(PixelArt::new([64, 64])), 1),
    };
    let whole = [0, 0, SIDE, SIDE];
    let red = [255, 0, 0, 255].repeat((SIDE * SIDE) as usize);
    exact_game_2d::write(&mut renderer, Filter::Nearest, 0, whole, &red);
    let mut sim = Sim::new::<One>((), 1, Identity::default()).unwrap();
    let mut v = view(64, 64, 1.0);
    if pixel_art {
        PixelArt::new([64, 64]).attach(&mut renderer, v.id());
    }
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    let before = reported(&renderer, &sim, &v);
    ensure!(
        before == [255, 0, 0, 255],
        "the red layer reports {before:?}"
    );
    let blue = [0, 0, 255, 255].repeat((SIDE * SIDE) as usize);
    exact_game_2d::write(&mut renderer, Filter::Nearest, 0, whole, &blue);
    while renderer.writing() {
        let _ = renderer.frame(&sim, &v, 1.0, target(0, 1));
    }
    let after = reported(&renderer, &sim, &v);
    ensure!(
        after == [0, 0, 255, 255],
        "pixel art {pixel_art}: the layer rewritten blue reports {after:?}"
    );
    Ok(())
}

#[test]
fn the_look_report_reads_a_layer_rewritten_after_its_sync() {
    rewritten(false).unwrap();
    rewritten(true).unwrap();
}
