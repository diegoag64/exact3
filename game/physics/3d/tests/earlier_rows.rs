//! Raw worlds an earlier tree admitted continue as that tree stepped them.
mod tier {
    pub use exact_game_physics_3d as physics;
    pub type Velocity = physics::Velocity3D;
    pub fn rigid(kind: u8, reserved: [u8; 2]) -> physics::RigidBody3D {
        physics::RigidBody3D {
            motion_kind: kind,
            reserved,
            ..Default::default()
        }
    }
    pub fn unit_mass() -> physics::MassProps3D {
        physics::MassProps3D {
            inv_mass: 1.,
            inv_inertia: [6., 6., 6., 0., 0., 0.],
            ..Default::default()
        }
    }
}
#[path = "../../core/tests/shared/earlier_rows.rs"]
mod shared;

const TICKS: usize = 90;

#[test]
fn raw_worlds_continue_as_the_earlier_tree_stepped_them() {
    let now = shared::record(TICKS);
    if std::env::var_os("EARLIER_ROWS_PRINT").is_some() {
        for line in &now {
            println!("{line}");
        }
        return;
    }
    let earlier: Vec<&str> = include_str!("earlier_rows.txt").lines().collect();
    assert_eq!(now.len(), earlier.len(), "case count");
    let differ: Vec<_> = now
        .iter()
        .zip(&earlier)
        .filter(|(a, b)| a != b)
        .map(|(a, _)| a.chars().take(48).collect::<String>())
        .collect();
    for case in &differ {
        println!("differs: {case}");
    }
    assert!(
        differ.is_empty(),
        "{} cases differ from the earlier tree",
        differ.len()
    );
}
