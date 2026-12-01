//! Meshes and sprites drawn together on this machine's GPU: a model's parts as
//! parts, the two producers in one pass ordered by depth, and pixels placed by
//! hand from the world and the camera, without the look report. Each `seeded_`
//! test is a failure a check must refuse. Where the machine has no adapter, each
//! test reports itself not run, by name.
#![cfg(not(target_arch = "wasm32"))]

use crate::common;

use common::device::*;
use common::*;
use exact_game_core::*;
use exact_game_drift::{COLOURS, PARTS, PROPS, VIEW_WIDTH};
use exact_game_mesh::MeshFault;
use exact_game_render_core::*;
use exact_gpu_device::{Capabilities, Command};

/// The fixture after 60 ticks, read by a renderer of its sprites and its meshes,
/// the meshes with a fault.
fn seeded(mesh: Option<MeshFault>, fault: Option<RenderFault>) -> (Sim, View, Renderer) {
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(exact_game_drift::sprites());
    // Fault injection needs mutable producers only while debug assertions are enabled.
    #[cfg(debug_assertions)]
    let mut meshes = exact_game_drift::meshes();
    #[cfg(not(debug_assertions))]
    let meshes = exact_game_drift::meshes();
    #[cfg(debug_assertions)]
    if let Some(fault) = mesh {
        meshes.inject(fault);
    }
    let _ = mesh;
    renderer.add(meshes);
    inject(&mut renderer, fault);
    fixture(renderer)
}

/// The fixture's picture at phase 1, and its report.
fn picture(
    device: &mut exact_gpu_wgpu::WgpuDevice,
    mesh: Option<MeshFault>,
    fault: Option<RenderFault>,
) -> Result<(Vec<[u8; 4]>, LookReport, exact_gpu_device::Frame), String> {
    attach(device, 0, [256, 256])?;
    let (sim, view, mut renderer) = seeded(mesh, fault);
    let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
    let read = draw(device, frame.clone(), 0)?;
    Ok((read, renderer.report(&sim, &view, 1.0), frame))
}

// Parts draw as parts.

fn parts_draw_as_parts(test: &str, fault: Option<MeshFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    let (read, report, _) = picture(&mut device, fault, None)?;
    let meshes: Vec<&Seen> = report
        .seen
        .iter()
        .filter(|seen| seen.producer == "meshes")
        .collect();
    ensure!(
        meshes.len() == PROPS.0.len() * PARTS.len(),
        "the report gives {} records of the fixture's props",
        meshes.len()
    );
    // Each part, in its own colour, covers the area the report gives it. The
    // tolerance, stated before the run: 2 % of the area, plus 8 pixels.
    let (counts, painted) = (count(&read), count(&paint(&report)));
    for (part, (_, _, _, colour)) in PARTS.iter().enumerate() {
        let got = counts.get(colour).copied().unwrap_or(0);
        let want = painted.get(colour).copied().unwrap_or(0);
        eprintln!("PART {part}: {got} pixels, and the report gives {want}");
        ensure!(
            want > 0 && (got - want).abs() <= want / 50 + 8,
            "part {part} covers {got} pixels in its colour, and the report gives it {want}"
        );
    }
    agrees(&read, &report)
}

