//! Hostless acceptance checks for `exact-game-2d`:
//! ordering, W10 incremental Y-order cost, digits diffing, batching bounds,
//! shader validation, look report decoding, frame repeatability, refusals, and
//! exhaustive field coverage.

mod common;

use common::*;
use exact_game_2d::{
    describe, glyph_bitmap, Atlas, Blend, DrawnKind, Fault2d, Number, Order, PixelArt, Shape,
    Sprite, Sprites, Text, FONT_ATLAS_SIZE, GLYPH_SIZE,
};
use exact_game_core::math::{Pose, Quat, Vec2, Vec3};
use exact_game_core::*;
#[cfg(debug_assertions)]
use exact_game_render_core::RenderFault;
use exact_game_render_core::{LookReport, Place, Renderer, Seen};
use exact_gpu_device::{encode, Capabilities};

const COLOURS: [[u8; 4]; 4] = [
    [255, 255, 255, 255],
    [60, 200, 90, 255],
    [10, 20, 30, 255],
    [0, 0, 0, 0],
];

// ---------------------------------------------------------------------------
// Existing sprite checks (layer/entity order, placement, tint, atlas refusals)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Card {
    layer: i32,
    cell: u32,
    badge: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Mover {
    step_y: f32,
    active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Counter {
    value: i64,
    digits: u8,
    zero_pad: bool,
    layer: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct MixedItem {
    kind: u32,
    layer: i32,
    alpha: bool,
}

components! {
    saved: [Card, Mover, Counter, MixedItem],
}

const LAYERS: [i32; 6] = [2, 0, 1, 0, 2, 1];

struct Deck;

impl Game for Deck {
    type Args = u32;

    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }

    fn setup(w: &mut World, cards: &u32) {
        for i in 0..*cards {
            let card = Card {
                layer: LAYERS[i as usize % LAYERS.len()],
                cell: 0,
                badge: 0,
            };
            w.spawn((card, Transform(at(i as f32, 0.0, 0.0))));
        }
    }

    fn tick(_: &mut World, _: &Input, _: &u32) {}

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Card>(w, |entity, card, out| {
            let sprite = Sprite::cell(card.cell as u16, Vec2::new(1.0, 0.5))
                .tint([255, 128, 0, 255])
                .layer(card.layer as i16);
            if card.badge != 0 {
                let pose = w.require::<Transform>(entity).0;
                out.instance("badge").look(sprite.clone()).look(Place(pose));
            }
            out.look(sprite);
        });
    }

    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(64.0)));
    }
}

fn dealt(cards: u32, edit: impl FnOnce(&mut World, &[Entity]), unsorted: bool) -> LookReport {
    let mut sim = Sim::new::<Deck>(cards, 1, Identity::default()).unwrap();
    let mut entities = Vec::new();
    sim.world()
        .query::<&Card>()
        .for_each_entity(|entity, _| entities.push(entity));
    sim.edit(|w| edit(w, &entities));
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(
        Sprites::new(Atlas::flat(16, 2, &COLOURS))
            .shapes()
            .numbers(),
    );
    #[cfg(debug_assertions)]
    if unsorted {
        renderer.inject(RenderFault::Unsorted);
    }
    let _ = unsorted;
    let mut v = view(256, 256, 1.0);
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    renderer.report(&sim, &v, 1.0)
}

fn key(seen: &Seen) -> (i32, u32) {
    let index = match &seen.owner {
        Owner::Entity(entity) => entity.index,
        Owner::Instance { .. } => u32::MAX,
    };
    (seen.placed.layer, index)
}

fn sprites_are_drawn_in_order(unsorted: bool) -> Check {
    let badge = |w: &mut World, cards: &[Entity]| {
        w.require_mut::<Card>(cards[1]).badge = 1;
        w.require_mut::<Card>(cards[4]).badge = 1;
    };
    let report = dealt(12, badge, unsorted);
    let keys: Vec<(i32, u32)> = report.seen.iter().map(key).collect();
    if keys.len() != 14 {
        return Err(format!("{} sprites are reported, not 14", keys.len()));
    }
    let mut sorted = keys.clone();
    sorted.sort();
    match keys == sorted {
        true => Ok(()),
        false => Err(format!("sprites are drawn in the order {keys:?}")),
    }
}

