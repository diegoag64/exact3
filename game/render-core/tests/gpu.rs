//! The acceptance checks drawn on this machine's GPU, with no window: frames are
//! executed through the device layer on wgpu and the pixels read back. Where the
//! machine has no adapter, each test reports itself not run, by name.
#![cfg(not(target_arch = "wasm32"))]

use crate::common;

use common::device::*;
use common::*;
use exact_game_core::*;
use exact_game_drift::{drawn, Args, COLOURS};
use exact_game_render_core::*;
use exact_gpu_device::{
    decode, encode, Capabilities, ColorLoad, Command, Device, Frame, Recorder, ReplyBody, Scalar,
    Size as Extent, SubmissionId, SurfaceId,
};
use exact_gpu_wgpu::WgpuDevice;

fn settings() -> Settings {
    Settings::default()
}

// 4. Drawn on this machine's GPU, headless.

fn the_fixture_is_drawn(test: &str, fault: Option<RenderFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let (sim, view, mut renderer) = fixture(renderer(fault));
    let frame = renderer.frame(&sim, &view, 0.5, target(0, 1));
    eprintln!("ENCODED FRAME BYTES: {}", encode(&frame).len());
    // Half way between the last two ticks, each mover is drawn half way along.
    let between = renderer.report(&sim, &view, 0.5);
    let moved = |seen: &Seen| !renderer.report(&sim, &view, 1.0).seen.contains(seen);
    ensure!(
        between.seen.iter().filter(|seen| moved(seen)).count() >= 64,
        "fewer than the 64 movers are drawn elsewhere at phase 0.5"
    );
    agrees(&draw(&mut device, frame, 0)?, &between)?;
    let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
    let read = draw(&mut device, frame, 0)?;
    let report = renderer.report(&sim, &view, 1.0);
    let counts = count(&read);
    for (cell, colour) in COLOURS.iter().enumerate().take(4) {
        ensure!(
            counts.get(colour).copied().unwrap_or(0) > 0,
            "no pixel has the colour of cell {cell}"
        );
    }
    eprintln!("PIXELS BY COLOUR: {counts:?}");
    eprintln!("REPORT'S AREAS: {:?}", count(&paint(&report)));
    agrees(&read, &report)
}

#[test]
fn the_fixture_is_drawn_headless_and_its_pixels_are_the_reports() {
    let test = "the_fixture_is_drawn_headless_and_its_pixels_are_the_reports";
    the_fixture_is_drawn(test, None).unwrap();
}

/// A halo and its keyed sprite on one layer at one `z`: they tie in depth, so
/// depth cannot order them as it orders looks on different layers. The sprite's
/// key sorts it after the halo, and the later of two ties is drawn.
fn a_keyed_sprite_is_drawn(test: &str, fault: Option<RenderFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    // Sixteen pixels a unit: an actor is eight pixels square, a halo four.
    let size = [1024, 1024];
    attach(&mut device, 0, size)?;
    let (mut sim, mut view) = (stage(4), view(size[0], size[1]));
    direct(&mut sim, 1, |actor| actor.halo = 4);
    let mut renderer = renderer(fault);
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());
    let read = draw(
        &mut device,
        renderer.frame(&sim, &view, 1.0, target(0, 1)),
        0,
    )?;
    let report = renderer.report(&sim, &view, 1.0);
    let instance = |seen: &&Seen| matches!(seen.owner, Owner::Instance { .. });
    let [x, y] = report
        .seen
        .iter()
        .find(instance)
        .map(centre)
        .ok_or("no halo")?;
    let at = read[y as usize * size[0] as usize + x as usize];
    ensure!(
        at == GREY,
        "where the halo and its keyed sprite overlap on one layer, the pixel at the centre \
         is {at:?}, not the sprite's {GREY:?}"
    );
    agrees_everywhere(&read, &report);
    Ok(())
}

