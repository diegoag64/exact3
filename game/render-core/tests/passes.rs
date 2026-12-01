//! What a schedule and a pipeline carry, drawn on this machine's GPU: a depth pass
//! from another camera into a texture that a colour pass reads, a pipeline that
//! blends beside one that does not, and poses a producer holds. Each `seeded_`
//! test is a failure a check must refuse. Where the machine has no adapter, each
//! test reports itself not run, by name.
#![cfg(not(target_arch = "wasm32"))]

use crate::common;

use common::device::*;
use common::yard::*;
use common::*;
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::Capabilities;

fn settings() -> Settings {
    Settings::default()
}

fn at(x: f32, y: f32, z: f32, scale: [f32; 2]) -> Pose {
    Pose {
        translation: Vec3::new(x, y, z),
        scale: Vec3::new(scale[0], scale[1], 1.0),
        ..Pose::IDENTITY
    }
}

/// A renderer of the yard's producers.
fn renderer(fault: Option<RenderFault>) -> Renderer {
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(Grounds::default());
    renderer.add(Blockers::default());
    renderer.add(Panes::default());
    renderer.add(Strips::default());
    renderer.add(exact_game_drift::meshes());
    inject(&mut renderer, fault);
    renderer
}

/// The pixels of a rectangle of the yard, given by its centre and its size in
/// units, shrunk (or grown, below zero) by `margin` pixels at each edge.
fn inside(centre: [f32; 2], size: [f32; 2], margin: f32) -> impl Fn(usize) -> bool {
    let [left, top] = yard_pixel(centre[0] - size[0] * 0.5, centre[1] + size[1] * 0.5);
    let [right, bottom] = yard_pixel(centre[0] + size[0] * 0.5, centre[1] - size[1] * 0.5);
    move |at: usize| {
        let (x, y) = ((at % 256) as f32 + 0.5, (at / 256) as f32 + 0.5);
        x >= left + margin && x < right - margin && y >= top + margin && y < bottom - margin
    }
}

// A depth pass from another camera into a texture, then a colour pass that reads it.

/// How far the second camera leans from straight down, about the y axis.
const LEAN: f32 = core::f32::consts::FRAC_PI_4;
/// The blocker: its centre, how high it stands over the ground, and its size.
const BLOCKER: ([f32; 2], f32, [f32; 2]) = ([3.0, 1.0], 2.0, [4.0, 3.0]);

fn a_colour_pass_reads_a_depth_pass(test: &str, fault: Option<RenderFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let (mut sim, mut view) = (yard(), view(256, 256));
    // A ground that fills the view, and a blocker two units over it.
    prop(&mut sim, 0, [0; 4], at(0.0, 0.0, 0.0, [16.0, 16.0]));
    let ([x, y], height, size) = BLOCKER;
    prop(&mut sim, 1, [0; 4], at(x, y, height, size));
    let mut renderer = renderer(fault);
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());

    // The schedule: depth alone, from a camera that leans a quarter turn's half
    // toward +x, into a texture; then the view's colour pass, which reads it.
    let lean = Pose {
        rotation: Quat::from_axis_angle(Vec3::Y, LEAN),
        ..Pose::IDENTITY
    };
    let second = Camera::new(lean, Lens::orthographic(16.0));
    let shade = PassTarget::Depth("shade", [256, 256]);
    let schedule = [
        ScheduledPass::depth_only()
            .camera(*ViewMath::of(&second, [256, 256]).matrix())
            .target(shade),
        ScheduledPass::color().reads(&["shade"]),
    ];
    let report = renderer.report(&sim, &view, 1.0);
    ensure!(
        report.totals.draws == 1
            && report.seen.len() == 1
            && report.seen[0].placed.rect == [0.0, 0.0, 256.0, 256.0],
        "shadow report does not cover the pictured ground"
    );
    let scheduled = renderer.report_scheduled(&sim, &view, 1.0, &schedule);
    let before = renderer.counters();
    let frame = renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), &schedule);
    ensure!(
        scheduled.totals.draws == 2
            && renderer.counters().draws - before.draws == scheduled.totals.draws,
        "shadow report counts different draws than the picture"
    );
    let read = draw(&mut device, frame, 0)?;

    // By hand. The second camera looks along (-sin, 0, -cos) of its lean, so the
    // ground point that the blocker stands between it and the camera is the
    // blocker's, moved against that direction's x by the blocker's height times
    // the lean's tangent: two units toward -x. A plane parallel to the ground
    // keeps its shape. The view shows 16 pixels a unit, the origin at its centre.
    let shift = height * LEAN.tan();
    let footprint = [x - shift, y];
    let counts = count(&read);
    let (dark, lit) = (counts.get(&SHADED).copied(), counts.get(&LIT).copied());
    eprintln!("PIXELS: {dark:?} shaded, {lit:?} lit, of {}", read.len());
    ensure!(
        counts.keys().all(|colour| [SHADED, LIT].contains(colour)),
        "the ground is drawn in other colours than lit and shaded: {counts:?}"
    );
    // The tolerance, stated before the run: a pixel is what the footprint says
    // unless it is within two pixels of the footprint's edge. The depth texture
    // has 16 texels a unit across the second camera's view, which the lean
    // spreads to 1.4 pixels of ground each.
    let (within, beyond) = (inside(footprint, size, 2.0), inside(footprint, size, -2.0));
    for (at, pixel) in read.iter().enumerate() {
        let (x, y) = (at % 256, at / 256);
        ensure!(
            !within(at) || *pixel == SHADED,
            "the pixel at {x}, {y} is inside the blocker's footprint and is lit"
        );
        ensure!(
            beyond(at) || *pixel == LIT,
            "the pixel at {x}, {y} is outside the blocker's footprint and is shaded"
        );
    }
    let area = (size[0] * 16.0 * size[1] * 16.0) as i64;
    let edge = 2 * 2 * ((size[0] + size[1]) * 16.0) as i64;
    let dark = dark.unwrap_or(0);
    ensure!(
        (dark - area).abs() <= edge,
        "{dark} pixels are shaded, and the footprint is {area} within {edge}"
    );
    Ok(())
}