#[test]
fn sprites_are_drawn_by_layer_then_by_entity_with_instances_last() {
    sprites_are_drawn_in_order(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_sprites_drawn_in_the_order_they_were_made_are_refused() {
    refused(
        sprites_are_drawn_in_order(true),
        "sprites are drawn in the order",
    );
}

fn near(rect: [f32; 4], want: [f32; 4]) -> bool {
    rect.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3)
}

#[test]
fn a_sprite_lands_where_its_pose_and_its_size_put_it() {
    let pose = |w: &mut World, cards: &[Entity]| {
        w.require_mut::<Transform>(cards[1]).0.scale = Vec3::new(2.0, 2.0, 1.0);
        let turn = Quat::from_axis_angle(Vec3::Z, core::f32::consts::FRAC_PI_2);
        w.require_mut::<Transform>(cards[2]).0.rotation = turn;
    };
    let report = dealt(3, pose, false);
    let rect = |index: u32| {
        let of = |seen: &&Seen| key(seen).1 == index;
        report.seen.iter().find(of).unwrap().placed.rect
    };
    assert_eq!(rect(0), [126.0, 127.0, 130.0, 129.0]);
    assert_eq!(rect(1), [128.0, 126.0, 136.0, 130.0]);
    assert!(near(rect(2), [135.0, 126.0, 137.0, 130.0]), "{:?}", rect(2));
    assert!(report.seen.iter().all(|seen| seen.placed.depth == 0.5));
}

#[test]
fn a_sprites_colour_is_its_cells_times_its_tint() {
    let cells = |w: &mut World, cards: &[Entity]| {
        w.require_mut::<Card>(cards[1]).cell = 1;
        w.require_mut::<Card>(cards[2]).cell = 2;
    };
    let report = dealt(3, cells, false);
    let mut tints: Vec<(u32, [u8; 4])> = report
        .seen
        .iter()
        .map(|seen| (key(seen).1, seen.placed.tint))
        .collect();
    tints.sort();
    let want = [
        (0, [255, 128, 0, 255]),
        (1, [60, 100, 0, 255]),
        (2, [10, 10, 0, 255]),
    ];
    assert_eq!(tints, want);
}

#[test]
fn a_flat_atlas_holds_its_colours_cell_by_cell() {
    let atlas = Atlas::flat(16, 2, &COLOURS);
    assert_eq!(atlas.cells(), 4);
    for (cell, colour) in COLOURS.iter().enumerate() {
        assert_eq!(atlas.colour(cell as u32), *colour);
    }
}

#[test]
#[should_panic(expected = "pass four bytes a pixel")]
fn an_atlas_of_too_few_bytes_is_refused() {
    Atlas::new([64, 64], [4, 4], vec![0; 64 * 64 * 3]);
}

#[test]
#[should_panic(expected = "make each cell a whole number of pixels")]
fn a_grid_that_does_not_divide_its_atlas_is_refused() {
    Atlas::new([64, 64], [5, 4], vec![0; 64 * 64 * 4]);
}

#[test]
#[should_panic(expected = "name a cell the atlas has")]
fn a_sprite_of_a_cell_the_atlas_lacks_is_refused() {
    dealt(
        1,
        |w, cards| w.require_mut::<Card>(cards[0]).cell = 9,
        false,
    );
}

// ---------------------------------------------------------------------------
// Shader validation via Naga (hostless)
// ---------------------------------------------------------------------------

#[test]
fn assembled_2d_shader_validates_with_naga() {
    use naga::valid::{Capabilities as NagaCaps, ValidationFlags, Validator};
    let renderer = new_renderer(
        Sprites::new(Atlas::flat(16, 2, &COLOURS))
            .shapes()
            .numbers(),
        1,
    );
    let shaders = renderer.shaders();
    assert_eq!(shaders.len(), 1);
    let shader = &shaders[0];
    let module = naga::front::wgsl::parse_str(&shader.text).unwrap_or_else(|e| {
        let line = e
            .location(&shader.text)
            .map(|l| shader.line(l.line_number as usize));
        panic!("WGSL parse failed at line {line:?}: {}", e.message());
    });
    let mut validator = Validator::new(ValidationFlags::all(), NagaCaps::empty());
    validator.validate(&module).unwrap_or_else(|e| {
        let line = e
            .location(&shader.text)
            .map(|l| shader.line(l.line_number as usize));
        panic!("WGSL validation failed at line {line:?}: {}", e.as_inner());
    });
}

// ---------------------------------------------------------------------------
// Check 2: Order costs what moved (W10) at N = 1,000 and N = 64,000
// ---------------------------------------------------------------------------

#[cfg(debug_assertions)]
struct Field;

#[cfg(debug_assertions)]
impl Game for Field {
    type Args = u32;

    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }

    fn setup(w: &mut World, n: &u32) {
        for i in 0..*n {
            let y = (i as f32) * 0.01;
            w.spawn((
                Mover {
                    step_y: 0.0,
                    active: false,
                },
                Transform(at((i % 32) as f32, y, 0.0)),
            ));
        }
    }

    fn tick(w: &mut World, _: &Input, _: &u32) {
        let mut q = w.query::<(&Mover, &mut Transform)>();
        for (_, (m, mut t)) in q.iter() {
            if m.active {
                t.0.translation.y += m.step_y;
            }
        }
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Mover>(w, |_, _, out| {
            out.look(Sprite::cell(0, Vec2::splat(0.5)).order(Order::Y));
        });
    }

    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(64.0)));
    }
}

