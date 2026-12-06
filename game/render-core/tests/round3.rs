//! Refused frames preserve pending work and named attachments.
#![cfg(not(target_arch = "wasm32"))]
use crate::common;
use common::device::*;
use common::*;
use exact_game_2d::{Atlas, Sprites};
use exact_game_render_core::*;
use exact_gpu_device::Capabilities;
use std::panic::{catch_unwind, AssertUnwindSafe};

pub(super) fn refusal(f: impl FnOnce()) -> Result<String, String> {
    let panic = catch_unwind(AssertUnwindSafe(f))
        .err()
        .ok_or("schedule accepted")?;
    Ok(panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default())
}

struct InvalidBatch {
    sprites: Sprites,
    bad: Option<PipelineId>,
}
impl Producer for InvalidBatch {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.sprites.register(r);
        self.bad = Some(
            r.pipeline(
                Pipeline::new(Role::Color, "sprite_vertex", &[VertexFormat::Float32x2])
                    .fragment("sprite_fragment"),
            ),
        );
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        self.sprites.sync(c, out);
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.sprites.draw(role, pass);
        if pass.name() == "bad-batch" {
            pass.draw(Batch::new(self.bad.unwrap(), self.sprites.quad().unwrap()).range(0, 99));
        }
    }
    fn report(&self, v: &ViewMath, out: &mut Reported<'_>) {
        self.sprites.report(v, out);
    }
}

fn transaction(test: &str, fault: Option<RenderFault>, first: bool, batch: bool) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let (mut sim, mut v) = (stage(1), view(256, 256));
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(InvalidBatch {
        sprites: Sprites::new(Atlas::flat(1, 5, &[WHITE; 5])),
        bad: None,
    });
    inject(&mut r, fault);
    advance(&mut r, &mut sim, &mut [&mut v], 2);
    if !first {
        draw(&mut device, r.frame(&sim, &v, 1.0, target(0, 1)), 0)?;
    }
    direct(&mut sim, 0, |a| a.lit = 1);
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    let passes = if batch {
        vec![
            ScheduledPass::color(),
            ScheduledPass::color().named("bad-batch"),
        ]
    } else {
        vec![
            ScheduledPass::color(),
            ScheduledPass::color()
                .named("missing-input")
                .reads(&["shade"]),
        ]
    };
    let before = r.counters();
    let diagnostic = refusal(|| {
        r.frame_scheduled(&sim, &v, 1.0, target(0, 1), &passes);
    })?;
    let unchanged = r.counters() == before;
    let pixels = draw(&mut device, r.frame(&sim, &v, 1.0, target(0, 1)), 0)?;
    ensure!(
        pixels[128 * 256 + 128] == WHITE,
        "pending tint lost after refusal"
    );
    ensure!(unchanged, "refused frame changed counters");
    // Draw/passes/frame bytes of the refused attempt must not be counted.
    let after = r.counters();
    ensure!(
        after.draws == before.draws + 1 && after.passes == before.passes + 1,
        "refused frame changed counters"
    );
    let name = if batch { "bad-batch" } else { "missing-input" };
    ensure!(
        diagnostic.contains(name),
        "refusal omitted pass name: {diagnostic}"
    );
    Ok(())
}
#[test]
fn refused_schedule_preserves_uploads_and_creation_commands() {
    for first in [false, true] {
        transaction("refused_schedule", None, first, false).unwrap();
    }
}
#[test]
fn every_batch_is_collected_before_preparation() {
    for first in [false, true] {
        transaction("refused_batch", None, first, true).unwrap();
    }
}