#[test]
fn a_ground_is_shaded_where_a_depth_pass_from_another_camera_saw_a_blocker() {
    let test = "a_ground_is_shaded_where_a_depth_pass_from_another_camera_saw_a_blocker";
    a_colour_pass_reads_a_depth_pass(test, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_depth_pass_drawn_from_the_views_camera_is_refused() {
    let test = "seeded_a_depth_pass_drawn_from_the_views_camera_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        a_colour_pass_reads_a_depth_pass(test, Some(RenderFault::PassFromViewCamera)),
        "is outside the blocker's footprint and is shaded",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_depth_only_pipeline_that_writes_no_depth_is_refused() {
    let test = "seeded_a_depth_only_pipeline_that_writes_no_depth_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        a_colour_pass_reads_a_depth_pass(test, Some(RenderFault::DepthOnlyDry)),
        "is inside the blocker's footprint and is lit",
    );
}

/// The mesh's depth-only pipeline writes depth: the fixture's prop, drawn into
/// the same depth pass, shades the ground behind each of its three parts, and is
/// drawn itself in the colour pass where it stands.
fn a_mesh_is_drawn_into_a_depth_pass(test: &str, fault: Option<RenderFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let (mut sim, mut view) = (yard(), view(256, 256));
    prop(&mut sim, 0, [0; 4], at(0.0, 0.0, 0.0, [16.0, 16.0]));
    // The prop stands at (3, 1), two units over the ground.
    prop(&mut sim, 4, [0; 4], at(3.0, 1.0, 2.0, [1.0, 1.0]));
    let mut renderer = renderer(fault);
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());
    let lean = Pose {
        rotation: Quat::from_axis_angle(Vec3::Y, LEAN),
        ..Pose::IDENTITY
    };
    let second = Camera::new(lean, Lens::orthographic(16.0));
    let schedule = [
        ScheduledPass::depth_only()
            .camera(*ViewMath::of(&second, [256, 256]).matrix())
            .target(PassTarget::Depth("shade", [256, 256])),
        ScheduledPass::color().reads(&["shade"]),
    ];
    let frame = renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), &schedule);
    let read = draw(&mut device, frame, 0)?;
    let pixel = |x: f32, y: f32| {
        let [x, y] = yard_pixel(x, y);
        read[y as usize * 256 + x as usize]
    };
    // By hand. Each part's shade is the part moved two units toward -x. The base
    // is 3 by 1.5 about the prop; the second part a unit square about (-1, 1.25)
    // from it; the third 0.5 by 1.5 about (1.25, 1.5) from it. Each point below
    // is in a part's shade and not under the prop itself.
    let [base, left, right] = exact_game_drift::PARTS.map(|part| part.3);
    let wanted = [
        ("the base's shade", pixel(0.0, 1.0), SHADED),
        ("the second part's shade", pixel(0.0, 2.25), SHADED),
        ("the third part's shade", pixel(2.25, 3.0), SHADED),
        ("the ground past every shade", pixel(-3.0, -3.0), LIT),
        ("the ground between two shades", pixel(1.0, 2.25), LIT),
        ("the prop's base", pixel(3.0, 1.0), base),
        ("the prop's second part", pixel(2.0, 2.25), left),
        ("the prop's third part", pixel(4.25, 2.5), right),
    ];
    for (what, found, colour) in wanted {
        ensure!(found == colour, "{what} is {found:?}, not {colour:?}");
    }
    Ok(())
}