#[test]
fn a_keyed_sprite_is_drawn_over_a_look_of_its_layer_that_sorts_before_it() {
    let test = "a_keyed_sprite_is_drawn_over_a_look_of_its_layer_that_sorts_before_it";
    a_keyed_sprite_is_drawn(test, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_records_drawn_in_the_order_they_were_made_are_refused() {
    let test = "seeded_records_drawn_in_the_order_they_were_made_are_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        a_keyed_sprite_is_drawn(test, Some(RenderFault::Unsorted)),
        "the pixel at the centre is",
    );
}

// 5. A recorded frame replays.

/// The fixture's frame with its target's creation before it: everything a fresh
/// device needs. Returns `None` when the machine has no adapter.
fn recorded(test: &str) -> Option<(Frame, Vec<[u8; 4]>)> {
    let mut device = open(test)?;
    let (sim, view, mut renderer) = fixture(renderer(None));
    let frame = reading(renderer.frame(&sim, &view, 1.0, target(0, 1)), 0, 1);
    let mut whole = make_target(0, 1, [256, 256]);
    whole.commands.extend(frame.commands);
    whole.bytes = frame.bytes;
    let size = Extent {
        width: 256,
        height: 256,
    };
    let surface = exact_gpu_device::Handle::new(0, 1);
    device.attach(SurfaceId(0), surface, size).unwrap();
    let read = submit(&mut device, &whole).unwrap().unwrap();
    Some((whole, pixels(&read)))
}

/// Records a frame, encodes it, decodes it, and submits it to a fresh device.
fn replayed(frame: &Frame, change: impl FnOnce(&mut Frame)) -> Vec<[u8; 4]> {
    let mut recorder = Recorder::new(1, Capabilities::default());
    recorder.attach(SurfaceId(0));
    recorder.submit(SubmissionId(1), frame);
    let refused = |reply: &exact_gpu_device::Reply| matches!(reply.body, ReplyBody::Refused(_));
    assert!(
        !recorder.poll().iter().any(refused),
        "a recorder refuses it"
    );
    let wire = encode(&recorder.frames()[0]);
    let mut replay = decode(&wire).unwrap();
    change(&mut replay);
    let mut fresh = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    let size = Extent {
        width: 256,
        height: 256,
    };
    let surface = exact_gpu_device::Handle::new(0, 1);
    fresh.attach(SurfaceId(0), surface, size).unwrap();
    pixels(&submit(&mut fresh, &replay).unwrap().unwrap())
}

#[test]
fn a_recorded_frame_replays_on_a_fresh_device_to_the_same_bytes() {
    let test = "a_recorded_frame_replays_on_a_fresh_device_to_the_same_bytes";
    let Some((frame, read)) = recorded(test) else {
        return;
    };
    assert!(
        read == replayed(&frame, |_| {}),
        "a replay reads back other bytes"
    );
}

#[test]
fn seeded_a_replay_with_another_clear_colour_is_refused() {
    let test = "seeded_a_replay_with_another_clear_colour_is_refused";
    let Some((frame, read)) = recorded(test) else {
        return;
    };
    let blue = [0.0, 0.0, 1.0, 1.0].map(Scalar::new);
    let recolour = |frame: &mut Frame| {
        for command in &mut frame.commands {
            if let Command::BeginRenderPass(pass) = command {
                pass.colors[0].load = ColorLoad::Clear(blue);
            }
        }
    };
    assert!(
        read != replayed(&frame, recolour),
        "a changed replay reads back the same bytes"
    );
}

// 6. A look instance is drawn and removed.

#[test]
fn a_look_instance_is_in_the_picture_and_gone_the_tick_it_is_not_declared() {
    let test = "a_look_instance_is_in_the_picture_and_gone_the_tick_it_is_not_declared";
    let Some(mut device) = open(test) else {
        return;
    };
    // Sixteen pixels a unit: an actor is eight pixels square, a halo four.
    let size = [1024, 1024];
    attach(&mut device, 0, size).unwrap();
    let (mut sim, mut view) = (stage(4), view(size[0], size[1]));
    let mut renderer = renderer(None);
    let mut halo = None;
    for (declared, colour) in [(1, COLOURS[3]), (0, GREY)] {
        direct(&mut sim, 1, |actor| actor.halo = declared);
        renderer.advance(&mut sim, &mut [&mut view], 1, &settings());
        let read = draw(
            &mut device,
            renderer.frame(&sim, &view, 1.0, target(0, 1)),
            0,
        );
        let report = renderer.report(&sim, &view, 1.0);
        agrees_everywhere(&read.clone().unwrap(), &report);
        let instance = |seen: &&Seen| matches!(seen.owner, Owner::Instance { .. });
        halo = report.seen.iter().find(instance).map(centre).or(halo);
        let [x, y] = halo.expect("the halo is reported while it is declared");
        let at = y as usize * size[0] as usize + x as usize;
        assert_eq!(
            read.unwrap()[at],
            colour,
            "with the halo declared: {declared}"
        );
    }
}

#[test]
fn a_sprite_on_an_entity_with_no_transform_is_drawn_at_the_origin() {
    let test = "a_sprite_on_an_entity_with_no_transform_is_drawn_at_the_origin";
    let Some(mut device) = open(test) else {
        return;
    };
    let size = [1024, 1024];
    attach(&mut device, 0, size).unwrap();
    let (mut sim, mut view) = (stage(40), view(size[0], size[1]));
    // The last actor has a sprite and no pose: its slot is past every pose written.
    let last = actor(&sim, 39);
    sim.edit(|w| w.remove::<Transform>(last));
    let mut renderer = renderer(None);
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());
    let report = renderer.report(&sim, &view, 1.0);
    assert_eq!(centre(of(&report, last)[0]), [512.0, 512.0]);
    let read = draw(
        &mut device,
        renderer.frame(&sim, &view, 1.0, target(0, 1)),
        0,
    );
    agrees_everywhere(&read.unwrap(), &report);
    assert_eq!(renderer.report(&sim, &view, 1.0), report);
}