fn target_names(fault: Option<RenderFault>, kind: bool) -> Check {
    let (mut sim, mut v) = (stage(0), view(256, 256));
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    inject(&mut r, fault);
    advance(&mut r, &mut sim, &mut [&mut v], 2);
    let a = ScheduledPass::color().target(PassTarget::Color("a", [64, 64]));
    let middle = if kind {
        ScheduledPass::depth_only().target(PassTarget::Depth("a", [64, 64]))
    } else {
        ScheduledPass::color().target(PassTarget::Color("a", [128, 128]))
    };
    let before = r.counters();
    let message = refusal(|| {
        r.frame_scheduled(
            &sim,
            &v,
            1.0,
            target(0, 1),
            &[a, middle, a.clear(None, false)],
        );
    })?;
    ensure!(
        message.contains("`a`"),
        "refusal omitted target name: {message}"
    );
    ensure!(r.counters() == before, "target refusal changed counters");
    let frame = r.frame_scheduled(&sim, &v, 1.0, target(0, 1), &[a, a, a.clear(None, false)]);
    Host::new(&[[256, 256]]).submit(&frame)?;
    Ok(())
}
#[test]
fn a_target_name_has_one_size_and_kind_in_a_schedule() {
    for kind in [false, true] {
        target_names(None, kind).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_preparation_before_schedule_or_batch_validation_is_refused() {
    for batch in [false, true] {
        for first in [false, true] {
            refused(
                transaction(
                    "seeded_early_prepare",
                    Some(RenderFault::PrepareBeforeCheck),
                    first,
                    batch,
                ),
                if first {
                    "device refuses"
                } else {
                    "pending tint lost"
                },
            );
        }
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_conflicting_target_declarations_are_refused() {
    for kind in [false, true] {
        refused(
            target_names(Some(RenderFault::TargetAliases), kind),
            "schedule accepted",
        );
    }
}

#[test]
fn an_ordinary_view_does_not_probe_an_attached_pixel_views_configuration() {
    use exact_game_2d::PixelArt;
    use exact_game_core::{Size, View, ViewId};
    use exact_gpu_device::Command;

    let (mut sim, mut pixel) = (stage(1), view(64, 64));
    let mut ordinary = View::new(
        ViewId(1),
        Size {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    );
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    let grid = PixelArt::new([16, 8]).integer_scale([1, 2, 3, 255]);
    r.add(Sprites::new(Atlas::flat(1, 5, &[WHITE; 5])).pixel_art(grid.clone()));
    grid.attach(&mut r, pixel.id());
    advance(&mut r, &mut sim, &mut [&mut pixel, &mut ordinary], 0);
    let has_viewport = |frame: exact_gpu_device::Frame| {
        frame
            .commands
            .iter()
            .any(|cmd| matches!(cmd, Command::SetViewport(_)))
    };
    let viewport = [0.0, 16.0, 64.0, 48.0];
    assert_eq!(
        r.report(&sim, &pixel, 1.0).virtual_rect(viewport),
        [0.0, 0.0, 16.0, 8.0],
    );
    assert!(has_viewport(r.frame(&sim, &pixel, 1.0, target(0, 1))));
    #[cfg(debug_assertions)]
    let before = {
        assert!(r.pixel_view_probes() > 0);
        (r.pixel_view_probes(), r.pixel_view_comparisons())
    };
    assert_eq!(
        r.report(&sim, &ordinary, 1.0).virtual_rect(viewport),
        viewport
    );
    assert!(!has_viewport(r.frame(&sim, &ordinary, 1.0, target(1, 1))));
    #[cfg(debug_assertions)]
    assert_eq!((r.pixel_view_probes(), r.pixel_view_comparisons()), before);
}

#[test]
#[cfg(debug_assertions)]
fn retiring_one_views_target_visits_only_that_seat_and_keeps_shared_depth() {
    use exact_game_core::{Size, View, ViewId};
    use exact_gpu_device::{Command, Kind, SampleCount};

    for n in [8, 64] {
        for samples in [SampleCount::One, SampleCount::Four] {
            let mut r = Renderer::new(Capabilities::default(), 1, 1);
            r.add(Sprites::new(Atlas::flat(1, 5, &[WHITE; 5])));
            r.msaa(samples);
            let mut sim = stage(1);
            let mut views: Vec<_> = (0..n)
                .map(|id| {
                    let width = if id < 2 { 64 } else { 64 + id };
                    View::new(
                        ViewId(id),
                        Size {
                            width: width as f32,
                            height: 64.0,
                        },
                        1.0,
                    )
                })
                .collect();
            advance(
                &mut r,
                &mut sim,
                &mut views.iter_mut().collect::<Vec<_>>(),
                0,
            );
            for (id, view) in (0..n).zip(&views) {
                r.frame(&sim, view, 1.0, target(id, 1));
            }
            let released = |frame: exact_gpu_device::Frame| {
                frame
                    .commands
                    .iter()
                    .filter(|c| matches!(c, Command::Destroy(Kind::Texture, _)))
                    .count()
            };
            let before = r.counters().target_visits;
            let one = r.retire_view_target(target(0, 1), ViewId(0));
            assert_eq!(r.counters().target_visits - before, 2);
            assert_eq!(released(one), 0);
            assert!(!r.wants_frame(&sim, &views[1]));

            // The general retirement path clears every matching stamp. Use its
            // real seat walk as the excess-work seed for a view-owned target.
            let before = r.counters().target_visits;
            let all = r.retire(target(1, 1));
            assert_eq!(r.counters().target_visits - before, u64::from(n) + 1);
            assert_eq!(
                released(all),
                if samples == SampleCount::One { 1 } else { 2 }
            );
        }
    }
}

#[test]
fn repeated_msaa_on_a_clear_only_renderer_keeps_textures_owned_until_retirement() {
    use exact_gpu_device::{Command, Kind, SampleCount};

    let (mut sim, mut v) = (stage(0), view(64, 64));
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.msaa(SampleCount::Four);
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    let created = |frame: exact_gpu_device::Frame| {
        frame
            .commands
            .into_iter()
            .filter_map(|cmd| match cmd {
                Command::CreateTexture(texture, desc) if desc.samples == SampleCount::Four => {
                    Some(texture)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let textures = created(r.frame(&sim, &v, 1.0, target(0, 1)));
    assert_eq!(textures.len(), 2);
    r.msaa(SampleCount::Four);
    assert!(created(r.frame(&sim, &v, 1.0, target(0, 1))).is_empty());
    let retired = r.retire_view_target(target(0, 1), v.id());
    for texture in textures {
        assert!(retired.commands.contains(&Command::Destroy(
            Kind::Texture,
            exact_gpu_device::Handle::new(texture.index, texture.generation)
        )));
    }
}