#[test]
fn a_mesh_shades_the_ground_through_its_depth_only_pipeline() {
    let test = "a_mesh_shades_the_ground_through_its_depth_only_pipeline";
    a_mesh_is_drawn_into_a_depth_pass(test, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_mesh_whose_depth_only_pipeline_writes_no_depth_is_refused() {
    let test = "seeded_a_mesh_whose_depth_only_pipeline_writes_no_depth_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        a_mesh_is_drawn_into_a_depth_pass(test, Some(RenderFault::DepthOnlyDry)),
        "the base's shade is [204, 204, 204, 255]",
    );
}

// Blend is part of a pipeline's description.

fn a_blended_pane_covers_by_its_alpha(test: &str, fault: Option<RenderFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let (mut sim, mut view) = (yard(), view(256, 256));
    // A red pane four units square at the origin, and a blue one of alpha 128,
    // nearer, over its right half and two units past it.
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 128]);
    prop(&mut sim, 2, blue, at(2.0, 0.0, 1.0, [4.0, 4.0]));
    prop(&mut sim, 2, red, at(0.0, 0.0, 0.0, [4.0, 4.0]));
    let mut renderer = renderer(fault);
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());
    let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
    // The opaque pane is drawn first, through one pipeline; the blended one
    // after it, through another.
    let pipelines = |command: &&exact_gpu_device::Command| {
        matches!(command, exact_gpu_device::Command::SetPipeline(_))
    };
    ensure!(
        frame.commands.iter().filter(pipelines).count() == 2,
        "the two panes are not drawn through two pipelines"
    );
    let read = draw(&mut device, frame, 0)?;
    let pixel = |x: f32, y: f32| {
        let [x, y] = yard_pixel(x, y);
        read[y as usize * 256 + x as usize]
    };
    // By hand: over red, blue covers by 128 / 255; over the cleared target it
    // covers black. The tolerance: two of 255 in each channel.
    let near = |pixel: [u8; 4], want: [u8; 4]| {
        (0..4).all(|c| (pixel[c] as i32 - want[c] as i32).abs() <= 2)
    };
    let (alone, over, past) = (pixel(-1.0, 0.5), pixel(1.0, 0.5), pixel(3.0, 0.5));
    ensure!(alone == red, "the opaque pane alone is {alone:?}");
    ensure!(
        near(over, [127, 0, 128, 255]),
        "where the blended pane is over the opaque one, the pixel is {over:?}"
    );
    ensure!(
        near(past, [0, 0, 128, 255]),
        "where the blended pane is over nothing, the pixel is {past:?}"
    );
    Ok(())
}

