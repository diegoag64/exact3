//! Acceptance checks for baked glyph sets and world-space text.

mod common;

use common::*;
use exact_game_2d::{
    builtin_glyph, builtin_glyph_bitmap, describe, describe_text, Alignment, DrawnKind, Fault2d,
    Glyph, GlyphSet, GlyphSetId, Order, Sprites, Text,
};
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;
use exact_game_render_core::Renderer;
use exact_gpu_device::Capabilities;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Label {
    value: exact_game_core::data::Str<128>,
    lines: u8,
    alignment: u8,
}

components! { saved: [Label], }

struct Labels;
impl Game for Labels {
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
                Label {
                    value: exact_game_core::data::Str::new("0123456789ABCDEF").unwrap(),
                    lines: 1,
                    alignment: (i % 3) as u8,
                },
                Transform(Pose::IDENTITY),
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Label>(w, |_, label, out| {
            let value = if label.lines == 3 {
                "A\nBC\nD"
            } else {
                label.value.as_str()
            };
            let alignment = [Alignment::Start, Alignment::Center, Alignment::End]
                [(label.alignment & 3) as usize];
            let set = if label.alignment & 128 == 0 {
                GlyphSetId::BUILTIN
            } else {
                GlyphSetId::new(7)
            };
            out.look(
                Text::new(value, 7.0, [240, 220, 100, 255])
                    .alignment(alignment)
                    .line_gap(1.0)
                    .order(Order::Key(4))
                    .set(set),
            );
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(32.0)));
    }
}

fn text_report(
    value: &str,
    lines: u8,
    alignment: u8,
    fault: Option<Fault2d>,
) -> (Renderer, Sim, View) {
    let mut sim = Sim::new::<Labels>(1, 1, Identity::default()).unwrap();
    sim.edit(|w| {
        w.query::<&mut Label>().for_each(|mut label| {
            label.value = exact_game_core::data::Str::new(value).unwrap();
            label.lines = lines;
            label.alignment = alignment;
        });
    });
    let mut producer = Sprites::without_atlas().text();
    inject(&mut producer, fault);
    let mut renderer = new_renderer(producer, 1);
    let mut view = view(320, 320, 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    (renderer, sim, view)
}

#[test]
fn printable_ascii_is_the_builtin_set() {
    assert_eq!(builtin_glyph(' ').unwrap().cell, [0, 0, 5, 7]);
    assert_eq!(builtin_glyph('~').unwrap().cell, [94 * 5, 0, 5, 7]);
    assert!(builtin_glyph('\u{7f}').is_none());
}

fn check_layout(fault: Option<Fault2d>) -> Check {
    for alignment in 0..3 {
        for lines in [1, 3] {
            let (renderer, sim, view) = text_report("ABC", lines, alignment, fault);
            let report = renderer.report(&sim, &view, 1.0);
            let text: Vec<_> = report.seen.iter().filter_map(describe_text).collect();
            ensure!(text.len() == 1, "expected one text summary, got {text:?}");
            let text = text[0];
            ensure!(
                text.lines == lines && text.characters == if lines == 1 { 3 } else { 4 },
                "text counts are {text:?}"
            );
            ensure!(text.replaced == 0, "ASCII text replaced a glyph: {text:?}");
            let glyphs = report.seen.iter().filter(|seen| {
                describe(seen).is_some_and(|seen| seen.kind == DrawnKind::TextGlyph)
            });
            let ink = glyphs.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |mut ink, seen| {
                ink[0] = ink[0].min(seen.placed.rect[0]);
                ink[1] = ink[1].min(seen.placed.rect[1]);
                ink[2] = ink[2].max(seen.placed.rect[2]);
                ink[3] = ink[3].max(seen.placed.rect[3]);
                ink
            });
            ensure!(
                text.rect == ink,
                "alignment {alignment} summary {text:?} is not ink {ink:?}"
            );
            let expected_x = if lines == 1 {
                [160.0, 81.25, 2.5][alignment as usize]
            } else {
                [160.0, 107.5, 55.0][alignment as usize]
            };
            ensure!(
                (text.rect[0] - expected_x).abs() < 0.001,
                "alignment {alignment} starts at {}",
                text.rect[0]
            );
        }
    }
    Ok(())
}