#[cfg(debug_assertions)]
const MOVERS: u32 = 10;
/// Predeclared per-mover byte bound for `Order::Y`:
/// 40 B pose + 20 B record + at most 1,281 order entries (4 B each) across
/// removal merge + insertion split = 5,184 B, rounded to 5,200 B per mover.
#[cfg(debug_assertions)]
const ORDER_BYTES_PER_MOVER: u64 = 5_200;

#[cfg(debug_assertions)]
fn check_order_cost(fault: Option<Fault2d>) -> Check {
    for n in [1_000u32, 64_000] {
        let mut sim = Sim::new::<Field>(n, 1, Identity::default()).unwrap();
        let mut entities = Vec::new();
        sim.world()
            .query::<&Mover>()
            .for_each_entity(|e, _| entities.push(e));
        let stride = n / MOVERS;
        sim.edit(|w| {
            for i in 0..MOVERS {
                let mut m = w.require_mut::<Mover>(entities[(i * stride) as usize]);
                m.step_y = 0.25;
                m.active = true;
            }
        });
        let mut sprites = Sprites::new(Atlas::flat(8, 2, &COLOURS)).shapes().numbers();
        inject(&mut sprites, fault);
        let mut renderer = new_renderer(sprites, 1);
        let mut host = Host::new(&[[256, 256]]);
        let mut v = view(256, 256, 1.0);
        // Settle initial records and poses.
        renderer.advance(&mut sim, &mut [&mut v], 2, &Settings::default());
        host.submit(&renderer.frame(&sim, &v, 1.0, target(0, 1)))?;

        // Tick with 10 movers: record writes must equal 10, bytes bounded by O(10).
        let before = renderer.counters();
        renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        let after = renderer.counters();
        let records = after.records_written - before.records_written;
        let visits = after.producer_pose_visits - before.producer_pose_visits;
        let payloads = after.payloads_written - before.payloads_written;
        let marked = after.bytes_uploaded - before.bytes_uploaded;
        let bound = ORDER_BYTES_PER_MOVER * MOVERS as u64;
        eprintln!(
            "CHECK 2 N={n} K={MOVERS}: records_written={records}, payloads_written={payloads}, \
             bytes_uploaded={marked} (bound={bound})"
        );
        ensure!(
            records == MOVERS as u64,
            "N={n}: expected {MOVERS} order-updated records, got {records}"
        );
        ensure!(
            visits == MOVERS as u64,
            "producer visits {visits}, expected {MOVERS}"
        );
        ensure!(
            payloads == 0,
            "N={n}: moving Order::Y sprites should rewrite 0 payloads, got {payloads}"
        );
        ensure!(
            marked <= bound,
            "N={n}: moving {MOVERS} sprites marked {marked} bytes, bound {bound}"
        );

        // Stop moving: tick+1 settles poses (0 records), tick+2 uploads 0 bytes.
        sim.edit(|w| {
            for i in 0..MOVERS {
                w.require_mut::<Mover>(entities[(i * stride) as usize])
                    .active = false;
            }
        });
        let before_settle = renderer.counters();
        renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        let after_settle = renderer.counters();
        ensure!(
            after_settle.records_written - before_settle.records_written == 0,
            "N={n}: stopped sprites rewrote {} records on settle tick",
            after_settle.records_written - before_settle.records_written
        );
        let before_rest = renderer.counters();
        renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        let after_rest = renderer.counters();
        ensure!(
            after_rest.bytes_uploaded - before_rest.bytes_uploaded == 0
                && after_rest.records_written - before_rest.records_written == 0
                && after_rest.producer_pose_visits == before_rest.producer_pose_visits,
            "N={n}: world at rest marked {} bytes and {} records",
            after_rest.bytes_uploaded - before_rest.bytes_uploaded,
            after_rest.records_written - before_rest.records_written
        );
    }
    Ok(())
}

