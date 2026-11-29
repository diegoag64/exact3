//! What Cairn draws: the yard seen from the side, every collider as a flat shape
//! at its world pose turned to face the camera; the level sight, a level line from
//! the launcher to what a ball rolled along the aim would first touch; and the
//! launcher's heading from above, in a corner.
use crate::{aim, Cairn, Phase, Piece, Sight, BALLS, EAST_WALL_X, LAUNCHER, MAX_YAW};
use exact_game_2d::{Atlas, Shape, ShapeKind, Sprites};
use exact_game_collide::Collider;
use exact_game_core::math::{Pose, Quat, Vec2, Vec3};
use exact_game_core::*;
use exact_game_physics_3d::{ShapeRef, Velocity3D, FLAG_ASLEEP};
use exact_game_render_core::{Place, Renderer};

pub const PICTURE: Size = Size {
    width: 960.0,
    height: 540.0,
};

/// The camera: east of the yard, looking west, so the throw runs left to right.
pub const CAMERA: Pose = Pose {
    translation: Vec3::new(20., 2.6, 0.),
    rotation: Quat {
        x: 0.,
        y: core::f32::consts::FRAC_1_SQRT_2,
        z: 0.,
        w: core::f32::consts::FRAC_1_SQRT_2,
    },
    scale: Vec3::ONE,
};

pub fn producers(renderer: &mut Renderer) {
    renderer.add(Sprites::new(Atlas::flat(1, 1, &[[255; 4]])).shapes());
}

fn layered(kind: ShapeKind, fill: [u8; 4], layer: i16) -> Shape {
    let mut shape = Shape::new(kind, fill);
    shape.layer = layer;
    shape
}

/// A pose turned so that its local YZ face, seen along its X, faces the camera.
fn facing(pose: Pose) -> Pose {
    Pose {
        rotation: pose.rotation * CAMERA.rotation,
        ..pose
    }
}

fn fill(piece: Option<Piece>, asleep: bool) -> [u8; 4] {
    let base = match piece {
        None => [104, 100, 92],
        Some(Piece::Stone(0)) => [176, 160, 132],
        Some(Piece::Stone(1)) => [150, 140, 128],
        Some(Piece::Stone(_)) => [196, 184, 150],
        Some(Piece::Ball(_)) => [220, 90, 70],
    };
    let k = if asleep && piece.is_some() { 3 } else { 4 };
    [base[0] / 4 * k, base[1] / 4 * k, base[2] / 4 * k, 255]
}

/// A box at `pose` as the camera sees it along x: its turn about x is kept, and the
/// rest of its rotation widens the rectangle to the box's extent in y and z, so a
/// box turned about another axis is not drawn edge on.
fn outline(pose: Pose, half: Vec3, corner: f32) -> (ShapeKind, Pose) {
    let r = pose.rotation;
    let twist = Quat {
        x: r.x,
        y: 0.,
        z: 0.,
        w: r.w,
    }
    .normalize();
    let rest = twist.inverse() * r;
    let axes = [
        rest.rotate(Vec3::X) * half.x,
        rest.rotate(Vec3::Y) * half.y,
        rest.rotate(Vec3::Z) * half.z,
    ];
    let extent = Vec2::new(
        axes.iter().map(|a| a.z.abs()).sum(),
        axes.iter().map(|a| a.y.abs()).sum(),
    );
    let kind = ShapeKind::Box {
        half: extent,
        corner,
    };
    (
        kind,
        Pose {
            rotation: twist,
            ..pose
        },
    )
}

/// A side view in the corner of the world: a point of the yard seen from above.
fn above(p: Vec3) -> Pose {
    Pose {
        translation: Vec3::new(0., 6.4 + p.x * 0.12, -6.5 + p.z * 0.12),
        ..facing(Pose::IDENTITY)
    }
}

