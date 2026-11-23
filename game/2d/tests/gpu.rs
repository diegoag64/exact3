//! Headless GPU acceptance checks for `exact-game-2d` via `exact-gpu-wgpu`.
//! Where the machine has no usable adapter, each test reports itself not run by name.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::gpu::{attach, draw, open};
use common::*;
use exact_game_2d::{glyph_bitmap, Atlas, Blend, Fault2d, Number, Order, Shape, Sprite, Sprites};
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;
use std::f32::consts::{FRAC_PI_2, PI};

const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];
const MAGENTA: [u8; 4] = [255, 0, 255, 255];
const CYAN: [u8; 4] = [0, 255, 255, 255];

fn near_px(got: [u8; 4], want: [u8; 4], tol: i32) -> bool {
    (0..4).all(|c| (got[c] as i32 - want[c] as i32).abs() <= tol)
}

fn px_at(pixels: &[[u8; 4]], width: u32, x: u32, y: u32) -> [u8; 4] {
    pixels[(y * width + x) as usize]
}

// ---------------------------------------------------------------------------
// Check 1: Order by Y (and layer overrides Y)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct YCard {
    cell: u16,
    layer: i16,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct BlendCard {
    rgba: [u8; 4],
    alpha: bool,
    layer: i16,
    key: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct TransformCard {
    kind: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct ShapeItem {
    which: u8,
    outlined: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct DigitItem {
    value: i64,
}

components! {
    saved: [YCard, BlendCard, TransformCard, ShapeItem, DigitItem],
}

struct YOrderGame;

impl Game for YOrderGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &()) {
        // Entity 0 (red) starts LOWER on screen (y = -0.5); entity 1 (green) HIGHER (y = +0.5).
        // Under entity-index order, entity 1 covers entity 0; under Order::Y, entity 0 covers 1.
        w.spawn((YCard { cell: 0, layer: 0 }, Transform(at(0.0, -0.5, 0.0))));
        w.spawn((YCard { cell: 1, layer: 0 }, Transform(at(0.0, 0.5, 0.0))));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<YCard>(w, |_, c, out| {
            out.look(
                Sprite::cell(c.cell, Vec2::splat(4.0))
                    .layer(c.layer)
                    .order(Order::Y),
            );
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

fn check1_order_by_y_impl(test: &str, fault: Option<Fault2d>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let mut sim = Sim::new::<YOrderGame>((), 1, Identity::default()).unwrap();
    let mut entities = Vec::new();
    sim.world()
        .query::<&YCard>()
        .for_each_entity(|e, _| entities.push(e));
    let mut sprites = Sprites::new(Atlas::flat(8, 3, &[RED, GREEN, BLUE]))
        .shapes()
        .numbers();
    inject(&mut sprites, fault);
    let mut renderer = new_renderer(sprites, 1);
    let mut v = view(256, 256, 1.0);

    // Step 1: red at y=-0.5 (lower on screen) covers green at y=+0.5 at overlap centre (128, 128).
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    let pixels = draw(&mut device, renderer.frame(&sim, &v, 1.0, target(0, 1)), 0)?;
    let mid = px_at(&pixels, 256, 128, 128);
    ensure!(
        mid == RED,
        "lower sprite (red) should cover higher (green) at overlap centre, got {mid:?}"
    );

    // Step 2: swap y -> green is now lower on screen (y=-0.5) and covers red.
    sim.edit(|w| {
        w.require_mut::<Transform>(entities[0]).0.translation.y = 0.5;
        w.require_mut::<Transform>(entities[1]).0.translation.y = -0.5;
    });
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    let pixels = draw(&mut device, renderer.frame(&sim, &v, 1.0, target(0, 1)), 0)?;
    let mid = px_at(&pixels, 256, 128, 128);
    ensure!(
        mid == GREEN,
        "after swapping y, lower sprite (green) should cover red at overlap centre, got {mid:?}"
    );

    // Step 3: third sprite (blue) on layer 1 at y=+1.0 (higher on screen) covers both.
    sim.edit(|w| {
        w.spawn((YCard { cell: 2, layer: 1 }, Transform(at(0.0, 1.0, 0.0))));
    });
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    let pixels = draw(&mut device, renderer.frame(&sim, &v, 1.0, target(0, 1)), 0)?;
    let mid = px_at(&pixels, 256, 128, 128);
    ensure!(
        mid == BLUE,
        "higher layer sprite (blue) should cover lower layer sprites, got {mid:?}"
    );
    Ok(())
}

#[test]
fn check1_order_by_y_and_layer_on_gpu() {
    check1_order_by_y_impl("check1_order_by_y_and_layer_on_gpu", None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn check1_seeded_order_by_entity_index_is_refused() {
    let test = "check1_seeded_order_by_entity_index_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        check1_order_by_y_impl(test, Some(Fault2d::OrderByEntityIndex)),
        "lower sprite (red) should cover higher (green)",
    );
}

// ---------------------------------------------------------------------------
// Check 3: Blending (alpha over opaque within 1/255; spawn-order invariant)
// ---------------------------------------------------------------------------

struct BlendGame;

impl Game for BlendGame {
    type Args = bool; // reverse spawn order of the two blended sprites
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, reverse: &bool) {
        // Left side (-3, 0): opaque red under half-transparent blue.
        w.spawn((
            BlendCard {
                rgba: RED,
                alpha: false,
                layer: 0,
                key: 0,
            },
            Transform(at(-3.0, 0.0, 0.0)),
        ));
        w.spawn((
            BlendCard {
                rgba: [0, 0, 255, 128],
                alpha: true,
                layer: 0,
                key: 0,
            },
            Transform(at(-3.0, 0.0, 0.0)),
        ));
        // Right side (+3, 0): two overlapping blended sprites, back (key 1) and front (key 2).
        let back = (
            BlendCard {
                rgba: [0, 200, 0, 128],
                alpha: true,
                layer: 0,
                key: 1,
            },
            Transform(at(3.0, 0.0, 0.0)),
        );
        let front = (
            BlendCard {
                rgba: [0, 0, 200, 128],
                alpha: true,
                layer: 0,
                key: 2,
            },
            Transform(at(3.0, 0.0, 0.0)),
        );
        if *reverse {
            w.spawn(front);
            w.spawn(back);
        } else {
            w.spawn(back);
            w.spawn(front);
        }
        // Top (0, +4): opaque sprite at z=+1 blocks an alpha sprite at z=0 behind it;
        // Bottom (0, -4): alpha sprite at z=+1 does NOT write depth, so later alpha at z=0 draws.
        w.spawn((
            BlendCard {
                rgba: YELLOW,
                alpha: false,
                layer: 0,
                key: 0,
            },
            Transform(at(0.0, 4.0, 1.0)),
        ));
        w.spawn((
            BlendCard {
                rgba: [0, 0, 255, 128],
                alpha: true,
                layer: 1,
                key: 0,
            },
            Transform(at(0.0, 4.0, 0.0)),
        ));
        w.spawn((
            BlendCard {
                rgba: [200, 0, 0, 128],
                alpha: true,
                layer: 0,
                key: 1,
            },
            Transform(at(0.0, -4.0, 1.0)),
        ));
        w.spawn((
            BlendCard {
                rgba: [0, 200, 0, 128],
                alpha: true,
                layer: 0,
                key: 2,
            },
            Transform(at(0.0, -4.0, 0.0)),
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &bool) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<BlendCard>(w, |_, c, out| {
            out.look(
                Sprite::cell(0, Vec2::splat(3.0))
                    .tint(c.rgba)
                    .layer(c.layer)
                    .order(Order::Key(c.key))
                    .blend(if c.alpha { Blend::Alpha } else { Blend::Opaque }),
            );
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

fn check3_blending_impl(test: &str, fault: Option<Fault2d>) -> Check {
    let render_one = |reverse: bool| -> Result<Option<Vec<[u8; 4]>>, String> {
        let Some(mut device) = open(test) else {
            return Ok(None);
        };
        attach(&mut device, 0, [256, 256])?;
        let mut sim = Sim::new::<BlendGame>(reverse, 1, Identity::default()).unwrap();
        let mut sprites = Sprites::new(Atlas::flat(8, 1, &[WHITE])).shapes().numbers();
        inject(&mut sprites, fault);
        let mut renderer = new_renderer(sprites, 1);
        let mut v = view(256, 256, 1.0);
        renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        draw(&mut device, renderer.frame(&sim, &v, 1.0, target(0, 1)), 0).map(Some)
    };
    let Some(forward) = render_one(false)? else {
        return Ok(());
    };
    let Some(reversed) = render_one(true)? else {
        return Ok(());
    };

    // Left (-3, 0) -> pixel (80, 128): half-transparent blue [0,0,255,128] over opaque red [255,0,0,255].
    let over = px_at(&forward, 256, 80, 128);
    ensure!(
        near_px(over, [127, 0, 128, 255], 1),
        "half-transparent blue over opaque red gave {over:?}, expected [127, 0, 128, 255] ±1"
    );

    // Top (0, +4) -> pixel (128, 64): opaque yellow at z=+1 blocks blended blue at z=0.
    let occluded = px_at(&forward, 256, 128, 64);
    ensure!(
        occluded == YELLOW,
        "opaque sprite depth did not occlude blended sprite behind it: got {occluded:?}"
    );

    // Bottom (0, -4) -> pixel (128, 192): earlier alpha at z=+1 does NOT write depth, so later alpha at z=0 blends over it.
    let no_depth = px_at(&forward, 256, 128, 192);
    ensure!(
        near_px(no_depth, [50, 100, 0, 255], 1),
        "blended sprite wrote depth or failed to blend over earlier blended sprite: got {no_depth:?}"
    );

    // Right (+3, 0) -> pixel (176, 128): two blended sprites must produce the exact same pixels regardless of spawn order.
    let p_fwd = px_at(&forward, 256, 176, 128);
    let p_rev = px_at(&reversed, 256, 176, 128);
    ensure!(
        p_fwd == p_rev && near_px(p_fwd, [0, 50, 100, 255], 1),
        "two blended sprites differed by spawn order or value: fwd={p_fwd:?}, rev={p_rev:?}, \
         expected [0, 50, 100, 255] ±1"
    );
    Ok(())
}

#[test]
fn check3_alpha_blending_and_spawn_order_invariance_on_gpu() {
    check3_blending_impl(
        "check3_alpha_blending_and_spawn_order_invariance_on_gpu",
        None,
    )
    .unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn check3_seeded_blended_entity_order_is_refused() {
    let test = "check3_seeded_blended_entity_order_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        check3_blending_impl(test, Some(Fault2d::BlendedEntityOrder)),
        "two blended sprites differed by spawn order",
    );
}

// ---------------------------------------------------------------------------
// Check 4: Pivot, flip, pixel region at hand-computed coordinates
// ---------------------------------------------------------------------------

/// 8x8 atlas with 2x2 grid of 4x4 cells:
/// Cell 0 has 4 distinct colour quadrants (TL=RED, TR=GREEN, BL=BLUE, BR=YELLOW).
/// Pixels (5..7, 1..3) are MAGENTA; surrounding cell 1/2/3 pixels are CYAN.
fn asymmetric_atlas() -> Atlas {
    let mut rgba = vec![0u8; 8 * 8 * 4];
    for y in 0..8usize {
        for x in 0..8usize {
            let colour = if x < 4 && y < 4 {
                match (x < 2, y < 2) {
                    (true, true) => RED,
                    (false, true) => GREEN,
                    (true, false) => BLUE,
                    (false, false) => YELLOW,
                }
            } else if (5..7).contains(&x) && (1..3).contains(&y) {
                MAGENTA
            } else {
                CYAN
            };
            let at = (y * 8 + x) * 4;
            rgba[at..at + 4].copy_from_slice(&colour);
        }
    }
    Atlas::new([8, 8], [2, 2], rgba)
}

struct PivotFlipRegionGame;

impl Game for PivotFlipRegionGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &()) {
        // 0: unflipped cell 0 at (-4, 0)
        w.spawn((TransformCard { kind: 0 }, Transform(at(-4.0, 0.0, 0.0))));
        // 1: flip X cell 0 at (0, 0)
        w.spawn((TransformCard { kind: 1 }, Transform(at(0.0, 0.0, 0.0))));
        // 2: flip Y cell 0 at (+4, 0)
        w.spawn((TransformCard { kind: 2 }, Transform(at(4.0, 0.0, 0.0))));
        // 3: pivot at bottom-left corner (0, 0), placed at (0, +4) -> occupies [0, 2] x [4, 6]
        w.spawn((TransformCard { kind: 3 }, Transform(at(0.0, 4.0, 0.0))));
        // 4: pixel rect (5, 1, 2, 2) -> solid MAGENTA at (0, -4)
        w.spawn((TransformCard { kind: 4 }, Transform(at(0.0, -4.0, 0.0))));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<TransformCard>(w, |_, c, out| {
            let sprite = match c.kind {
                0 => Sprite::cell(0, Vec2::splat(2.0)),
                1 => Sprite::cell(0, Vec2::splat(2.0)).flip([true, false]),
                2 => Sprite::cell(0, Vec2::splat(2.0)).flip([false, true]),
                3 => Sprite::cell(0, Vec2::splat(2.0)).pivot(Vec2::new(0.0, 0.0)),
                _ => Sprite::rect(5, 1, 2, 2, Vec2::splat(2.0)),
            };
            out.look(sprite);
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

fn check4_pivot_flip_region_impl(test: &str, fault: Option<Fault2d>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let mut sim = Sim::new::<PivotFlipRegionGame>((), 1, Identity::default()).unwrap();
    let mut sprites = Sprites::new(asymmetric_atlas()).shapes().numbers();
    inject(&mut sprites, fault);
    let mut renderer = new_renderer(sprites, 1);
    let mut v = view(256, 256, 1.0);
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    let pixels = draw(&mut device, renderer.frame(&sim, &v, 1.0, target(0, 1)), 0)?;

    // Hand-computed: 16 px/unit, world (0,0) at (128, 128), y up.
    let world_px = |wx: f32, wy: f32| -> [u8; 4] {
        let x = (128.0 + wx * 16.0) as u32;
        let y = (128.0 - wy * 16.0) as u32;
        px_at(&pixels, 256, x, y)
    };

    // Unflipped cell 0 at (-4, 0): TL=RED, TR=GREEN, BL=BLUE, BR=YELLOW.
    ensure!(world_px(-4.5, 0.5) == RED, "unflipped TL wrong");
    ensure!(world_px(-3.5, 0.5) == GREEN, "unflipped TR wrong");
    ensure!(world_px(-4.5, -0.5) == BLUE, "unflipped BL wrong");
    ensure!(world_px(-3.5, -0.5) == YELLOW, "unflipped BR wrong");

    // Flip X at (0, 0): TL=GREEN, TR=RED, BL=YELLOW, BR=BLUE.
    ensure!(
        world_px(-0.5, 0.5) == GREEN
            && world_px(0.5, 0.5) == RED
            && world_px(-0.5, -0.5) == YELLOW
            && world_px(0.5, -0.5) == BLUE,
        "horizontal flip did not mirror cell: TL={:?}, TR={:?}",
        world_px(-0.5, 0.5),
        world_px(0.5, 0.5)
    );

    // Flip Y at (+4, 0): TL=BLUE, TR=YELLOW, BL=RED, BR=GREEN.
    ensure!(
        world_px(3.5, 0.5) == BLUE
            && world_px(4.5, 0.5) == YELLOW
            && world_px(3.5, -0.5) == RED
            && world_px(4.5, -0.5) == GREEN,
        "vertical flip did not mirror cell: TL={:?}, BL={:?}",
        world_px(3.5, 0.5),
        world_px(3.5, -0.5)
    );

    // Pivot (0, 0) at (0, +4) with size (2, 2): occupies [0, 2] x [4, 6].
    ensure!(
        world_px(0.5, 5.5) == RED
            && world_px(1.5, 4.5) == YELLOW
            && world_px(-0.5, 4.5) == BLACK
            && world_px(0.5, 3.5) == BLACK,
        "corner pivot did not place bottom-left corner at pose: inside={:?}, left={:?}, below={:?}",
        world_px(1.5, 4.5),
        world_px(-0.5, 4.5),
        world_px(0.5, 3.5)
    );

    // Pixel region (5, 1, 2, 2) at (0, -4): solid MAGENTA across whole quad.
    ensure!(
        world_px(-0.5, -3.5) == MAGENTA && world_px(0.5, -4.5) == MAGENTA,
        "pixel region did not show expected rectangle: got {:?}, {:?}",
        world_px(-0.5, -3.5),
        world_px(0.5, -4.5)
    );

    // Also verify a non-grid (prime-sized 7x5) atlas via `Atlas::from_rgba` with `Region::Rect`.
    if fault.is_none() {
        let Some(mut non_grid_dev) = open(test) else {
            return Ok(());
        };
        attach(&mut non_grid_dev, 0, [256, 256])?;
        let mut rgba = vec![0u8; 7 * 5 * 4];
        for y in 0..5usize {
            for x in 0..7usize {
                let c = if (4..6).contains(&x) && (2..4).contains(&y) {
                    MAGENTA
                } else {
                    CYAN
                };
                let i = (y * 7 + x) * 4;
                rgba[i..i + 4].copy_from_slice(&c);
            }
        }
        struct NonGridGame;
        impl Game for NonGridGame {
            type Args = ();
            fn registration() -> Registration {
                Registration::new()
                    .list(exact_game_2d::list())
                    .list(exact_game_render_core::list())
            }
            fn setup(w: &mut World, _: &()) {
                w.spawn(Transform(Pose::IDENTITY));
            }
            fn tick(_: &mut World, _: &Input, _: &()) {}
            fn present(w: &Read, p: &mut Present, _: &Settings) {
                p.each::<Transform>(w, |_, _, out| {
                    out.look(Sprite::rect(4, 2, 2, 2, Vec2::splat(4.0)));
                });
            }
            fn view(_: &Read, v: &mut ViewTick) {
                v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
            }
        }
        let mut sim2 = Sim::new::<NonGridGame>((), 1, Identity::default()).unwrap();
        let mut r2 = new_renderer(
            Sprites::new(Atlas::from_rgba([7, 5], rgba))
                .shapes()
                .numbers(),
            1,
        );
        let mut v2 = view(256, 256, 1.0);
        r2.advance(&mut sim2, &mut [&mut v2], 1, &Settings::default());
        let px2 = draw(
            &mut non_grid_dev,
            r2.frame(&sim2, &v2, 1.0, target(0, 1)),
            0,
        )?;
        ensure!(
            px_at(&px2, 256, 128, 128) == MAGENTA,
            "non-grid 7x5 atlas pixel region did not render MAGENTA, got {:?}",
            px_at(&px2, 256, 128, 128)
        );
    }
    Ok(())
}

#[test]
fn check4_pivot_flip_and_pixel_region_on_gpu() {
    check4_pivot_flip_region_impl("check4_pivot_flip_and_pixel_region_on_gpu", None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn check4_seeded_ignore_flip_pivot_region_is_refused() {
    let test = "check4_seeded_ignore_flip_pivot_region_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        check4_pivot_flip_region_impl(test, Some(Fault2d::IgnoreFlipPivotRegion)),
        "horizontal flip did not mirror cell",
    );
}

// ---------------------------------------------------------------------------
// Check 5: All 6 shapes at 5 hand-computed points each at scales 1 & 2 + outline
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct ShapeArgs {
    which: u8,
    outlined: bool,
    ppu: f32,
}

struct SingleShapeGame;

impl Game for SingleShapeGame {
    type Args = ShapeArgs;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, args: &ShapeArgs) {
        // Place origin at the exact centre of pixel (W/2, H/2) so integer-pixel radii
        // land pixel centres directly on the geometric edge (d == 0 -> coverage == 0.5).
        let half_px = 0.5 / args.ppu;
        w.spawn((
            ShapeItem {
                which: args.which,
                outlined: args.outlined,
            },
            Transform(at(half_px, -half_px, 0.0)),
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &ShapeArgs) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<ShapeItem>(w, |_, item, out| {
            let mut shape = match item.which {
                0 => Shape::circle(3.0, RED),
                1 => Shape::ring(3.0, 1.0, RED),
                2 => Shape::arc(3.0, 1.0, 0.0, PI, RED),
                3 => Shape::rounded_box(Vec2::new(3.0, 2.0), 1.0, RED),
                4 => Shape::line(Vec2::new(4.0, 0.0), 2.0, RED),
                _ => Shape::capsule(Vec2::new(3.0, 0.0), 1.0, RED),
            };
            if item.outlined {
                shape = shape.outline(0.5, GREEN);
            }
            out.look(shape);
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

/// Edge coverage tolerance: within ±4 of 128 (half of 255), i.e., ±1.6%.
const EDGE_TOL: i32 = 4;

fn check5_shapes_impl(test: &str, fault: Option<Fault2d>) -> Check {
    if open(test).is_none() {
        return Ok(());
    }
    for scale in [1.0f32, 2.0] {
        let Some(mut device) = open(test) else {
            return Ok(());
        };
        let dim = (256.0 * scale) as u32;
        let ppu = 16.0 * scale;
        let cx = dim / 2;
        let cy = dim / 2;
        attach(&mut device, 0, [dim, dim])?;
        let mut sim = Sim::new::<SingleShapeGame>(
            ShapeArgs {
                which: 0,
                outlined: false,
                ppu,
            },
            1,
            Identity::default(),
        )
        .unwrap();
        let entity = sim.world().query::<&ShapeItem>().iter().next().unwrap().0;
        let mut sprites = Sprites::without_atlas().shapes().numbers();
        inject(&mut sprites, fault);
        let mut renderer = new_renderer(sprites, 1);
        let mut v = view(256, 256, scale);

        // Helper: sample at local offset (lx, ly) from the shape's pixel-centered pose.
        let sample = |pixels: &[[u8; 4]], lx: f32, ly: f32| -> [u8; 4] {
            let ix = (cx as f32 + lx * ppu).round() as u32;
            let iy = (cy as f32 - ly * ppu).round() as u32;
            px_at(pixels, dim, ix, iy)
        };

        // 5 hand-computed points per shape: (label, lx, ly, expected_rgb, tol).
        // Edge points have exact local distance d == 0 -> coverage 0.5 -> [128, 0, 0, 255] ± EDGE_TOL.
        type SamplePoint = (&'static str, f32, f32, [u8; 4], i32);
        let edge = [128, 0, 0, 255];
        let cases: [(&str, u8, [SamplePoint; 5]); 6] = [
            (
                "circle",
                0,
                [
                    ("centre inside", 0.0, 0.0, RED, 0),
                    ("mid inside", 1.5, 0.0, RED, 0),
                    ("right edge", 3.0, 0.0, edge, EDGE_TOL),
                    ("bbox corner outside", 2.5, 2.5, BLACK, 0),
                    ("far outside", 4.0, 0.0, BLACK, 0),
                ],
            ),
            (
                "ring",
                1,
                [
                    ("hole centre outside", 0.0, 0.0, BLACK, 0),
                    ("midline inside", 3.0, 0.0, RED, 0),
                    ("inner edge", 2.5, 0.0, edge, EDGE_TOL),
                    ("outer edge", 3.5, 0.0, edge, EDGE_TOL),
                    ("far outside", 5.0, 0.0, BLACK, 0),
                ],
            ),
            (
                "arc",
                2,
                [
                    ("top midline inside (angle PI/2)", 0.0, 3.0, RED, 0),
                    ("outer top edge", 0.0, 3.5, edge, EDGE_TOL),
                    ("bottom midline outside (angle -PI/2)", 0.0, -3.0, BLACK, 0),
                    ("hole centre outside", 0.0, 0.0, BLACK, 0),
                    ("right cap edge (y=0, r=3)", 3.0, 0.0, edge, EDGE_TOL),
                ],
            ),
            (
                "box",
                3,
                [
                    ("centre inside", 0.0, 0.0, RED, 0),
                    ("right flat edge", 3.0, 0.0, edge, EDGE_TOL),
                    ("top flat edge", 0.0, 2.0, edge, EDGE_TOL),
                    ("rounded corner outside (2.9, 1.9)", 2.9, 1.9, BLACK, 0),
                    ("far outside", 4.0, 0.0, BLACK, 0),
                ],
            ),
            (
                "line",
                4,
                [
                    ("midline inside", 2.0, 0.0, RED, 0),
                    ("top edge", 2.0, 1.0, edge, EDGE_TOL),
                    ("right butt cap edge", 4.0, 0.0, edge, EDGE_TOL),
                    ("past left cap outside", -0.5, 0.0, BLACK, 0),
                    ("above line outside", 2.0, 1.5, BLACK, 0),
                ],
            ),
            (
                "capsule",
                5,
                [
                    ("midline inside", 1.5, 0.0, RED, 0),
                    ("left cap inside", -0.5, 0.0, RED, 0),
                    ("right cap tip edge", 4.0, 0.0, edge, EDGE_TOL),
                    ("top edge", 1.5, 1.0, edge, EDGE_TOL),
                    ("past right cap outside", 4.5, 0.0, BLACK, 0),
                ],
            ),
        ];

        for (name, which, points) in cases {
            sim.edit(|w| {
                let mut item = w.require_mut::<ShapeItem>(entity);
                item.which = which;
                item.outlined = false;
            });
            renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
            let pixels = draw(&mut device, renderer.frame(&sim, &v, 1.0, target(0, 1)), 0)?;

            for (label, lx, ly, want, tol) in points {
                let got = sample(&pixels, lx, ly);
                ensure!(
                    near_px(got, want, tol),
                    "scale {scale} {name} at {label} ({lx}, {ly}): got {got:?}, want {want:?} ±{tol}"
                );
            }
            if which == 0 {
                let inside_1px = sample(&pixels, 3.0 - 1.0 / ppu, 0.0);
                let outside_1px = sample(&pixels, 3.0 + 1.0 / ppu, 0.0);
                ensure!(
                    inside_1px == RED && outside_1px == BLACK,
                    "scale {scale} circle AA width != 1 px: inside_1px={inside_1px:?}, \
                     outside_1px={outside_1px:?}"
                );
            }
        }

        // Outline width check on circle (radius 3.0, outline width 0.5 -> green from 3.0 to 3.5).
        sim.edit(|w| {
            let mut item = w.require_mut::<ShapeItem>(entity);
            item.which = 0;
            item.outlined = true;
        });
        renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        let pixels = draw(&mut device, renderer.frame(&sim, &v, 1.0, target(0, 1)), 0)?;

        let fill_in = sample(&pixels, 2.5, 0.0);
        let outline_mid = sample(&pixels, 3.25, 0.0);
        let outline_edge = sample(&pixels, 3.5, 0.0);
        let outside = sample(&pixels, 4.0, 0.0);
        ensure!(
            fill_in == RED
                && outline_mid == GREEN
                && near_px(outline_edge, [0, 128, 0, 255], EDGE_TOL)
                && outside == BLACK,
            "scale {scale} outline width check failed: fill={fill_in:?}, outline_mid={outline_mid:?}, \
             outline_edge={outline_edge:?}, outside={outside:?}"
        );
    }
    let _ = FRAC_PI_2;
    Ok(())
}

#[test]
fn check5_all_six_shapes_and_outline_at_scales_1_and_2_on_gpu() {
    check5_shapes_impl(
        "check5_all_six_shapes_and_outline_at_scales_1_and_2_on_gpu",
        None,
    )
    .unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn check5_seeded_circle_as_bounding_box_is_refused() {
    let test = "check5_seeded_circle_as_bounding_box_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        check5_shapes_impl(test, Some(Fault2d::CircleAsBox)),
        "bbox corner outside",
    );
}

// ---------------------------------------------------------------------------
// Check 7 (GPU): Digits pixels match built-in bitmap & -1204 -> -1205 rewrites 1 record
// ---------------------------------------------------------------------------

struct GpuNumberGame;

impl Game for GpuNumberGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((DigitItem { value: -1204 }, Transform(Pose::IDENTITY)));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<DigitItem>(w, |_, item, out| {
            // size = 14/16 at ppu=16 -> 10x14 px per glyph (2x2 screen pixels per bitmap bit).
            out.look(Number::new(item.value, 14.0 / 16.0, WHITE));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

fn verify_number_pixels(pixels: &[[u8; 4]], text: &str) -> Check {
    for (g, ch) in text.chars().enumerate() {
        let bm = glyph_bitmap(ch).ok_or_else(|| format!("no bitmap for {ch}"))?;
        let gx = 128 - (text.len() - g) as u32 * 12;
        let gy = 121u32;
        for (row, &bits) in bm.iter().enumerate() {
            for col in 0..5u32 {
                let lit = (bits >> (4 - col)) & 1 != 0;
                let want = if lit { WHITE } else { BLACK };
                for dy in 0..2 {
                    for dx in 0..2 {
                        let got = px_at(pixels, 256, gx + col * 2 + dx, gy + row as u32 * 2 + dy);
                        ensure!(
                            got == want,
                            "glyph '{ch}' (#{g}) bitmap ({col},{row}) pixel ({dx},{dy}): \
                             got {got:?}, want {want:?}"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

fn check7_digits_gpu_impl(test: &str, fault: Option<Fault2d>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let mut sim = Sim::new::<GpuNumberGame>((), 1, Identity::default()).unwrap();
    let entity = sim.world().query::<&DigitItem>().iter().next().unwrap().0;
    let mut sprites = Sprites::without_atlas().shapes().numbers();
    inject(&mut sprites, fault);
    let mut renderer = new_renderer(sprites, 1);
    let mut v = view(256, 256, 1.0);
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    let pixels = draw(&mut device, renderer.frame(&sim, &v, 1.0, target(0, 1)), 0)?;
    verify_number_pixels(&pixels, "-1204")?;

    sim.edit(|w| w.require_mut::<DigitItem>(entity).value = -1205);
    #[cfg(debug_assertions)]
    let before = renderer.counters().records_written;
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    #[cfg(debug_assertions)]
    {
        let written = renderer.counters().records_written - before;
        ensure!(
            written == 1,
            "changing -1204 to -1205 rewrote {written} records, expected 1"
        );
    }
    let pixels = draw(&mut device, renderer.frame(&sim, &v, 1.0, target(0, 1)), 0)?;
    verify_number_pixels(&pixels, "-1205")?;
    Ok(())
}

#[test]
fn check7_digits_match_bitmap_on_gpu_and_rewrite_one_record() {
    check7_digits_gpu_impl(
        "check7_digits_match_bitmap_on_gpu_and_rewrite_one_record",
        None,
    )
    .unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn check7_gpu_seeded_rewrite_all_glyphs_is_refused() {
    let test = "check7_gpu_seeded_rewrite_all_glyphs_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        check7_digits_gpu_impl(test, Some(Fault2d::RewriteAllGlyphs)),
        "changing -1204 to -1205 rewrote 5 records",
    );
}