#[test]
#[cfg(debug_assertions)]
fn check2_order_by_y_costs_what_moved_at_two_sizes() {
    check_order_cost(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn check2_seeded_full_resort_is_refused() {
    refused(
        check_order_cost(Some(Fault2d::FullResort)),
        "expected 10 order-updated records",
    );
}

// ---------------------------------------------------------------------------
// Check 3 (partial): Blend::Add refusal until render-core adds Blend::Add
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Check 6: Arc sweeping by Track (not built — render-core lacks tick in globals)
// ---------------------------------------------------------------------------

#[test]
fn check6_arc_track_not_built_reported() {
    eprintln!(
        "NOT BUILT: check6_arc_track: exact-game-render-core exposes no current `tick` in \
         `ExactGlobals` or `ViewMath`, so a producer cannot evaluate `Track::at(tick, phase)` \
         on the GPU or in `Producer::report` with zero bytes uploaded in the ticks between."
    );
}

// ---------------------------------------------------------------------------
// Check 7 (hostless): Digits report, bitmap completeness, and 1-glyph diffing
// ---------------------------------------------------------------------------

struct CounterGame;

impl Game for CounterGame {
    type Args = ();

    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }

    fn setup(w: &mut World, _: &()) {
        w.spawn((
            Counter {
                value: -1204,
                digits: 0,
                zero_pad: false,
                layer: 2,
            },
            Transform(Pose::IDENTITY),
        ));
    }

    fn tick(_: &mut World, _: &Input, _: &()) {}

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Counter>(w, |_, c, out| {
            out.look(
                Number::new(c.value, 14.0 / 16.0, [255, 200, 100, 255])
                    .digits(c.digits)
                    .zero_pad(c.zero_pad)
                    .layer(c.layer as i16)
                    .order(Order::Key(5)),
            );
        });
        p.global(|out| {
            out.instance("repeat-label")
                .look(Text::new("FRAME", 0.75, [255; 4]).layer(-1))
                .look(Place(at(-2.0, -4.0, 0.0)));
        });
    }

    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

fn check_digits_hostless(fault: Option<Fault2d>) -> Check {
    assert_eq!(GLYPH_SIZE, [5, 7]);
    assert_eq!(FONT_ATLAS_SIZE, [70, 7]);
    for ch in [
        '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '-', '.', ':', '%',
    ] {
        let bm = glyph_bitmap(ch).ok_or_else(|| format!("missing glyph {ch}"))?;
        ensure!(bm.iter().any(|&row| row != 0), "empty bitmap for {ch}");
    }
    ensure!(
        glyph_bitmap('A').is_none(),
        "unexpected letter in digit font"
    );

    let mut sim = Sim::new::<CounterGame>((), 1, Identity::default()).unwrap();
    let entity = sim.world().query::<&Counter>().iter().next().unwrap().0;
    let mut sprites = Sprites::without_atlas().shapes().numbers();
    inject(&mut sprites, fault);
    let mut renderer = new_renderer(sprites, 1);
    let mut v = view(256, 256, 1.0);
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());

    let report = renderer.report(&sim, &v, 1.0);
    ensure!(
        report.seen.len() == 5,
        "expected 5 glyphs for -1204, got {}",
        report.seen.len()
    );
    let want_chars = ['4', '0', '2', '1', '-'];
    for (i, (seen, &want_ch)) in report.seen.iter().zip(&want_chars).enumerate() {
        let info = describe(seen).ok_or("describe returned None for Number glyph")?;
        ensure!(
            info.kind == DrawnKind::Glyph(want_ch)
                && info.layer == 2
                && info.order == Order::Key(5)
                && info.colour == [255, 200, 100, 255],
            "glyph {i} reported {info:?}, expected {want_ch}"
        );
        // Fourteen line pixels give 1.75 pixels per font row, ending at the baseline.
        let x0 = 128.0 - (i as f32 + 1.0) * 10.5;
        let want_rect = [x0, 115.75, x0 + 8.75, 128.0];
        ensure!(
            near(info.rect, want_rect),
            "glyph {i} ({want_ch}) rect {:?}, expected {want_rect:?}",
            info.rect
        );
    }

    // Change -1204 -> -1205: only 1 glyph record should be rewritten.
    sim.edit(|w| w.require_mut::<Counter>(entity).value = -1205);
    #[cfg(debug_assertions)]
    let before = renderer.counters();
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    #[cfg(debug_assertions)]
    {
        let after = renderer.counters();
        let written_records = after.records_written - before.records_written;
        let written_payloads = after.payloads_written - before.payloads_written;
        ensure!(
            written_records == 1 && written_payloads == 1,
            "changing -1204 to -1205 rewrote {written_records} records and {written_payloads} \
         payloads, expected 1 each"
        );
    }
    // Check zero_pad and minimum digits.
    sim.edit(|w| {
        let mut c = w.require_mut::<Counter>(entity);
        c.value = 42;
        c.digits = 4;
        c.zero_pad = true;
    });
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    let report = renderer.report(&sim, &v, 1.0);
    let chars: Vec<DrawnKind> = report
        .seen
        .iter()
        .map(|s| describe(s).unwrap().kind)
        .collect();
    ensure!(
        chars
            == vec![
                DrawnKind::Glyph('2'),
                DrawnKind::Glyph('4'),
                DrawnKind::Glyph('0'),
                DrawnKind::Glyph('0'),
            ],
        "zero-padded 42 reported {chars:?}"
    );
    Ok(())
}

