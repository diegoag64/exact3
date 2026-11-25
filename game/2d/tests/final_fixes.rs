//! Final acceptance checks for shared digits and refused synchronization.

mod common;

use common::*;
use exact_game_2d::*;
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Counter;

struct NumberPixels;
impl Game for NumberPixels {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(world: &mut World, _: &()) {
        world.spawn((Counter, Transform(Pose::IDENTITY)));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(read: &Read, present: &mut Present, _: &Settings) {
        present.each::<Counter>(read, |_, _, out| {
            out.look(
                Number::new(-125, 14.0 / 16.0, [255; 4])
                    .digits(6)
                    .zero_pad(true)
                    .decimals(1)
                    .percent(true)
                    .minutes_seconds(true),
            );
        });
    }
    fn view(_: &Read, view: &mut ViewTick) {
        view.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

fn awkward_set() -> GlyphSet {
    GlyphSet::new(
        GlyphSetId::new(7),
        [1, 8_192],
        vec![0; 8_192 * 4],
        8.0,
        7.0,
        '?',
        vec![Glyph::new('?', [0, 0, 1, 1], 1.0, Vec2::ZERO)],
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn number_pixels_are_link_independent(fault: Option<Fault2d>) -> Check {
    use common::gpu::{attach, draw, open};
    let mut pictures = Vec::new();
    for (run, mut producer) in [
        Sprites::without_atlas().numbers(),
        Sprites::without_atlas().numbers().text(),
        Sprites::without_atlas()
            .numbers()
            .glyph_set(awkward_set())
            .text(),
    ]
    .into_iter()
    .enumerate()
    {
        inject(&mut producer, fault);
        let Some(mut device) = open("number pixels are link independent") else {
            return Ok(());
        };
        attach(&mut device, 0, [256, 256])?;
        let mut sim = Sim::new::<NumberPixels>((), 1, Identity::default()).unwrap();
        let mut renderer = new_renderer(producer, run as u64 + 1);
        let mut view = view(256, 256, 1.0);
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        pictures.push(draw(
            &mut device,
            renderer.frame(&sim, &view, 1.0, target(0, 1)),
            0,
        )?);
    }
    ensure!(
        pictures[0] == pictures[1],
        "linking text changed number pixels: {:?}",
        pictures[0]
            .iter()
            .zip(&pictures[1])
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .take(12)
            .collect::<Vec<_>>()
    );
    ensure!(
        pictures[0] == pictures[2],
        "linking an awkward supplied glyph image changed number pixels"
    );
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_number_draws_the_same_pixels_whatever_else_is_linked() {
    number_pixels_are_link_independent(None).unwrap();
}

#[cfg(all(not(target_arch = "wasm32"), debug_assertions))]
#[test]
fn seeded_fixed_digit_strip_is_refused_by_pixels() {
    refused(
        number_pixels_are_link_independent(Some(Fault2d::FixedDigitStrip)),
        "linking an awkward supplied glyph image changed number pixels",
    );
}

components! { saved: [Counter, StorageItem], }

struct RefusedSync;
impl Game for RefusedSync {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, view: &mut ViewTick) {
        view.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
        let size = view.anchor("text-size").map_or(1.0, |rect| rect.x);
        let shape_size = if size == 0.0 { 1.0 } else { size };
        view.instance("mixed")
            .look(Text::new("A", size, [255; 4]))
            .look(Number::new(7, size, [255; 4]))
            .look(Shape::circle(shape_size, [255; 4]))
            .look(exact_game_render_core::Place(Pose::IDENTITY));
    }
}

fn refused_sync_keeps_optional_kinds(fault: Option<Fault2d>) -> Check {
    let mut producer = Sprites::without_atlas().shapes().numbers().text();
    inject(&mut producer, fault);
    let mut sim = Sim::new::<RefusedSync>((), 1, Identity::default()).unwrap();
    let mut renderer = new_renderer(producer, 1);
    let mut view = view(64, 64, 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    let before = renderer
        .report(&sim, &view, 1.0)
        .seen
        .iter()
        .filter_map(describe)
        .map(|seen| (seen.kind, seen.rect))
        .collect::<Vec<_>>();
    view = view.with_anchor(
        "text-size",
        Rect {
            x: 0.0,
            ..Rect::default()
        },
    );
    sim.view(&mut view, &Settings::default());
    ensure!(
        catch_unwind(AssertUnwindSafe(|| renderer.sync(&sim, &[&view]))).is_err(),
        "zero-sized text was accepted"
    );
    view = View::new(
        ViewId(0),
        Size {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    )
    .with_anchor(
        "text-size",
        Rect {
            x: 2.0,
            ..Rect::default()
        },
    );
    sim.view(&mut view, &Settings::default());
    renderer.sync(&sim, &[&view]);
    let drawn = renderer
        .report(&sim, &view, 1.0)
        .seen
        .iter()
        .filter_map(describe)
        .map(|seen| (seen.kind, seen.rect))
        .collect::<Vec<_>>();
    let changed = |kind| {
        let old = before
            .iter()
            .find(|(held, _)| *held == kind)
            .map(|(_, rect)| rect);
        let new = drawn
            .iter()
            .find(|(held, _)| *held == kind)
            .map(|(_, rect)| rect);
        old.zip(new).is_some_and(|(a, b)| a != b)
    };
    ensure!(
        changed(DrawnKind::Circle),
        "shape was lost or stale after refusal"
    );
    ensure!(
        changed(DrawnKind::Glyph('7')),
        "number was lost or stale after refusal"
    );
    ensure!(
        changed(DrawnKind::TextGlyph),
        "text was lost or stale after refusal"
    );
    Ok(())
}

#[test]
fn a_refused_sync_keeps_text_numbers_and_shapes() {
    refused_sync_keeps_optional_kinds(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_take_of_optional_kinds_is_refused() {
    refused(
        refused_sync_keeps_optional_kinds(Some(Fault2d::TakeExtras)),
        "shape was lost or stale",
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct StorageItem {
    text: bool,
    shown: bool,
}

#[cfg(debug_assertions)]
struct StorageGame;
#[cfg(debug_assertions)]
impl Game for StorageGame {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(world: &mut World, sprites: &u32) {
        for _ in 0..*sprites {
            world.spawn((
                StorageItem {
                    text: false,
                    shown: true,
                },
                Transform(Pose::IDENTITY),
            ));
        }
        world.spawn((
            StorageItem {
                text: true,
                shown: true,
            },
            Transform(Pose::IDENTITY),
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(read: &Read, present: &mut Present, _: &Settings) {
        present.each::<StorageItem>(read, |_, item, out| {
            if item.shown {
                if item.text {
                    out.look(Text::new("A", 1.0, [255; 4]));
                } else {
                    out.look(Sprite::cell(0, Vec2::new(1.0, 1.0)));
                }
            }
        });
    }
    fn view(_: &Read, view: &mut ViewTick) {
        view.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

#[cfg(debug_assertions)]
fn retained_storage(sprites: u32, fault: Option<Fault2d>) -> (usize, usize) {
    let count = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut producer = Sprites::without_atlas()
        .text()
        .watch_glyph_storage(count.clone());
    inject(&mut producer, fault);
    let mut renderer = new_renderer(producer, sprites as u64 + 1);
    let mut sim = Sim::new::<StorageGame>(sprites, 1, Identity::default()).unwrap();
    let mut view = view(64, 64, 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    let held = count.get();
    sim.edit(|world| {
        world
            .query::<&mut StorageItem>()
            .for_each(|mut item| item.shown = false)
    });
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    (held, count.get())
}

#[cfg(debug_assertions)]
#[test]
fn retained_text_storage_is_independent_of_sprite_payload_indices_and_retires() {
    let small = retained_storage(1_000, None);
    let large = retained_storage(8_000, None);
    assert_eq!(small.0, large.0, "storage grew with unrelated sprites");
    assert!(small.0 <= 16, "one label reserved {} slots", small.0);
    assert_eq!(small.1, 0, "removal retained slots");
    assert_eq!(large.1, 0, "large removal retained slots");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_payload_indexed_text_storage_is_refused() {
    let small = retained_storage(1_000, Some(Fault2d::PayloadIndexedText));
    let large = retained_storage(8_000, Some(Fault2d::PayloadIndexedText));
    assert_ne!(small.0, large.0, "seeded storage did not grow");
    assert!(large.0 > 8_000, "seeded storage was not payload indexed");
}
