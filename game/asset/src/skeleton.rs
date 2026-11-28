//! Plain matrix composition for presentation and its hostless judge.

use crate::animation::{pose_finite, AnimatedModel};
use crate::model::NONE;
use crate::Refused;
use exact_game_core::math::{Pose, Vec3};

/// Three rows of an affine matrix, including translation in column three.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix(pub [[f32; 4]; 3]);
impl Matrix {
    pub const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]);
    pub fn of(p: Pose) -> Self {
        let x = p.rotation.rotate(Vec3::X) * p.scale.x;
        let y = p.rotation.rotate(Vec3::Y) * p.scale.y;
        let z = p.rotation.rotate(Vec3::Z) * p.scale.z;
        Self([
            [x.x, y.x, z.x, p.translation.x],
            [x.y, y.y, z.y, p.translation.y],
            [x.z, y.z, z.z, p.translation.z],
        ])
    }
    pub fn point(self, v: Vec3) -> Vec3 {
        let r = self.0.map(|r| r[0] * v.x + r[1] * v.y + r[2] * v.z + r[3]);
        Vec3::new(r[0], r[1], r[2])
    }
    pub fn times(self, b: Self) -> Self {
        Self(std::array::from_fn(|r| {
            std::array::from_fn(|c| {
                let v =
                    self.0[r][0] * b.0[0][c] + self.0[r][1] * b.0[1][c] + self.0[r][2] * b.0[2][c];
                if c == 3 {
                    v + self.0[r][3]
                } else {
                    v
                }
            })
        }))
    }
}

/// Composes local nodes into model space, then multiplies each joint by its
/// inverse bind. `worlds` also supplies socket matrices before inverse binding.
/// Refuses wrong slice sizes and non-finite input; allocates and retains nothing.
pub fn compose(
    model: AnimatedModel<'_>,
    poses: &[Pose],
    worlds: &mut [Matrix],
    palette: &mut [Matrix],
) -> Result<(), Refused> {
    let n = model.node_count() as usize;
    if poses.len() != n || worlds.len() != n || palette.len() != model.joint_count() as usize {
        return Err(Refused::Length);
    }
    if !poses.iter().copied().all(pose_finite) {
        return Err(Refused::Field);
    }
    for (i, pose) in poses.iter().enumerate() {
        let parent = model.parent(i as u32).ok_or(Refused::Index)?;
        let here = Matrix::of(*pose);
        let composed = if parent == NONE {
            here
        } else {
            worlds[parent as usize].times(here)
        };
        if !finite(composed) {
            return Err(Refused::Field);
        }
        worlds[i] = composed;
    }
    for (i, out) in palette.iter_mut().enumerate() {
        let joint = model.joint(i as u32).ok_or(Refused::Index)?;
        let composed = worlds[joint.node as usize].times(joint.inverse_bind);
        if !finite(composed) {
            return Err(Refused::Field);
        }
        *out = composed;
    }
    Ok(())
}

fn finite(matrix: Matrix) -> bool {
    matrix.0.iter().flatten().all(|v| v.is_finite())
}