#[test]
fn the_three_parts_of_the_fixtures_model_each_cover_what_the_report_gives() {
    let test = "the_three_parts_of_the_fixtures_model_each_cover_what_the_report_gives";
    parts_draw_as_parts(test, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_producer_that_draws_every_record_with_every_parts_range_is_refused() {
    let test = "seeded_a_producer_that_draws_every_record_with_every_parts_range_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        parts_draw_as_parts(test, Some(MeshFault::EveryPart)),
        "pixels in its colour, and the report gives it",
    );
}

// Sprites and meshes in one pass, ordered by depth where they overlap.

/// What the fixture's sprites cover at phase 1 with no prop in the world: the
/// pixels of each of the atlas's cells, and of the view's badge.
const SPRITE_PIXELS: [([u8; 4], i64); 5] = [
    (COLOURS[0], 6417),
    (COLOURS[1], 833),
    (COLOURS[2], 804),
    (COLOURS[3], 234),
    ([0, 255, 255, 255], 121),
];

fn sprites_and_meshes_share_a_pass(test: &str, fault: Option<RenderFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    let (read, report, frame) = picture(&mut device, None, fault)?;
    let passes = |command: &&Command| matches!(command, Command::BeginRenderPass(_));
    let pipelines = |command: &&Command| matches!(command, Command::SetPipeline(_));
    ensure!(
        frame.commands.iter().filter(passes).count() == 1
            && frame.commands.iter().filter(pipelines).count() == 2,
        "the fixture's sprites and meshes are not drawn through two pipelines in one pass"
    );
    // A prop stands behind the field's plane, and its producer draws after the
    // sprites': where a sprite is over a prop's part, the sprite shows.
    let (mut over, mut bare) = (0, 0);
    let at = |x: f32, y: f32| read[y as usize * 256 + x as usize];
    let inside = |rect: [f32; 4], x: f32, y: f32| {
        x >= rect[0] + 1.0 && x < rect[2] - 1.0 && y >= rect[1] + 1.0 && y < rect[3] - 1.0
    };
    let (meshes, sprites): (Vec<&Seen>, Vec<&Seen>) =
        (report.seen.iter()).partition(|seen| seen.producer == "meshes");
    for part in &meshes {
        for sprite in &sprites {
            let [x, y] = centre(sprite);
            if inside(part.placed.rect, x, y) {
                ensure!(
                    sprite.placed.depth > part.placed.depth,
                    "a sprite is not nearer than the prop behind it"
                );
                over += 1;
                ensure!(
                    at(x, y) != part.placed.tint,
                    "where a sprite is in front of a prop's part, the pixel at {x}, {y} is \
                     the part's {:?}",
                    part.placed.tint
                );
            }
        }
        let [x, y] = centre(part);
        if !sprites
            .iter()
            .any(|sprite| inside(sprite.placed.rect, x, y))
        {
            bare += 1;
            ensure!(
                at(x, y) == part.placed.tint,
                "a part no sprite is over is {:?} at its centre",
                at(x, y)
            );
        }
    }
    ensure!(
        over > 0 && bare > 0,
        "{over} sprites are over a prop's part, and {bare} parts are bare"
    );
    // The props are behind every sprite, so the sprites cover what they covered
    // before there were props.
    let counts = count(&read);
    for (colour, pixels) in SPRITE_PIXELS {
        let got = counts.get(&colour).copied().unwrap_or(0);
        ensure!(
            got == pixels,
            "{got} pixels are {colour:?}, and the sprites alone covered {pixels}"
        );
    }
    agrees(&read, &report)
}

#[test]
fn sprites_and_meshes_are_drawn_in_one_pass_and_the_nearer_shows() {
    let test = "sprites_and_meshes_are_drawn_in_one_pass_and_the_nearer_shows";
    sprites_and_meshes_share_a_pass(test, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_pass_that_tests_no_depth_is_refused() {
    let test = "seeded_a_pass_that_tests_no_depth_is_refused";
    if open(test).is_none() {
        return;
    }
    refused(
        sprites_and_meshes_share_a_pass(test, Some(RenderFault::DepthUntested)),
        "where a sprite is in front of a prop's part, the pixel at",
    );
}

// A pixel placed without the report.

const BLUE: [u8; 4] = COLOURS[0];
const CYAN: [u8; 4] = [0, 255, 255, 255];

fn pixels_are_where_the_world_puts_them(test: &str, fault: Option<RenderFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    let (read, _, _) = picture(&mut device, None, fault)?;
    // By hand, from the world and the camera, and nothing of the report. The
    // fixture's camera is at the origin and shows `VIEW_WIDTH` units across a
    // square view of 256 pixels, y up: a unit is 256 / 34 pixels, and the world's
    // (x, y) is the pixel (128 + x * unit, 128 - y * unit).
    let unit = 256.0 / VIEW_WIDTH;
    let pixel = |x: f32, y: f32| {
        let (px, py) = ((128.0 + x * unit) as usize, (128.0 - y * unit) as usize);
        (read[py * 256 + px], [px, py])
    };
    // The second prop stands at (6, 5). Its base is 3 by 1.5 about it; its second
    // part is a unit square about (-1, 1.25) from it; its third is 1.5 by 0.5,
    // turned a quarter, about (1.25, 1.5) from it. Between the second and the
    // third, above the base, nothing is drawn.
    let ([_, [x, y], _], _) = PROPS;
    let [base, left, right] = PARTS.map(|part| part.3);
    // Two bodies that never move: body 1 at (-14.5, -15.5) and body 33 a row up,
    // each a still sprite 0.8 units square. A view's badge is 1.5 units square,
    // 1.5 units in from its top left corner.
    let wanted = [
        ("the prop's base", pixel(x, y), base),
        ("the base's right end", pixel(x + 1.3, y - 0.6), base),
        ("the prop's second part", pixel(x - 1.0, y + 1.25), left),
        ("the prop's third part", pixel(x + 1.25, y + 1.5), right),
        ("the third part's top", pixel(x + 1.25, y + 2.1), right),
        ("the gap between two parts", pixel(x + 0.2, y + 1.3), BLACK),
        ("a still body", pixel(-14.5, -15.5), BLUE),
        ("the still body over it", pixel(-14.5, -14.5), BLUE),
        ("between two bodies", pixel(-14.0, -15.0), BLACK),
        ("the view's badge", pixel(1.5 - 17.0, 17.0 - 1.5), CYAN),
    ];
    for (what, (found, [px, py]), colour) in wanted {
        ensure!(
            found == colour,
            "{what} is {found:?} at pixel {px}, {py}, and the world puts {colour:?} there"
        );
    }
    Ok(())
}

#[test]
fn ten_pixels_are_what_the_world_and_the_camera_put_there() {
    let test = "ten_pixels_are_what_the_world_and_the_camera_put_there";
    pixels_are_where_the_world_puts_them(test, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_view_drawn_and_reported_upside_down_is_refused() {
    let test = "seeded_a_view_drawn_and_reported_upside_down_is_refused";
    let Some(mut device) = open(test) else {
        return;
    };
    // The picture and the report are wrong together, so the report's own check
    // passes; a pixel placed by hand does not.
    let fault = Some(RenderFault::ViewMirrored);
    let (read, report, _) = picture(&mut device, None, fault).unwrap();
    agrees(&read, &report).unwrap();
    refused(
        pixels_are_where_the_world_puts_them(test, fault),
        "the prop's base is [0, 0, 0, 255] at pixel",
    );
}
