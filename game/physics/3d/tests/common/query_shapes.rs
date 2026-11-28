#[allow(clippy::duplicate_mod)]
#[path = "../../../hulls/src/hulls.rs"]
#[allow(dead_code)]
mod added_hulls;
use added_hulls::AddedHulls;

use exact_game_core::World;
use exact_game_math::Vec3;
use exact_game_physics_3d as physics;

pub fn install_shapes(w: &mut World) {
    let vertices = (0..8)
        .map(|i| {
            Vec3::new(
                if i & 1 == 0 { -0.5 } else { 0.5 },
                if i & 2 == 0 { -0.5 } else { 0.5 },
                if i & 4 == 0 { -0.5 } else { 0.5 },
            )
        })
        .collect();
    let hull = physics::ConvexHull3D::seal(
        vertices,
        vec![
            vec![0, 4, 6, 2],
            vec![1, 3, 7, 5],
            vec![0, 1, 5, 4],
            vec![2, 6, 7, 3],
            vec![0, 2, 3, 1],
            vec![4, 5, 7, 6],
        ],
    )
    .unwrap();
    let triangle = physics::TriMesh3D::seal(
        vec![
            Vec3::new(0., -1., -1.),
            Vec3::new(0., 1., -1.),
            Vec3::new(0., 0., 1.),
        ],
        vec![[0, 1, 2]],
    )
    .unwrap();
    w.insert_resource(
        physics::Shapes3D::seal(
            vec![
                hull,
                physics::ConvexHull3D::prism(0.5, 0.5).unwrap(),
                cloud_hull(),
            ],
            vec![triangle],
        )
        .unwrap(),
    );
}

/// A second table with the same kinds and other sizes.
#[allow(dead_code)]
pub fn install_other_shapes(w: &mut World) {
    let vertices = (0..8)
        .map(|i| {
            Vec3::new(
                if i & 1 == 0 { -0.75 } else { 0.75 },
                if i & 2 == 0 { -0.25 } else { 0.25 },
                if i & 4 == 0 { -0.5 } else { 0.5 },
            )
        })
        .collect();
    let hull = physics::ConvexHull3D::seal(
        vertices,
        vec![
            vec![0, 4, 6, 2],
            vec![1, 3, 7, 5],
            vec![0, 1, 5, 4],
            vec![2, 6, 7, 3],
            vec![0, 2, 3, 1],
            vec![4, 5, 7, 6],
        ],
    )
    .unwrap();
    let triangle = physics::TriMesh3D::seal(
        vec![
            Vec3::new(0.5, -2., -2.),
            Vec3::new(0.5, 2., -2.),
            Vec3::new(0.5, 0., 2.),
        ],
        vec![[0, 1, 2]],
    )
    .unwrap();
    w.insert_resource(
        physics::Shapes3D::seal(
            vec![
                hull,
                physics::ConvexHull3D::prism(0.5, 0.5).unwrap(),
                cloud_hull(),
            ],
            vec![triangle],
        )
        .unwrap(),
    );
}

/// A spatial vector in the plane z = 0.
#[allow(dead_code)]
pub fn lin(x: f32, y: f32) -> Vec3 {
    Vec3::new(x, y, 0.)
}

#[allow(dead_code)]
pub fn spin(s: f32) -> Vec3 {
    Vec3::new(0., 0., s)
}

/// Writes a distance joint row between two bodies by the raw column.
#[allow(dead_code)]
pub fn joint(
    w: &mut World,
    e: exact_game_core::Entity,
    a: physics::EntityKey,
    b: physics::EntityKey,
) {
    let row = physics::Joint3D {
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
    w.get::<physics::Joint3D>(e).map(|j| j.endpoints)
}

#[allow(dead_code)]
pub fn gravity(w: &mut World, y: f32) {
    w.insert_resource(physics::Gravity3D {
        acceleration: [0., y, 0.],
    });
}

#[allow(dead_code)]
pub fn spin_velocity(w: &mut World, e: exact_game_core::Entity, linear: [f32; 3]) {
    let mut v = w
        .get::<physics::Velocity3D>(e)
        .map(|v| *v)
        .unwrap_or_default();
    v.linear = linear;
    physics::set(w, e, v);
}

/// The tier has no planar chain.
#[allow(dead_code)]
pub fn install_diagonal_chain(_: &mut World) -> bool {
    false
}

/// One triangle whose second vertex lies one unit above the first's x.
#[allow(dead_code)]
pub fn install_sliver_mesh(w: &mut World) -> bool {
    let triangle = physics::TriMesh3D::seal(
        vec![
            Vec3::new(1., 0., 0.),
            Vec3::new(1f32.next_up(), 1., 0.),
            Vec3::new(1., 0., 1.),
        ],
        vec![[0, 1, 2]],
    )
    .unwrap();
    let hull = cube(0.5);
    w.insert_resource(
        physics::Shapes3D::seal(
            vec![
                hull,
                physics::ConvexHull3D::prism(0.5, 0.5).unwrap(),
                cloud_hull(),
            ],
            vec![triangle],
        )
        .unwrap(),
    );
    true
}

fn cube(h: f32) -> physics::ConvexHull3D {
    let vertices = (0..8)
        .map(|i| {
            Vec3::new(
                if i & 1 == 0 { -h } else { h },
                if i & 2 == 0 { -h } else { h },
                if i & 4 == 0 { -h } else { h },
            )
        })
        .collect();
    physics::ConvexHull3D::seal(
        vertices,
        vec![
            vec![0, 4, 6, 2],
            vec![1, 3, 7, 5],
            vec![0, 1, 5, 4],
            vec![2, 6, 7, 3],
            vec![0, 2, 3, 1],
            vec![4, 5, 7, 6],
        ],
    )
    .unwrap()
}

/// The real geometry of the installed tables, for an independent reference:
/// the convex hull's vertices, and each mesh triangle.
#[allow(dead_code)]
pub fn table_geometry(w: &World) -> (Vec<[f32; 3]>, Vec<Vec<[f32; 3]>>) {
    let _ = w;
    let hull = (0..8)
        .map(|i| {
            [
                if i & 1 == 0 { -0.5 } else { 0.5 },
                if i & 2 == 0 { -0.5 } else { 0.5 },
                if i & 4 == 0 { -0.5 } else { 0.5 },
            ]
        })
        .collect();
    let mesh = vec![vec![[0., -1., -1.], [0., 1., -1.], [0., 0., 1.]]];
    (hull, mesh)
}

fn cloud_hull() -> physics::ConvexHull3D {
    physics::ConvexHull3D::from_points(vec![
        Vec3::new(-0.5, 0.5, -0.5),
        Vec3::ZERO,
        Vec3::new(0.5, -0.5, -0.5),
        Vec3::new(0.5, 0.5, 0.5),
        Vec3::new(-0.5, -0.5, 0.5),
    ])
    .unwrap()
}
