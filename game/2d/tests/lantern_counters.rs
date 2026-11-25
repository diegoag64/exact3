#![cfg(not(target_arch = "wasm32"))]
mod common;
use exact_game_2d::{describe, DrawnKind};
use exact_game_core::{data, Owner, Settings, Size, View, ViewId};
use exact_game_lantern_field::{sprites, start, Args, Round};
use exact_game_render_core::Renderer;
use exact_gpu_device::Device;

/// Draws the first game's counters with `score` on the board and compares them with
/// the label. `score` is in the game's seconds; the fixture runs at 60 ticks a second.
fn check(_old: bool, score: u64) -> Result<(), String> {
    let mut device = common::gpu::open("first-game counters").expect("an adapter");
    let mut sim = start(Args::default(), 0);
    sim.edit(|w| w.resource_mut::<Round>().score_ticks = score * 60);
    let before = sim.hash();
    let producer = sprites();
    #[cfg(debug_assertions)]
    let producer = {
        let mut producer = producer;
        if _old {
            producer.seed_number_metrics();
        }
        producer
    };
    let mut renderer = Renderer::new(Default::default(), device.generation(), 1);
    renderer.add(producer);
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 640.0,
            height: 360.0,
        },
        1.0,
    );
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    common::gpu::attach(&mut device, 0, [640, 360])?;
    let frame = renderer.frame(&sim, &view, 1.0, common::target(0, device.generation()));
    let pixels = common::gpu::draw(&mut device, frame, 0)?;
    let rows = |start: usize, end: usize| {
        (0..48)
            .filter(|&y| (start..end).any(|x| pixels[y * 640 + x] == [255; 4]))
            .collect::<Vec<_>>()
    };
    let label = rows(400, 500);
    for (name, start, end) in [("score", 500, 550), ("clock", 40, 120)] {
        let number = rows(start, end);
        eprintln!(
            "{name} drawn cap/baseline {:?}/{:?}; label {:?}/{:?}",
            number.first(),
            number.last(),
            label.first(),
            label.last()
        );
        if number.first() != Some(&8)
            || number.last() != Some(&24)
            || number.first() != label.first()
            || number.last() != label.last()
        {
            return Err(format!("{name} drawn cap/baseline differs from label"));
        }
    }
    let report = renderer.report(&sim, &view, 1.0);
    let bounds = |name: &str| {
        let mut rect = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for seen in &report.seen {
            if !matches!(&seen.owner, Owner::Instance { key, .. } if key.as_ref() == data::encode(&name.to_owned()))
            {
                continue;
            }
            if let Some(row) = describe(seen) {
                if matches!(row.kind, DrawnKind::TextGlyph | DrawnKind::Glyph(_)) {
                    rect = [
                        rect[0].min(row.rect[0]),
                        rect[1].min(row.rect[1]),
                        rect[2].max(row.rect[2]),
                        rect[3].max(row.rect[3]),
                    ];
                }
            }
        }
        rect
    };
    let label = bounds("score-label");
    for name in ["score", "clock"] {
        let rect = bounds(name);
        eprintln!("{name}: {rect:?}; SCORE {label:?}");
        if rect[1] != label[1] || rect[3] != label[3] {
            return Err(format!(
                "{name} cap/baseline differs from label: {rect:?} / {label:?}"
            ));
        }
        if !(rect[0] > 0.0 && rect[2] < 640.0 && rect[1] > 0.0 && rect[3] < 360.0) {
            return Err(format!("{name} is outside the view: {rect:?}"));
        }
        if name == "score" && rect[0] <= label[2] {
            return Err("score overlaps label".into());
        }
    }
    assert_eq!(sim.hash(), before, "looking changes no world pin");
    Ok(())
}
#[test]
fn counters_share_the_labels_baseline_and_stay_inside_the_view() {
    check(false, 0).unwrap();
}
/// A score of two and of three digits grows leftward from its anchor, toward the label.
#[test]
fn a_score_of_three_digits_stays_clear_of_its_label() {
    for score in [99, 100, 900] {
        check(false, score).unwrap_or_else(|why| panic!("score {score}: {why}"));
    }
}
#[test]
#[cfg(debug_assertions)]
fn seeded_centered_counters_are_refused() {
    let refusal = check(true, 0).expect_err("centered numbers must fail the baseline check");
    assert!(refusal.contains("cap/baseline"), "{refusal}");
}
