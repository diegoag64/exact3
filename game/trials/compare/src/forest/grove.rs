//! The forest: rolling terrain, a jittered grid of trees, and the grid lookups that
//! collision and navigation use instead of scanning every tree (exact2's
//! `forest.rs`). The terrain's mesh and heightfield and the pine's model are a
//! renderer's and a physics world's; this port makes neither.

use super::kit::Rng;
use crate::geom::rotation_y;
use exact_game_core::math::{ceil, cos, floor, sin, sqrt, Pose, Vec3};
use exact_game_core::{Data, Entity, Transform, World};

/// One tree at most per cell; lookups visit the 3×3 cells around a point.
pub const CELL: f32 = 5.0;
/// Treeless radius around the campfire.
pub const CLEARING: f32 = 15.0;
/// Trunk collision radius at unit tree scale.
pub const TRUNK: f32 = 0.42;
/// Blows to fell a tree.
pub const TREE_HP: u8 = 3;

/// Each cell's tree. Cells without a tree, and felled trees, have zero hp.
#[derive(Clone, Debug, Default, PartialEq, Data)]
pub struct Grove {
    pub side: u32,
    pub half: f32,
    #[data(owned)]
    pub x: Vec<f32>,
    #[data(owned)]
    pub z: Vec<f32>,
    #[data(owned)]
    pub scale: Vec<f32>,
    #[data(owned)]
    pub hp: Vec<u8>,
    #[data(owned)]
    pub trunk: Vec<Entity>,
    #[data(owned)]
    pub crown: Vec<Entity>,
    pub standing: u32,
}

/// The tree a cell holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Tree {
    pub cell: u32,
}

pub fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Gentle hills that flatten into the campfire clearing.
pub fn height(x: f32, z: f32) -> f32 {
    let hills = 2.4 * sin(x * 0.021 + 0.7) * cos(z * 0.017 - 0.4)
        + 0.9 * sin((x + z) * 0.043)
        + 0.35 * cos(x * 0.11 - z * 0.07);
    let r = sqrt(x * x + z * z);
    hills * smoothstep(CLEARING * 0.7, CLEARING * 2.0, r)
}

/// Half the side of the square world holding `trees` at about 80 % of its cells.
pub fn world_half(trees: u32) -> f32 {
    let clearing_cells = std::f32::consts::PI * CLEARING * CLEARING / (CELL * CELL);
    let cells = trees as f32 / 0.8 + clearing_cells + 16.0;
    ceil(sqrt(cells) * CELL * 0.5).max(40.0)
}

impl Grove {
    pub fn cell_of(&self, x: f32, z: f32) -> Option<(i32, i32)> {
        let i = floor((x + self.half) / CELL) as i32;
        let j = floor((z + self.half) / CELL) as i32;
        let n = self.side as i32;
        (i >= 0 && j >= 0 && i < n && j < n).then_some((i, j))
    }

    /// Standing trunks in the 3×3 cells around a point: (cell, x, z, radius).
    pub fn around(&self, x: f32, z: f32) -> impl Iterator<Item = (u32, f32, f32, f32)> + '_ {
        let (ci, cj) = self.cell_of(x, z).unwrap_or((-9, -9));
        let n = self.side as i32;
        (-1..=1).flat_map(move |dj| {
            (-1..=1).filter_map(move |di| {
                let (i, j) = (ci + di, cj + dj);
                if i < 0 || j < 0 || i >= n || j >= n {
                    return None;
                }
                let c = (j * n + i) as usize;
                (self.hp[c] > 0).then(|| (c as u32, self.x[c], self.z[c], TRUNK * self.scale[c]))
            })
        })
    }

    /// The nearest standing tree within `reach` of a point.
    pub fn nearest(&self, x: f32, z: f32, reach: f32) -> Option<(u32, f32)> {
        self.around(x, z)
            .map(|(c, tx, tz, r)| {
                let (dx, dz) = (tx - x, tz - z);
                (c, sqrt(dx * dx + dz * dz) - r)
            })
            .filter(|&(_, d)| d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
    }

    /// Pushes a circle of `radius` out of every trunk it overlaps.
    pub fn resolve(&self, mut x: f32, mut z: f32, radius: f32) -> (f32, f32) {
        for _ in 0..2 {
            for (_, tx, tz, r) in self.around(x, z).collect::<Vec<_>>() {
                let (dx, dz) = (x - tx, z - tz);
                let d = sqrt(dx * dx + dz * dz);
                let min = r + radius;
                if d < min {
                    let (nx, nz) = if d > 1e-4 {
                        (dx / d, dz / d)
                    } else {
                        (1.0, 0.0)
                    };
                    x = tx + nx * min;
                    z = tz + nz * min;
                }
            }
        }
        let edge = self.half - 1.0;
        (x.clamp(-edge, edge), z.clamp(-edge, edge))
    }

    /// Bends a planar velocity around the trunks ahead: the steering half of
    /// navigation.
    pub fn steer(&self, x: f32, z: f32, vx: f32, vz: f32, radius: f32) -> (f32, f32) {
        let speed = sqrt(vx * vx + vz * vz);
        if speed < 1e-4 {
            return (vx, vz);
        }
        let (fx, fz) = (vx / speed, vz / speed);
        let (mut ax, mut az) = (0.0, 0.0);
        let look = 3.5;
        for (_, tx, tz, r) in self.around(x + fx * 2.0, z + fz * 2.0) {
            let (dx, dz) = (tx - x, tz - z);
            let ahead = dx * fx + dz * fz;
            if ahead <= 0.0 || ahead > look {
                continue;
            }
            let side = dx * -fz + dz * fx;
            let clear = r + radius + 0.4;
            if side.abs() < clear {
                // Turn away from the trunk; ties turn left so the choice is stable.
                let push = (clear - side.abs()) / clear * (1.0 - ahead / look);
                let sign = if side > 0.0 { 1.0 } else { -1.0 };
                ax += fz * sign * push * 2.0;
                az += -fx * sign * push * 2.0;
            }
        }
        let (nx, nz) = (fx + ax, fz + az);
        let n = sqrt(nx * nx + nz * nz).max(1e-4);
        (nx / n * speed, nz / n * speed)
    }

    /// Where the tree of a cell stands.
    pub fn at(&self, cell: u32) -> Vec3 {
        let c = cell as usize;
        Vec3::new(self.x[c], height(self.x[c], self.z[c]), self.z[c])
    }
}