#[test]
fn check7_digits_report_and_incremental_single_glyph_update() {
    check_digits_hostless(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn check7_seeded_rewrite_all_glyphs_is_refused() {
    refused(
        check_digits_hostless(Some(Fault2d::RewriteAllGlyphs)),
        "changing -1204 to -1205 rewrote 5 records",
    );
}

// ---------------------------------------------------------------------------
// Check 8: Batching bound for 10,000 mixed sprites and shapes on 3 layers
// ---------------------------------------------------------------------------

struct Crowd;

impl Game for Crowd {
    type Args = u32;

    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }

    fn setup(w: &mut World, n: &u32) {
        for i in 0..*n {
            w.spawn((
                MixedItem {
                    kind: i % 8,
                    layer: (i % 3) as i32,
                    alpha: (i / 3) % 2 == 1,
                },
                Transform(at((i % 100) as f32 * 0.2, (i / 100) as f32 * 0.2, 0.0)),
            ));
        }
    }

    fn tick(_: &mut World, _: &Input, _: &u32) {}

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<MixedItem>(w, |_, item, out| {
            let blend = if item.alpha {
                Blend::Alpha
            } else {
                Blend::Opaque
            };
            let layer = item.layer as i16;
            let colour = [200, 120, 80, if item.alpha { 128 } else { 255 }];
            match item.kind {
                0 | 1 => {
                    out.look(
                        Sprite::cell(0, Vec2::splat(0.5))
                            .tint(colour)
                            .layer(layer)
                            .blend(blend),
                    );
                }
                2 => {
                    out.look(Shape::circle(0.25, colour).layer(layer).blend(blend));
                }
                3 => {
                    out.look(Shape::ring(0.25, 0.05, colour).layer(layer).blend(blend));
                }
                4 => {
                    out.look(
                        Shape::arc(0.25, 0.05, 0.0, 2.0, colour)
                            .layer(layer)
                            .blend(blend),
                    );
                }
                5 => {
                    out.look(
                        Shape::rounded_box(Vec2::splat(0.2), 0.05, colour)
                            .layer(layer)
                            .blend(blend),
                    );
                }
                6 => {
                    out.look(
                        Shape::line(Vec2::new(0.3, 0.1), 0.05, colour)
                            .layer(layer)
                            .blend(blend),
                    );
                }
                _ => {
                    out.look(
                        Shape::capsule(Vec2::new(0.2, 0.2), 0.05, colour)
                            .layer(layer)
                            .blend(blend),
                    );
                }
            }
        });
    }

    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(64.0)));
    }
}