#[test]
fn one_and_three_lines_report_their_rectangle_at_each_alignment() {
    check_layout(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_alignment_ignored_is_refused() {
    refused(
        check_layout(Some(Fault2d::TextStarts)),
        "alignment 1 starts",
    );
}

fn custom_set() -> GlyphSet {
    let pixels = vec![255; 8 * 7 * 4];
    GlyphSet::new(
        GlyphSetId::new(7),
        [8, 7],
        pixels,
        8.0,
        7.0,
        '?',
        vec![
            Glyph::new('?', [0, 0, 3, 7], 4.0, Vec2::ZERO),
            Glyph::new('A', [3, 0, 3, 7], 4.0, Vec2::ZERO),
            Glyph::new('V', [6, 0, 2, 7], 3.0, Vec2::ZERO),
        ],
    )
    .kerning(vec![(('A', 'V'), -1.0)])
}

#[test]
fn glyph_set_validation_names_each_fix() {
    let cases: Vec<(GlyphSet, &str)> = vec![
        (
            GlyphSet::new(
                GlyphSetId::new(1),
                [2, 2],
                vec![0; 16],
                2.0,
                1.0,
                'A',
                vec![Glyph::new('A', [1, 0, 2, 2], 2.0, Vec2::ZERO)],
            ),
            "inside the glyph image",
        ),
        (
            GlyphSet::new(
                GlyphSetId::new(1),
                [2, 2],
                vec![0; 16],
                2.0,
                1.0,
                'A',
                vec![
                    Glyph::new('A', [0, 0, 1, 2], 1.0, Vec2::ZERO),
                    Glyph::new('A', [1, 0, 1, 2], 1.0, Vec2::ZERO),
                ],
            ),
            "character appears twice",
        ),
        (
            GlyphSet::new(
                GlyphSetId::new(1),
                [2, 2],
                vec![0; 16],
                2.0,
                1.0,
                'A',
                vec![Glyph::new('A', [0, 0, 1, 2], f32::NAN, Vec2::ZERO)],
            ),
            "advance must be finite",
        ),
    ];
    for (set, sentence) in cases {
        let panic = std::panic::catch_unwind(|| {
            let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
            renderer.add(Sprites::without_atlas().text().glyph_set(set));
        })
        .expect_err("invalid glyph set accepted");
        let message = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap();
        assert!(
            message.contains(sentence),
            "{message:?} did not name {sentence:?}"
        );
    }
}

#[test]
fn kerning_is_applied_once_and_missing_characters_use_the_replacement() {
    struct Custom;
    impl Game for Custom {
        type Args = ();
        fn registration() -> Registration {
            Labels::registration()
        }
        fn setup(w: &mut World, _: &()) {
            w.spawn((
                Label {
                    value: exact_game_core::data::Str::new("AVé").unwrap(),
                    lines: 1,
                    alignment: 0,
                },
                Transform(Pose::IDENTITY),
            ));
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn present(w: &Read, p: &mut Present, _: &Settings) {
            p.each::<Label>(w, |_, _, out| {
                out.look(Text::new("AVé", 8.0, [255; 4]).set(GlyphSetId::new(7)));
            });
        }
        fn view(_: &Read, v: &mut ViewTick) {
            v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(32.0)));
        }
    }
    let mut sim = Sim::new::<Custom>((), 1, Identity::default()).unwrap();
    let mut renderer = new_renderer(Sprites::without_atlas().text().glyph_set(custom_set()), 1);
    let mut view = view(320, 320, 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let report = renderer.report(&sim, &view, 1.0);
    let summary = report.seen.iter().find_map(describe_text).unwrap();
    assert_eq!((summary.characters, summary.replaced), (3, 1));
    assert!(
        (summary.rect[2] - summary.rect[0] - 90.0).abs() < 0.001,
        "kerning applied once: {summary:?}"
    );
}

fn check_text_cost(n: u32, fault: Option<Fault2d>) -> Check {
    let mut sim = Sim::new::<Labels>(n, 1, Identity::default()).unwrap();
    let mut entities = Vec::new();
    sim.world()
        .query::<&Label>()
        .for_each_entity(|e, _| entities.push(e));
    let mut producer = Sprites::without_atlas().text();
    inject(&mut producer, fault);
    let mut renderer = new_renderer(producer, 1);
    let mut view = view(320, 180, 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let before = renderer.counters();
    sim.edit(|w| {
        for entity in entities.iter().take(10) {
            w.require_mut::<Label>(*entity).value =
                exact_game_core::data::Str::new("0123456789ABCDEG").unwrap();
        }
    });
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let after = renderer.counters();
    let records = after.records_written - before.records_written;
    let payloads = after.payloads_written - before.payloads_written;
    ensure!(
        records <= 20 && payloads <= 20,
        "N={n}: ten changed characters wrote {records} records and {payloads} payloads"
    );
    let at_rest = renderer.counters();
    renderer.sync(&sim, &[&view]);
    let after_rest = renderer.counters();
    ensure!(
        after_rest.records_written == at_rest.records_written
            && after_rest.payloads_written == at_rest.payloads_written,
        "N={n}: unchanged text wrote records"
    );
    Ok(())
}

fn owner_records(
    renderer: &Renderer,
    sim: &Sim,
    view: &View,
    owner: &Owner,
) -> Vec<([u32; 2], u64, exact_game_render_core::Placed)> {
    renderer
        .report(sim, view, 1.0)
        .seen
        .into_iter()
        .filter(|seen| &seen.owner == owner)
        .map(|seen| (seen.record.words, seen.record.sort, seen.placed))
        .collect()
}

fn edit_cost_case(n: u32, before_value: &str, after_value: &str) -> Check {
    let mut sim = Sim::new::<Labels>(n, 1, Identity::default()).unwrap();
    let mut entities = Vec::new();
    sim.world()
        .query::<&Label>()
        .for_each_entity(|entity, _| entities.push(entity));
    let changed = entities[0];
    sim.edit(|world| {
        world.require_mut::<Label>(changed).value =
            exact_game_core::data::Str::new(before_value).unwrap()
    });
    let mut renderer = new_renderer(Sprites::without_atlas().text(), 1);
    let mut incremental_view = view(320, 180, 1.0);
    renderer.advance(
        &mut sim,
        &mut [&mut incremental_view],
        0,
        &Settings::default(),
    );
    let counters = renderer.counters();
    sim.edit(|world| {
        world.require_mut::<Label>(changed).value =
            exact_game_core::data::Str::new(after_value).unwrap()
    });
    renderer.advance(
        &mut sim,
        &mut [&mut incremental_view],
        0,
        &Settings::default(),
    );
    let writes = renderer.counters().records_written - counters.records_written;
    let bound = if before_value.len() == after_value.len() {
        3
    } else {
        after_value.chars().count() as u64 + 1
    };
    ensure!(
        writes <= bound,
        "N={n} {before_value:?}->{after_value:?} wrote {writes} records"
    );

    let mut fresh = Sim::new::<Labels>(n, 1, Identity::default()).unwrap();
    fresh.edit(|world| {
        world.require_mut::<Label>(changed).value =
            exact_game_core::data::Str::new(after_value).unwrap()
    });
    let mut fresh_renderer = new_renderer(Sprites::without_atlas().text(), 1);
    let mut fresh_view = view(320, 180, 1.0);
    fresh_renderer.advance(&mut fresh, &mut [&mut fresh_view], 0, &Settings::default());
    ensure!(
        owner_records(&renderer, &sim, &incremental_view, &Owner::Entity(changed))
            == owner_records(
                &fresh_renderer,
                &fresh,
                &fresh_view,
                &Owner::Entity(changed)
            ),
        "N={n} incremental records differ from fresh layout for {after_value:?}"
    );
    Ok(())
}

#[test]
fn text_edit_cost_matches_fresh_layout_for_insertions_deletion_and_replacement() {
    let cases = [
        ("AV0123456789ABCD", "AW0123456789ABCD"),
        ("AV0123456789ABCD", "XAV0123456789ABCD"),
        ("AV0123456789ABCD", "AV0123456789ABCDX"),
        ("AV0123456789ABCD", "AV0123456789ABC"),
    ];
    for n in [1_000, 8_000] {
        for (before, after) in cases {
            edit_cost_case(n, before, after).unwrap();
        }
    }
}

#[cfg(debug_assertions)]
fn supplied_edit_cost_case(
    n: u32,
    before_value: &str,
    after_value: &str,
    fault: Option<Fault2d>,
) -> Check {
    let mut sim = Sim::new::<Labels>(n, 1, Identity::default()).unwrap();
    let changed = sim.world().query::<&Label>().iter().next().unwrap().0;
    sim.edit(|world| {
        let mut label = world.require_mut::<Label>(changed);
        label.value = exact_game_core::data::Str::new(before_value).unwrap();
        label.alignment = 129;
    });
    let incremental_digest = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut producer = Sprites::without_atlas()
        .glyph_set(custom_set())
        .text()
        .watch_glyph_payloads(incremental_digest.clone());
    inject(&mut producer, fault);
    let mut renderer = new_renderer(producer, 1);
    let mut incremental_view = view(320, 180, 1.0);
    renderer.advance(
        &mut sim,
        &mut [&mut incremental_view],
        0,
        &Settings::default(),
    );
    let counters = renderer.counters();
    sim.edit(|world| {
        world.require_mut::<Label>(changed).value =
            exact_game_core::data::Str::new(after_value).unwrap()
    });
    renderer.advance(
        &mut sim,
        &mut [&mut incremental_view],
        0,
        &Settings::default(),
    );
    let writes = renderer.counters().records_written - counters.records_written;
    ensure!(
        writes <= after_value.chars().count() as u64 + 1,
        "supplied N={n} {before_value:?}->{after_value:?} wrote {writes} records"
    );

    let mut fresh = Sim::new::<Labels>(n, 1, Identity::default()).unwrap();
    fresh.edit(|world| {
        let mut label = world.require_mut::<Label>(changed);
        label.value = exact_game_core::data::Str::new(after_value).unwrap();
        label.alignment = 129;
    });
    let fresh_digest = std::rc::Rc::new(std::cell::Cell::new(0));
    let producer = Sprites::without_atlas()
        .glyph_set(custom_set())
        .text()
        .watch_glyph_payloads(fresh_digest.clone());
    let mut fresh_renderer = new_renderer(producer, 2);
    let mut fresh_view = view(320, 180, 1.0);
    fresh_renderer.advance(&mut fresh, &mut [&mut fresh_view], 0, &Settings::default());
    ensure!(
        owner_records(&renderer, &sim, &incremental_view, &Owner::Entity(changed))
            == owner_records(
                &fresh_renderer,
                &fresh,
                &fresh_view,
                &Owner::Entity(changed)
            ),
        "supplied N={n} incremental records differ for {after_value:?}"
    );
    ensure!(
        incremental_digest.get() == fresh_digest.get(),
        "supplied N={n} glyph payload bytes differ for {after_value:?}"
    );
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn supplied_proportional_kerned_edit_cost_matches_glyph_payloads() {
    for n in [1_000, 8_000] {
        for (before, after) in [("AVAVA", "AVAAA"), ("AVAVA", "VAVA")] {
            supplied_edit_cost_case(n, before, after, None).unwrap();
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_supplied_payload_mismatch_is_refused() {
    refused(
        supplied_edit_cost_case(1_000, "AVAVA", "AVAAA", Some(Fault2d::TextStarts)),
        "incremental records differ",
    );
}

#[test]
fn ten_of_a_thousand_texts_write_only_their_changed_characters() {
    check_text_cost(1_000, None).unwrap();
    check_text_cost(8_000, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_whole_string_rewrite_is_refused() {
    refused(
        check_text_cost(1_000, Some(Fault2d::RewriteAllText)),
        "wrote 170 records",
    );
}

#[test]
#[should_panic(expected = "use a pinned app node for longer text")]
fn text_past_the_inline_bound_is_refused_with_its_fix() {
    Text::new(&"x".repeat(129), 1.0, [255; 4]);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn built_in_text_pixels_match_the_report() {
    use common::gpu::{attach, draw, open};
    let test = "built_in_text_pixels_match_the_report";
    let Some(mut device) = open(test) else {
        return;
    };
    attach(&mut device, 0, [320, 320]).unwrap();
    let (mut renderer, sim, view) = text_report("A", 1, 0, None);
    let summary = renderer
        .report(&sim, &view, 1.0)
        .seen
        .iter()
        .find_map(describe_text)
        .unwrap();
    let pixels = draw(
        &mut device,
        renderer.frame(&sim, &view, 1.0, target(0, 1)),
        0,
    )
    .unwrap();
    let coloured = pixels
        .iter()
        .filter(|pixel| **pixel == [240, 220, 100, 255])
        .count();
    let bits = builtin_glyph_bitmap('A')
        .unwrap()
        .iter()
        .map(|row| row.count_ones() as usize)
        .sum::<usize>();
    let texel = (summary.rect[2] - summary.rect[0]) / 5.0;
    let expected = (bits as f32 * texel * texel).round() as isize;
    assert!((coloured as isize - expected).abs() <= 32, "pixel count {coloured} must match report-derived {expected} within the predeclared raster tolerance 32; {summary:?}");
}

#[test]
fn two_views_lay_out_one_text_from_their_own_cameras() {
    struct Two;
    impl Game for Two {
        type Args = ();
        fn registration() -> Registration {
            Labels::registration()
        }
        fn setup(w: &mut World, _: &()) {
            w.spawn((
                Label {
                    value: exact_game_core::data::Str::new("A").unwrap(),
                    lines: 1,
                    alignment: 0,
                },
                Transform(Pose::IDENTITY),
            ));
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn present(w: &Read, p: &mut Present, _: &Settings) {
            p.each::<Label>(w, |_, _, out| {
                out.look(Text::new("A", 1.0, [255; 4]));
            });
        }
        fn view(_: &Read, v: &mut ViewTick) {
            let x = v.anchor("camera").map_or(0.0, |r| r.x);
            v.camera(Camera::new(
                exact_game_core::math::Pose {
                    translation: exact_game_core::math::Vec3::new(x, 0.0, 0.0),
                    ..Pose::IDENTITY
                },
                Lens::orthographic(16.0),
            ));
        }
    }
    let mut sim = Sim::new::<Two>((), 1, Identity::default()).unwrap();
    let mut a = view(320, 320, 1.0).with_anchor(
        "camera",
        Rect {
            x: -2.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        },
    );
    let mut b = View::new(
        ViewId(1),
        Size {
            width: 320.0,
            height: 320.0,
        },
        1.0,
    )
    .with_anchor(
        "camera",
        Rect {
            x: 2.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        },
    );
    let mut renderer = new_renderer(Sprites::without_atlas().text(), 1);
    renderer.advance(&mut sim, &mut [&mut a, &mut b], 1, &Settings::default());
    let left = renderer
        .report(&sim, &a, 1.0)
        .seen
        .iter()
        .find_map(describe_text)
        .unwrap()
        .rect;
    let right = renderer
        .report(&sim, &b, 1.0)
        .seen
        .iter()
        .find_map(describe_text)
        .unwrap()
        .rect;
    assert_ne!(left, right);
}
