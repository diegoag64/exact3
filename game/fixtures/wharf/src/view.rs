//! What Wharf draws: flat shapes in one batch, each crate at its body's pose.
use crate::{at, crate_half, Crate, Phase, Wharf, GOAL_Y, HOLD_Y, PIER_HALF, RAIL, WATER_Y};
use exact_game_2d::{Atlas, Shape, ShapeKind, Sprites};
use exact_game_core::math::Vec2;
use exact_game_core::*;
use exact_game_physics_2d::{Velocity2D, FLAG_ASLEEP};
use exact_game_render_core::{Place, Renderer};

/// The size of the picture the tests and the page draw.
pub const PICTURE: Size = Size {
    width: 960.0,
    height: 540.0,
};

/// The one producer: shapes from a one-texel atlas.
pub fn producers(renderer: &mut Renderer) {
    renderer.add(Sprites::new(Atlas::flat(1, 1, &[[255; 4]])).shapes());
}

fn rect(half: Vec2, fill: [u8; 4], layer: i16) -> Shape {
    let mut shape = Shape::new(ShapeKind::Box { half, corner: 0.04 }, fill);
    shape.layer = layer;
    shape
}

fn line(from: Vec2, to: Vec2, width: f32, fill: [u8; 4], layer: i16) -> (Shape, Place) {
    let mut shape = Shape::new(
        ShapeKind::Line {
            to: to - from,
            width,
        },
        fill,
    );
    shape.layer = layer;
    (shape, Place(at(from.x, from.y)))
}

/// A crate's colour: its own, and darker while it sleeps.
fn crate_fill(index: u8, asleep: bool) -> [u8; 4] {
    let base = [
        [196, 120, 64],
        [150, 172, 88],
        [92, 140, 196],
        [204, 168, 72],
    ][usize::from(index % 4)];
    let k = if asleep { 3 } else { 4 };
    [base[0] / 4 * k, base[1] / 4 * k, base[2] / 4 * k, 255]
}

pub fn present(w: &Read, p: &mut Present) {
    p.global(|out| {
        let run = *out.resource::<Wharf>(w);
        let sky = match run.phase {
            Phase::Loading => [24, 34, 52, 255],
            Phase::Won => [28, 64, 44, 255],
            Phase::Sank | Phase::Short => [70, 30, 34, 255],
        };
        out.instance("sky")
            .look(rect(Vec2::new(12., 4.), sky, -4))
            .look(Place(at(0., 3.)));
        let water_top = WATER_Y + 0.3;
        out.instance("water")
            .look(rect(Vec2::new(12., 2.), [30, 70, 120, 255], -3))
            .look(Place(at(0., water_top - 2.)));
        out.instance("seabed")
            .look(rect(Vec2::new(12., 0.25), [70, 62, 50, 255], -2))
            .look(Place(at(0., -4.25)));
        out.instance("pier")
            .look(rect(Vec2::new(PIER_HALF, 0.25), [120, 96, 70, 255], -1))
            .look(Place(at(0., -0.25)));
        for (key, x) in [
            ("pile-left", -PIER_HALF + 0.2),
            ("pile-right", PIER_HALF - 0.2),
        ] {
            out.instance(key)
                .look(rect(Vec2::new(0.12, 2.), [90, 70, 52, 255], -2))
                .look(Place(at(x, -2.25)));
        }
        let goal = if run.reached {
            [120, 230, 140, 255]
        } else {
            [230, 220, 120, 255]
        };
        let (shape, place) = line(
            Vec2::new(-PIER_HALF - 0.6, GOAL_Y),
            Vec2::new(PIER_HALF + 0.6, GOAL_Y),
            0.05,
            goal,
            2,
        );
        out.instance("line").look(shape).look(place);
        let rail = HOLD_Y + 0.75;
        let (shape, place) = line(
            Vec2::new(-RAIL - 0.6, rail),
            Vec2::new(RAIL + 0.6, rail),
            0.08,
            [150, 156, 170, 255],
            1,
        );
        out.instance("rail").look(shape).look(place);
        out.instance("trolley")
            .look(rect(Vec2::new(0.3, 0.12), [210, 214, 224, 255], 2))
            .look(Place(at(run.crane_x, rail)));
        let (shape, place) = line(
            Vec2::new(run.crane_x, rail),
            Vec2::new(run.crane_x, HOLD_Y + 0.3),
            0.04,
            [180, 184, 196, 255],
            1,
        );
        out.instance("cable").look(shape).look(place);
        for i in 0..crate::CRATES {
            let left = i >= run.dropped + u8::from(run.held.is_some());
            let fill = if left {
                [210, 210, 200, 255]
            } else {
                [70, 74, 86, 255]
            };
            out.instance(&[b'n', i])
                .look(rect(Vec2::new(0.12, 0.12), fill, 3))
                .look(Place(at(-5.6 + 0.34 * f32::from(i), -4.75 + 10.5)));
        }
    });
    p.each::<Crate>(w, |e, c, out| {
        let asleep = w
            .get::<Velocity2D>(e)
            .is_some_and(|v| v.flags & FLAG_ASLEEP != 0);
        out.look(rect(crate_half(c.index), crate_fill(c.index, asleep), 0));
    });
}