/// Predeclared draw bound for 10,000 mixed sprites & shapes across 3 layers and
/// 2 blend states: 10,000 looks plus 3,750 opaque shape rims, with chunks of
/// 256..=512 entries: ceil(13_750/256) + 2 batches <= 60.
const MAX_BATCH_DRAWS: u64 = 60;

fn check_batching(fault: Option<Fault2d>) -> Check {
    let mut sim = Sim::new::<Crowd>(10_000, 1, Identity::default()).unwrap();
    let mut sprites = Sprites::new(Atlas::flat(8, 2, &COLOURS)).shapes().numbers();
    inject(&mut sprites, fault);
    let mut renderer = new_renderer(sprites, 1);
    let mut host = Host::new(&[[256, 256]]);
    let mut v = view(256, 256, 1.0);
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    let report = renderer.report(&sim, &v, 1.0);
    ensure!(
        report.totals.records == 13_750 && report.seen.len() == 10_000,
        "expected 13,750 records for 10,000 looks, got {}",
        report.totals.records
    );
    #[cfg(debug_assertions)]
    let before = renderer.counters().draws;
    let frame = renderer.frame(&sim, &v, 1.0, target(0, 1));
    host.submit(&frame)?;
    let draws = report.totals.draws;
    #[cfg(debug_assertions)]
    assert_eq!(draws, renderer.counters().draws - before);
    eprintln!(
        "CHECK 8: 10,000 mixed sprites & shapes across 3 layers -> draws={draws} \
         (report.totals.draws={}, bound={MAX_BATCH_DRAWS})",
        report.totals.draws
    );
    ensure!(
        draws == report.totals.draws && (2..=MAX_BATCH_DRAWS).contains(&draws),
        "10,000 mixed records drew in {draws} draws (bound {MAX_BATCH_DRAWS})"
    );
    // Verify the look report decodes every kind cleanly.
    let mut kinds = [0u32; 7];
    for seen in &report.seen {
        let info = describe(seen).ok_or("describe returned None")?;
        match info.kind {
            DrawnKind::Sprite => kinds[0] += 1,
            DrawnKind::Circle => kinds[1] += 1,
            DrawnKind::Ring => kinds[2] += 1,
            DrawnKind::Arc => kinds[3] += 1,
            DrawnKind::Box => kinds[4] += 1,
            DrawnKind::Line => kinds[5] += 1,
            DrawnKind::Capsule => kinds[6] += 1,
            DrawnKind::Glyph(_) => {}
            _ => panic!("unexpected 2D kind"),
        }
    }
    ensure!(
        kinds.iter().all(|&c| c > 0),
        "not all sprite/shape kinds reported: {kinds:?}"
    );
    Ok(())
}