/// The terrain, the trees and the grove: selection sampling places exactly
/// `trees` trees outside the clearing.
pub fn grow(w: &mut World, trees: u32) {
    w.spawn(Transform(Pose::IDENTITY));
    let mut rng = *w.resource::<Rng>();
    let grove = plant(trees, &mut rng, |pose, cell| {
        w.spawn((Transform(pose), Tree { cell }))
    });
    *w.resource_mut::<Rng>() = rng;
    w.insert_resource(grove);
}

/// Places the forest's trees in cell order and returns the grid that owns them.
pub fn plant(trees: u32, rng: &mut Rng, mut spawn: impl FnMut(Pose, u32) -> Entity) -> Grove {
    let half = world_half(trees);
    let side = (2.0 * half / CELL) as u32;
    let half = side as f32 * CELL * 0.5;
    let n = (side * side) as usize;
    let mut grove = Grove {
        side,
        half,
        x: vec![0.0; n],
        z: vec![0.0; n],
        scale: vec![0.0; n],
        hp: vec![0; n],
        trunk: vec![Entity::default(); n],
        crown: vec![Entity::default(); n],
        standing: 0,
    };
    let open: Vec<usize> = (0..n)
        .filter(|&c| {
            let (i, j) = ((c as u32 % side) as f32, (c as u32 / side) as f32);
            let (x, z) = (-half + (i + 0.5) * CELL, -half + (j + 0.5) * CELL);
            sqrt(x * x + z * z) > CLEARING + CELL * 0.5
                && x.abs() < half - CELL
                && z.abs() < half - CELL
        })
        .collect();
    let mut left = trees.min(open.len() as u32);
    let mut turns = vec![0.0; n];
    for (k, &c) in open.iter().enumerate() {
        let remaining = (open.len() - k) as f32;
        if left == 0 || !rng.chance(left as f32 / remaining) {
            continue;
        }
        left -= 1;
        let (i, j) = ((c as u32 % side) as f32, (c as u32 / side) as f32);
        grove.x[c] = -half + (i + rng.range(0.2, 0.8)) * CELL;
        grove.z[c] = -half + (j + rng.range(0.2, 0.8)) * CELL;
        grove.scale[c] = rng.range(0.75, 1.35);
        grove.hp[c] = TREE_HP;
        grove.standing += 1;
        turns[c] = rng.range(0.0, std::f32::consts::TAU);
    }
    for (c, &turn) in turns.iter().enumerate() {
        if grove.hp[c] == 0 {
            continue;
        }
        let pose = Pose {
            translation: grove.at(c as u32),
            rotation: rotation_y(turn),
            scale: Vec3::splat(grove.scale[c]),
        };
        grove.trunk[c] = spawn(pose, c as u32);
    }
    grove
}

/// Fells one tree: its entity goes, and the cell is empty. Returns the stump.
pub fn fell(w: &mut World, cell: u32) -> Vec3 {
    let (at, trunk) = {
        let mut g = w.resource_mut::<Grove>();
        let c = cell as usize;
        g.hp[c] = 0;
        g.standing -= 1;
        let at = Vec3::new(g.x[c], 0.0, g.z[c]);
        let trunk = g.trunk[c];
        g.trunk[c] = Entity::default();
        g.crown[c] = Entity::default();
        (at, trunk)
    };
    w.despawn(trunk);
    Vec3::new(at.x, height(at.x, at.z), at.z)
}
