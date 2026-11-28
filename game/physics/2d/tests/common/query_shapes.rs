use exact_game_core::World;
use exact_game_math::Vec2;
use exact_game_physics_2d as physics;

pub fn install_shapes(w: &mut World) {
    let square = vec![
        Vec2::new(-0.5, -0.5),
        Vec2::new(0.5, -0.5),
        Vec2::new(0.5, 0.5),
        Vec2::new(-0.5, 0.5),
    ];
    let chain = [-2., -1., 1., 2.].map(|y| Vec2::new(0., y)).to_vec();
    w.insert_resource(physics::Shapes2D::seal(vec![square], vec![chain]).unwrap());
}

/// A second table with the same kinds and other sizes.
#[allow(dead_code)]
pub fn install_other_shapes(w: &mut World) {
    let square = [(-0.75, -0.25), (0.75, -0.25), (0.75, 0.25), (-0.75, 0.25)]
        .map(|(x, y)| Vec2::new(x, y))
        .to_vec();
    let chain = [-3., -1., 1., 3.].map(|y| Vec2::new(0.5, y)).to_vec();
    w.insert_resource(physics::Shapes2D::seal(vec![square], vec![chain]).unwrap());
}

/// A planar vector from its two in-plane coordinates.
#[allow(dead_code)]
pub fn lin(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

#[allow(dead_code)]
pub fn spin(s: f32) -> f32 {
    s
}

/// Writes a distance joint row between two bodies by the raw column.
#[allow(dead_code)]
pub fn joint(
    w: &mut World,
    e: exact_game_core::Entity,
    a: physics::EntityKey,
    b: physics::EntityKey,
) {
    let row = physics::Joint2D {
        endpoints: [a, b],
        rest_length: 1.5,
        hertz: 4.,
        damping_ratio: 0.7,
        ..Default::default()
    };
    physics::set(w, e, row);
}

#[allow(dead_code)]
pub fn joint_endpoints(w: &World, e: exact_game_core::Entity) -> Option<[physics::EntityKey; 2]> {
    w.get::<physics::Joint2D>(e).map(|j| j.endpoints)
}

#[allow(dead_code)]
pub fn gravity(w: &mut World, y: f32) {
    w.insert_resource(physics::Gravity2D {
        acceleration: [0., y],
    });
}

#[allow(dead_code)]
pub fn spin_velocity(w: &mut World, e: exact_game_core::Entity, linear: [f32; 3]) {
    let mut v = w
        .get::<physics::Velocity2D>(e)
        .map(|v| *v)
        .unwrap_or_default();
    v.linear = [linear[0], linear[1]];
    physics::set(w, e, v);
}

/// A chain whose one real segment runs from the origin to (2, 2).
#[allow(dead_code)]
pub fn install_diagonal_chain(w: &mut World) -> bool {
    let square = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
        .map(|(x, y)| Vec2::new(x, y))
        .to_vec();
    let chain = [(-1., -1.), (0., 0.), (2., 2.), (3., 3.)]
        .map(|(x, y)| Vec2::new(x, y))
        .to_vec();
    w.insert_resource(physics::Shapes2D::seal(vec![square], vec![chain]).unwrap());
    true
}

/// The tier has no triangle mesh.
#[allow(dead_code)]
pub fn install_sliver_mesh(_: &mut World) -> bool {
    false
}

/// The real geometry of the installed tables, for an independent reference:
/// the convex polygon, and each real chain segment (ghost ends excluded).
#[allow(dead_code)]
pub fn table_geometry(w: &World) -> (Vec<[f32; 3]>, Vec<Vec<[f32; 3]>>) {
    let _ = w;
    let hull = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
        .map(|(x, y)| [x, y, 0.])
        .to_vec();
    let chain = vec![vec![[0., -1., 0.], [0., 1., 0.]]];
    (hull, chain)
}