#[test]
fn check8_ten_thousand_mixed_sprites_and_shapes_draw_in_bounded_batches() {
    check_batching(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn check8_seeded_one_draw_per_record_is_refused() {
    refused(check_batching(Some(Fault2d::OneDrawPerRecord)), "drew in");
}

// ---------------------------------------------------------------------------
// Check 9: Frames repeat across two independent runs
// ---------------------------------------------------------------------------

struct RepeatGame;

impl Game for RepeatGame {
    type Args = ();

    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }

    fn setup(w: &mut World, _: &()) {
        for i in 0..16u32 {
            w.spawn((
                Mover {
                    step_y: if i % 2 == 0 { 0.1 } else { -0.15 },
                    active: true,
                },
                Transform(at(i as f32 * 0.5 - 4.0, (i as f32) * 0.2 - 1.5, 0.0)),
            ));
        }
        w.spawn((
            Counter {
                value: -10,
                digits: 3,
                zero_pad: false,
                layer: 2,
            },
            Transform(at(0.0, 4.0, 0.0)),
        ));
    }

    fn tick(w: &mut World, _: &Input, _: &()) {
        let mut q = w.query::<(&Mover, &mut Transform)>();
        for (_, (m, mut t)) in q.iter() {
            if m.active {
                t.0.translation.y += m.step_y;
            }
        }
        drop(q);
        let mut c = w.query::<&mut Counter>();
        for (_, mut counter) in c.iter() {
            counter.value += 1;
        }
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Mover>(w, |entity, _, out| {
            let idx = entity.index;
            out.look(
                Sprite::cell((idx % 2) as u16, Vec2::splat(0.8))
                    .order(Order::Y)
                    .blend(if idx % 3 == 0 {
                        Blend::Alpha
                    } else {
                        Blend::Opaque
                    })
                    .tint([255, 200, 150, if idx % 3 == 0 { 160 } else { 255 }])
                    .flip([idx % 2 == 1, idx % 4 == 2])
                    .pivot(Vec2::new(0.5, 0.0)),
            );
            if idx % 4 == 0 {
                out.look(
                    Shape::circle(0.4, [100, 200, 255, 200])
                        .outline(0.05, [255, 255, 255, 255])
                        .layer(1)
                        .order(Order::Y)
                        .blend(Blend::Alpha),
                );
            }
        });
        p.each::<Counter>(w, |_, c, out| {
            out.look(
                Number::new(c.value, 0.75, [255, 255, 255, 255])
                    .digits(c.digits)
                    .layer(c.layer as i16),
            );
        });
    }

    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

fn run_repeat_script(renderer: &mut Renderer) -> Result<Vec<Vec<u8>>, String> {
    let mut sim = Sim::new::<RepeatGame>((), 42, Identity::default()).unwrap();
    let mut host = Host::new(&[[256, 256]]);
    let mut v = view(256, 256, 1.0);
    PixelArt::new([128, 128])
        .integer_scale([8, 9, 10, 255])
        .snapping()
        .parallax(-1, 0.0)
        .attach(renderer, v.id());
    let mut frames = Vec::new();
    for _ in 0..20 {
        renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        for phase in [0.5, 1.0] {
            let frame = renderer.frame(&sim, &v, phase, target(0, 1));
            host.submit(&frame)?;
            frames.push(encode(&frame));
        }
    }
    Ok(frames)
}

fn check_frames_repeat(fault: Option<Fault2d>) -> Check {
    let make = || {
        Sprites::new(Atlas::flat(8, 2, &COLOURS))
            .shapes()
            .numbers()
            .text()
            .pixel_art(
                PixelArt::new([128, 128])
                    .integer_scale([8, 9, 10, 255])
                    .snapping()
                    .parallax(-1, 0.0),
            )
    };
    let mut s1 = make();
    let mut s2 = make();
    inject(&mut s1, fault);
    inject(&mut s2, fault);
    let mut r1 = new_renderer(s1, 1);
    let mut r2 = new_renderer(s2, 2);
    let a = run_repeat_script(&mut r1)?;
    let b = run_repeat_script(&mut r2)?;
    for (n, (fa, fb)) in a.iter().zip(&b).enumerate() {
        ensure!(
            fa == fb,
            "two runs of one script encode different frames at step {n}"
        );
    }
    Ok(())
}

#[test]
fn check9_two_runs_of_one_script_encode_identical_frames() {
    check_frames_repeat(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn check9_seeded_address_in_payload_is_refused() {
    refused(
        check_frames_repeat(Some(Fault2d::AddressInPayload)),
        "two runs of one script encode different frames",
    );
}

#[test]
fn number_handles_zero_i64_min_and_right_aligned_padding() {
    let mut sim = Sim::new::<CounterGame>((), 1, Identity::default()).unwrap();
    let entity = sim.world().query::<&Counter>().iter().next().unwrap().0;
    let mut renderer = new_renderer(Sprites::without_atlas().shapes().numbers(), 1);
    let mut v = view(256, 256, 1.0);

    // Space-padded (zero_pad = false) digits=4, value=5 -> single '5' at column zero from the right.
    sim.edit(|w| {
        let mut c = w.require_mut::<Counter>(entity);
        c.value = 5;
        c.digits = 4;
        c.zero_pad = false;
    });
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    let report = renderer.report(&sim, &v, 1.0);
    assert_eq!(report.seen.len(), 1);
    let d = describe(&report.seen[0]).unwrap();
    assert_eq!(d.kind, DrawnKind::Glyph('5'));
    assert!(near(d.rect, [117.5, 115.75, 126.25, 128.0]));

    // i64::MIN must not overflow (20 glyphs: '-' + 19 digits).
    sim.edit(|w| {
        let mut c = w.require_mut::<Counter>(entity);
        c.value = i64::MIN;
        c.digits = 0;
    });
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    let report = renderer.report(&sim, &v, 1.0);
    let text: String = report
        .seen
        .iter()
        .rev()
        .map(|s| match describe(s).unwrap().kind {
            DrawnKind::Glyph(ch) => ch,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(text, i64::MIN.to_string());
}

#[test]
#[should_panic(expected = "inside the atlas")]
fn an_out_of_bounds_pixel_region_is_refused() {
    struct BadRect;
    impl Game for BadRect {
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
                out.look(Sprite::rect(6, 0, 4, 4, Vec2::ONE));
            });
        }
        fn view(_: &Read, v: &mut ViewTick) {
            v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
        }
    }
    let mut sim = Sim::new::<BadRect>((), 1, Identity::default()).unwrap();
    let mut renderer = new_renderer(
        Sprites::new(Atlas::from_rgba([7, 5], vec![255; 7 * 5 * 4]))
            .shapes()
            .numbers(),
        1,
    );
    let mut v = view(64, 64, 1.0);
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
}

// ---------------------------------------------------------------------------
// Measurement: bytes uploaded for 10,000 sprites when 100 move
// ---------------------------------------------------------------------------

#[test]
#[cfg(debug_assertions)]
fn measure_bytes_for_10000_sprites_when_100_move() {
    for y_sorted in [false, true] {
        let mut sim = Sim::new::<Field>(10_000, 1, Identity::default()).unwrap();
        let mut entities = Vec::new();
        sim.world()
            .query::<&Mover>()
            .for_each_entity(|e, _| entities.push(e));
        sim.edit(|w| {
            for i in 0..100u32 {
                let mut m = w.require_mut::<Mover>(entities[(i * 100) as usize]);
                m.step_y = if y_sorted { 0.25 } else { 0.0 };
                m.active = true;
            }
            if !y_sorted {
                // Move in x only so Order::Y keys don't change, simulating pure pose movement.
                for i in 0..100u32 {
                    let e = entities[(i * 100) as usize];
                    w.require_mut::<Transform>(e).0.translation.x += 0.25;
                }
            }
        });
        let mut renderer = new_renderer(
            Sprites::new(Atlas::flat(8, 2, &COLOURS)).shapes().numbers(),
            1,
        );
        let mut host = Host::new(&[[256, 256]]);
        let mut v = view(256, 256, 1.0);
        renderer.advance(&mut sim, &mut [&mut v], 2, &Settings::default());
        host.submit(&renderer.frame(&sim, &v, 1.0, target(0, 1)))
            .unwrap();
        if !y_sorted {
            sim.edit(|w| {
                for i in 0..100u32 {
                    let e = entities[(i * 100) as usize];
                    w.require_mut::<Transform>(e).0.translation.x += 0.25;
                }
            });
        }
        let before = renderer.counters();
        renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        let after = renderer.counters();
        let frame = renderer.frame(&sim, &v, 1.0, target(0, 1));
        host.submit(&frame).unwrap();
        let frame_bytes = written(&frame);
        let label = if y_sorted {
            "100 move in Y (Order::Y)"
        } else {
            "100 move in X (pose only, no Y change)"
        };
        eprintln!(
            "MEASURE 10,000 sprites ({label}): sync marked {} bytes, frame wrote {frame_bytes} \
             bytes (poses={}, records={}, payloads={})",
            after.bytes_uploaded - before.bytes_uploaded,
            after.poses_written - before.poses_written,
            after.records_written - before.records_written,
            after.payloads_written - before.payloads_written
        );
    }
}