/// Two producers draw in one pass, each from its own records, payloads and shader.
#[test]
fn two_producers_draw_in_one_pass() {
    let Some(mut device) = open("two_producers_draw_in_one_pass") else {
        return;
    };
    let size = [1024, 1024];
    attach(&mut device, 0, size).unwrap();
    let (mut sim, mut view) = (stage(4), view(size[0], size[1]));
    let mut renderer = renderer(None);
    renderer.add(Rings::default());
    direct(&mut sim, 1, |actor| actor.lit = 1);
    direct(&mut sim, 3, |actor| actor.lit = 1);
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());
    let read = draw(
        &mut device,
        renderer.frame(&sim, &view, 1.0, target(0, 1)),
        0,
    )
    .unwrap();
    let report = renderer.report(&sim, &view, 1.0);
    let by = |producer: &str| {
        let seen = report.seen.iter();
        seen.filter(|seen| seen.producer == producer).count()
    };
    assert_eq!((by("sprites"), by("rings"), report.totals.draws), (4, 2, 2));
    agrees_everywhere(&read, &report);
    // A ring is over the middle of its actor's sprite, and nowhere else.
    let at = |index: u32| {
        let [x, y] = centre(of(&report, actor(&sim, index))[0]);
        read[y as usize * size[0] as usize + x as usize]
    };
    assert_eq!([at(0), at(1), at(2), at(3)], [GREY, MAGENTA, GREY, MAGENTA]);
    assert_eq!(count(&read)[&MAGENTA], 2 * 4 * 4);
}

/// The shader turns a sprite along the shorter arc, as the report does: a sprite
/// drawn part way through a turn fills the rectangle the report gives.
#[test]
fn a_turning_sprite_is_drawn_where_the_report_says_at_the_frames_phase() {
    use exact_game_core::math::{Quat, Vec3};
    let test = "a_turning_sprite_is_drawn_where_the_report_says_at_the_frames_phase";
    let Some(mut device) = open(test) else {
        return;
    };
    let size = [1024, 1024];
    attach(&mut device, 0, size).unwrap();
    let (mut sim, mut view) = (stage(1), view(size[0], size[1]));
    let actor = actor(&sim, 0);
    // The sprite is 128 pixels by 32, and turns from 100 degrees to 260: 160
    // degrees the short way through 180, or 200 the long way through 0.
    let turn = |degrees: f32| Quat::from_axis_angle(Vec3::Z, degrees.to_radians());
    let turned = |sim: &mut Sim, degrees: f32| {
        sim.edit(|w| {
            let mut transform = w.require_mut::<Transform>(actor);
            transform.0.scale = Vec3::new(16.0, 4.0, 1.0);
            transform.0.rotation = turn(degrees);
        })
    };
    let mut renderer = renderer(None);
    turned(&mut sim, 100.0);
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());
    turned(&mut sim, 260.0);
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings());
    let phase = 0.25;
    let report = renderer.report(&sim, &view, phase);
    let [left, top, right, bottom] = report.seen[0].placed.rect;
    // Mixing the two rotations a quarter of the way puts the sprite near 134
    // degrees the short way, where it is 112 pixels wide, and near 62 the long
    // way, where it is 89.
    assert!(right - left > 105.0, "the sprite is {} wide", right - left);
    let read = draw(
        &mut device,
        renderer.frame(&sim, &view, phase, target(0, 1)),
        0,
    )
    .unwrap();
    let lit = |(at, pixel): (usize, &[u8; 4])| (*pixel != BLACK).then_some(at);
    let lit: Vec<usize> = read.iter().enumerate().filter_map(lit).collect();
    let (xs, ys) = (
        lit.iter().map(|at| at % 1024),
        lit.iter().map(|at| at / 1024),
    );
    let drawn = [
        xs.clone().min().unwrap() as f32,
        ys.clone().min().unwrap() as f32,
        xs.max().unwrap() as f32 + 1.0,
        ys.max().unwrap() as f32 + 1.0,
    ];
    for (drawn, reported) in drawn.iter().zip([left, top, right, bottom]) {
        assert!(
            (drawn - reported).abs() <= 1.0,
            "the sprite's pixels span {drawn:?} and the report gives {:?}",
            report.seen[0].placed.rect
        );
    }
    // Turning leaves its area what it is: 128 by 32 pixels.
    let area = lit.len() as i64;
    assert!(
        (area - 4096).abs() <= 4096 / 50 + 8,
        "{area} pixels are lit"
    );
}