#[test]
fn a_pane_of_half_alpha_is_mixed_with_what_is_behind_it() {
    let test = "a_pane_of_half_alpha_is_mixed_with_what_is_behind_it";
    a_blended_pane_covers_by_its_alpha(test, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_blended_pipeline_that_replaces_what_is_there_is_refused() {
    let test = "seeded_a_blended_pipeline_that_replaces_what_is_there_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        a_blended_pane_covers_by_its_alpha(test, Some(RenderFault::BlendIgnored)),
        "where the blended pane is over the opaque one, the pixel is [0, 0, 255, 128]",
    );
}

// Poses a producer owns.

fn a_strip_bends_between_two_ticks(test: &str, fault: Option<RenderFault>) -> Check {
    let (mut sim, mut view) = (yard(), view(256, 256));
    // A strip that stands at (1, -3), straight at one tick and bent a quarter
    // turn at the next.
    let [x, y] = [1.0, -3.0];
    let strip = prop(&mut sim, 3, [0; 4], at(x, y, 0.0, [1.0, 1.0]));
    let mut renderer = renderer(fault);
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());
    sim.edit(|w| w.require_mut::<Prop>(strip).degrees = 90.0);
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());

    // By hand. The upper segment hangs on a bone at the joint, two units up,
    // turned by the bend: half way between the ticks it is turned an eighth. A
    // point 1.75 units along it is at the joint plus that length turned.
    let along = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [x - 1.75 * sin, y + 2.0 + 1.75 * cos]
    };
    let report = renderer.report(&sim, &view, 0.5);
    let seen = of(&report, strip)[0];
    ensure!(
        seen.record.poses.map(PoseRange::len) == Some(2) && seen.record.pose == strip.index,
        "the strip's record is {:?}",
        seen.record
    );
    // The upper segment's far corners are the leftmost and the topmost points of
    // the strip.
    let (sin, cos) = 45f32.to_radians().sin_cos();
    let corner = yard_pixel(x - 0.25 * cos - 2.0 * sin, y + 2.0 + 0.25 * sin + 2.0 * cos);
    let [left, top, _, _] = seen.placed.rect;
    ensure!(
        (left - corner[0]).abs() < 1e-3 && (top - corner[1]).abs() < 1e-3,
        "half way through its bend the strip is reported from {left}, {top}, not {corner:?}"
    );

    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    for (phase, degrees) in [(0.5, 45.0), (1.0, 90.0), (0.0, 0.0)] {
        let frame = renderer.frame(&sim, &view, phase, target(0, 1));
        let read = draw(&mut device, frame, 0)?;
        let pixel = |[x, y]: [f32; 2]| {
            let [x, y] = yard_pixel(x, y);
            read[y as usize * 256 + x as usize]
        };
        for other in [0.0, 45.0, 90.0] {
            let (found, here) = (pixel(along(other)), other == degrees);
            ensure!(
                (found == STRIP) == here,
                "at phase {phase} the pixel where a strip bent {other} degrees reaches is \
                 {found:?}"
            );
        }
        // The lower segment hangs on the first bone, which is never written.
        let low = pixel([x, y + 1.0]);
        ensure!(
            low == STRIP,
            "at phase {phase} the lower segment is {low:?}"
        );
    }
    Ok(())
}

#[test]
fn a_strip_of_two_bones_is_drawn_between_its_last_two_ticks() {
    let test = "a_strip_of_two_bones_is_drawn_between_its_last_two_ticks";
    a_strip_bends_between_two_ticks(test, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_producers_pose_written_into_both_generations_is_refused() {
    let test = "seeded_a_producers_pose_written_into_both_generations_is_refused";
    refused(
        a_strip_bends_between_two_ticks(test, Some(RenderFault::OwnPosesSnap)),
        "half way through its bend the strip is reported from",
    );
}

/// A run of poses is the lowest that fits, and a freed run is taken again.
#[test]
fn a_strip_that_is_removed_frees_its_bones_for_the_next() {
    let (mut sim, mut view) = (yard(), view(256, 256));
    let strips: Vec<Entity> = (0..3)
        .map(|i| prop(&mut sim, 3, [0; 4], at(i as f32, 0.0, 0.0, [1.0, 1.0])))
        .collect();
    let mut renderer = renderer(None);
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());
    let bones = |renderer: &Renderer, sim: &Sim, view: &View, entity: Entity| {
        let report = renderer.report(sim, view, 1.0);
        of(&report, entity)[0].record.poses.map(PoseRange::slot)
    };
    let first = 0x8000_0000;
    let held: Vec<_> = strips
        .iter()
        .map(|strip| bones(&renderer, &sim, &view, *strip))
        .collect();
    assert_eq!(held, [Some(first), Some(first + 2), Some(first + 4)]);
    // The middle strip goes; a new one takes its two slots.
    sim.edit(|w| w.despawn(strips[1]));
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());
    let next = prop(&mut sim, 3, [0; 4], at(5.0, 0.0, 0.0, [1.0, 1.0]));
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());
    assert_eq!(bones(&renderer, &sim, &view, next), Some(first + 2));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_report_binding_validation_is_refused() {
    let failed = std::panic::catch_unwind(|| {
        a_colour_pass_reads_a_depth_pass(
            "seeded_report_binding",
            Some(RenderFault::ReportFixedSchedule),
        )
    });
    let panic = failed.expect_err("report accepted the binding-validation seed");
    let text = panic.downcast_ref::<String>().unwrap();
    assert!(text.contains("ScheduledPass::reads"), "{text}");
}
