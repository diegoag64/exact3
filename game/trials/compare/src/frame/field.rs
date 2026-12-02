//! A walking camera over the forest's jittered five-metre tree grid.
use super::field_post::{FieldCamera, FieldPost};
use crate::forest::{grove, kit::Rng};
use crate::geom::{at, looking_at, rotation_y};
use exact_game_3d::{
    Environment, Material, MaterialId, Shadows, Shape, ShapeId, Solid, Solids, Sun, Vertex,
};
use exact_game_core::math::{sin_cos, Vec3};
use exact_game_core::{
    Camera, Game, Input, Present, Read, Registration, Settings, Transform, ViewTick, World,
};
use exact_game_render_core::Renderer;

#[derive(Clone, Copy, Debug, Default, PartialEq, exact_game_core::Data)]
pub struct Pine;
exact_game_core::components! { saved:[Pine] }

pub const TREES: u32 = 250_000;
pub struct Field;

impl Game for Field {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_3d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &u32) {
        grove::plant(TREES, &mut Rng::new(crate::drive::SEED), |pose, _| {
            w.spawn((Transform(pose), Pine))
        });
    }
    fn tick(w: &mut World, _: &Input, movers: &u32) {
        for (_, (_, mut t)) in w
            .query::<(&Pine, &mut Transform)>()
            .iter()
            .take(*movers as usize)
        {
            t.0.rotation = (rotation_y(0.01) * t.0.rotation).normalize();
        }
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Pine>(w, |_, _, out| {
            out.look(Solid::new(ShapeId(0), MaterialId(0)));
        });
        p.global(|out| {
            out.instance("sun")
                .look(Sun::new(Vec3::new(-30., -60., -20.), 10000.).shadows(true));
            out.instance("sky").look(Environment::day());
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        let x = w.tick().0 as f32 * 0.05;
        let y = grove::height(x, 0.);
        v.camera(Camera::new(
            looking_at(at(x, y + 12., 11.), Vec3::new(x, y, -1.5), Vec3::Y),
            super::lens(),
        ));
    }
}

fn pine() -> Shape {
    let mut shape = Shape {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    let mut triangle = |a: Vec3, b: Vec3, c: Vec3, colour| {
        let normal = (b - a).cross(c - a).normalize_or_zero();
        for p in [a, b, c] {
            shape.indices.push(shape.vertices.len() as u32);
            shape.vertices.push(Vertex::new(p, normal).colour(colour));
        }
    };
    for (sides, lo, r0, hi, r1, colour) in [
        (6, 0., 0.32, 2.2, 0.26, [56, 33, 18, 255]),
        (8, 1.6, 2.1, 5.2, 0., [10, 41, 15, 255]),
        (8, 3.8, 1.5, 7.4, 0., [18, 61, 20, 255]),
    ] {
        let ring = |i, y, r| {
            let (s, c) = sin_cos(i as f32 / sides as f32 * std::f32::consts::TAU);
            Vec3::new(c * r, y, s * r)
        };
        for i in 0..sides {
            let (a, b, c) = (ring(i, lo, r0), ring(i + 1, lo, r0), ring(i, hi, r1));
            triangle(a, c, b, colour);
            if r1 > 0.0 {
                triangle(b, c, ring(i + 1, hi, r1), colour);
            }
            triangle(Vec3::new(0., lo, 0.), a, b, colour);
        }
    }
    assert_eq!(shape.indices.len(), 150);
    shape
}

pub fn producers(r: &mut Renderer, cull: bool, camera: FieldCamera) {
    let mut s = Solids::new();
    if cull {
        // Thirteen metres is the smallest whole-metre cell that holds the tallest pine's sphere.
        s.cull_cell(13.);
    }
    s.shape(pine());
    s.material(Material::new([1.; 3]));
    s.shadows(Shadows::new().distance(60.));
    r.add(s);
    r.add(FieldPost::new(camera));
}