// 7. Two views of one world.

const CYAN: [u8; 4] = [0, 255, 255, 255];

fn two_views_are_drawn(test: &str, fault: Option<RenderFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    let sizes = [[256, 256], [240, 400]];
    attach(&mut device, 0, sizes[0])?;
    attach(&mut device, 1, sizes[1])?;
    let mut sim = drawn(Args {
        bodies: 256,
        movers: 4,
        drifters: 2,
        ..Args::default()
    });
    let mut renderer = renderer(fault);
    let (mut square, tall) = (
        view(256, 256),
        Size {
            width: 120.0,
            height: 200.0,
        },
    );
    let mut tall = View::new(ViewId(1), tall, 2.0);
    renderer.advance(&mut sim, &mut [&mut square, &mut tall], 60, &settings());
    let views = [(&square, CYAN, MAGENTA), (&tall, MAGENTA, CYAN)];
    let mut drawn = Vec::new();
    for (n, (view, _, _)) in views.into_iter().enumerate() {
        let frame = renderer.frame(&sim, view, 1.0, target(n as u32, 1));
        drawn.push(draw(&mut device, frame, n as u32)?);
    }
    for (n, (read, (_, own, other))) in drawn.iter().zip(views).enumerate() {
        let counts = count(read);
        let has = |colour: [u8; 4]| counts.get(&colour).copied().unwrap_or(0);
        ensure!(
            has(own) > 0 && has(other) == 0,
            "view {n} shows {} pixels of its own badge and {} of the other view's",
            has(own),
            has(other)
        );
    }
    for (read, (view, _, _)) in drawn.iter().zip(views) {
        agrees(read, &renderer.report(&sim, view, 1.0))?;
    }
    Ok(())
}

#[test]
fn two_views_are_drawn_each_with_its_own_overlay() {
    two_views_are_drawn("two_views_are_drawn_each_with_its_own_overlay", None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_overlay_in_the_other_views_picture_is_refused() {
    let test = "seeded_an_overlay_in_the_other_views_picture_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        two_views_are_drawn(test, Some(RenderFault::OverlayOfEveryView)),
        "of the other view's",
    );
}

// 8. A lost device.

fn a_lost_device_is_rebuilt(test: &str, fault: Option<RenderFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let (sim, view, mut renderer) = fixture(renderer(fault));
    let before = draw(
        &mut device,
        renderer.frame(&sim, &view, 1.0, target(0, 1)),
        0,
    )?;
    let report = renderer.report(&sim, &view, 1.0);
    let stale = renderer.frame(&sim, &view, 1.0, target(0, 1));

    device.simulate_loss();
    let lost = |reply: &exact_gpu_device::Reply| matches!(reply.body, ReplyBody::DeviceLost { .. });
    ensure!(
        device.poll().iter().any(lost),
        "the device did not say it was lost"
    );
    device.recover()?;
    let generation = device.generation();
    submit(&mut device, &make_target(0, generation, [256, 256]))?;
    // A frame built before the rebuild names the generation that ended.
    let refusal = submit(&mut device, &stale).err().unwrap_or_default();
    ensure!(
        refusal.contains("stale generation"),
        "a frame built before the rebuild is not refused as stale: {refusal:?}"
    );

    renderer.rebuild(generation);
    let frame = renderer.frame(&sim, &view, 1.0, target(0, generation));
    let makes = |command: &Command| matches!(command, Command::CreateRenderPipeline(..));
    ensure!(
        frame.commands.iter().any(makes) || fault.is_some(),
        "the frame after a rebuild makes no pipeline"
    );
    let after = draw(&mut device, frame, 0)?;
    ensure!(
        after == before && renderer.report(&sim, &view, 1.0) == report,
        "after a rebuild the picture or the report is another"
    );
    Ok(())
}

#[test]
fn after_a_lost_device_a_rebuild_draws_the_same_picture() {
    a_lost_device_is_rebuilt("after_a_lost_device_a_rebuild_draws_the_same_picture", None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rebuild_that_keeps_its_handles_is_refused() {
    let test = "seeded_a_rebuild_that_keeps_its_handles_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        a_lost_device_is_rebuilt(test, Some(RenderFault::RebuildKeepsHandles)),
        "stale generation",
    );
}