pub fn present(w: &Read, p: &mut Present) {
    p.global(|out| {
        let run = *out.resource::<Cairn>(w);
        let sky = match run.phase {
            Phase::Throwing => [26, 32, 46, 255],
            Phase::Won => [30, 62, 46, 255],
            Phase::Spent => [70, 32, 36, 255],
        };
        out.instance("sky")
            .look(layered(
                ShapeKind::Box {
                    half: Vec2::new(12., 7.),
                    corner: 0.,
                },
                sky,
                -4,
            ))
            .look(Place(facing(Pose {
                translation: Vec3::new(-6., 3., 0.),
                ..Pose::IDENTITY
            })));
        // The level sight: a level line from the launcher to what it first touches,
        // and a short upright mark there. It is not where a throw lands.
        let sight = w.get::<Sight>(run.yard).and_then(|sight| sight.0);
        if let Some(point) = sight {
            let gold = [250, 230, 120, 255];
            let line = |to: Vec2, width: f32| layered(ShapeKind::Line { to, width }, gold, 3);
            let near = |p: Vec3| {
                Place(facing(Pose {
                    translation: p + Vec3::X * 2.,
                    ..Pose::IDENTITY
                }))
            };
            out.instance("sight")
                .look(line(Vec2::new(LAUNCHER.z - point.z, 0.), 0.03))
                .look(near(Vec3::new(point.x, LAUNCHER.y, LAUNCHER.z)));
            out.instance("sight-mark")
                .look(line(Vec2::new(0., 0.5), 0.06))
                .look(near(Vec3::new(point.x, LAUNCHER.y - 0.25, point.z)));
        }
        let (direction, _) = aim(run.yaw);
        let arm = Vec2::new(-direction.z, direction.x) * 0.9;
        out.instance("heading")
            .look(layered(
                ShapeKind::Line {
                    to: arm,
                    width: 0.06,
                },
                [250, 230, 120, 255],
                3,
            ))
            .look(Place(above(LAUNCHER)));
        let edge = Vec2::new(0., MAX_YAW * 0.9);
        out.instance("map")
            .look(layered(
                ShapeKind::Box {
                    half: Vec2::new(1.4, 0.7),
                    corner: 0.05,
                },
                [40, 48, 64, 255],
                2,
            ))
            .look(Place(above(Vec3::new(0., 0., 0.))));
        out.instance("plinth-mark")
            .look(layered(
                ShapeKind::Box {
                    half: Vec2::new(0.15, 0.15),
                    corner: 0.,
                },
                [176, 160, 132, 255],
                3,
            ))
            .look(Place(above(Vec3::new(0., 0., -4.))));
        out.instance("limit")
            .look(layered(
                ShapeKind::Line {
                    to: edge,
                    width: 0.02,
                },
                [90, 96, 110, 255],
                3,
            ))
            .look(Place(above(LAUNCHER + Vec3::new(0., 0., -0.9))));
        for i in 0..BALLS {
            let fill = if i < run.thrown {
                [70, 74, 86, 255]
            } else {
                [220, 90, 70, 255]
            };
            out.instance(&[b'b', i])
                .look(layered(ShapeKind::Circle { radius: 0.14 }, fill, 3))
                .look(Place(facing(Pose {
                    translation: Vec3::new(0., 7.2, 8.6 - 0.4 * f32::from(i)),
                    ..Pose::IDENTITY
                })));
        }
    });
    p.each::<Collider>(w, |e, collider, out| {
        let root = w.parent(e).unwrap_or(e);
        let piece = w.get::<Piece>(root).map(|piece| *piece);
        let asleep = w
            .get::<Velocity3D>(root)
            .is_some_and(|v| v.flags & FLAG_ASLEEP != 0);
        let pose = w.get::<WorldPose>(e).map_or(Pose::IDENTITY, |p| p.0);
        // The east wall stands between the camera and the yard: drawn, it would hide the
        // throw and the stones, so only its top edge is drawn.
        if piece.is_none() && pose.translation.x > EAST_WALL_X - 0.5 {
            out.instance("east-edge")
                .look(layered(
                    ShapeKind::Line {
                        to: Vec2::new(22., 0.),
                        width: 0.06,
                    },
                    fill(None, false),
                    0,
                ))
                .look(Place(facing(Pose {
                    translation: Vec3::new(EAST_WALL_X, 3., 11.),
                    ..Pose::IDENTITY
                })));
            return;
        }
        // The west wall is the backdrop: darker, and behind the plinth and the posts.
        let backdrop = piece.is_none() && pose.translation.x < -EAST_WALL_X + 0.5;
        let fill = if backdrop {
            [52, 52, 50, 255]
        } else {
            fill(piece, asleep)
        };
        let layer = match (piece, backdrop) {
            (Some(_), _) => 1,
            (None, true) => -1,
            (None, false) => 0,
        };
        let (kind, drawn) = match (w.get::<ShapeRef>(e).map(|r| r.table_kind), collider.shape) {
            // The scree: its slope, from the plinth's foot to the back wall.
            (Some(2), _) => {
                out.instance("slope")
                    .look(layered(
                        ShapeKind::Line {
                            to: Vec2::new(3.8, 1.2),
                            width: 0.08,
                        },
                        fill,
                        0,
                    ))
                    .look(Place(facing(Pose {
                        translation: Vec3::new(0., 0., -5.2),
                        ..Pose::IDENTITY
                    })));
                return;
            }
            // The boulder's hull, drawn as the box around it.
            (Some(_), _) => outline(pose, Vec3::new(0.45, 0.3, 0.45), 0.12),
            // A ball is a disc whichever way it has rolled.
            (None, exact_game_physics_3d::Shape::Sphere { radius }) => (
                ShapeKind::Circle { radius },
                Pose {
                    rotation: Quat::IDENTITY,
                    ..pose
                },
            ),
            (None, exact_game_physics_3d::Shape::Box { half }) => outline(pose, half, 0.02),
            // No other primitive is in the yard; a dot marks one if it appears.
            (None, _) => (ShapeKind::Circle { radius: 0.1 }, pose),
        };
        out.instance("part")
            .look(layered(kind, fill, layer))
            .look(Place(facing(drawn)));
    });
}
