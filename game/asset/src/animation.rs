//! Model version 2: geometry plus local animation (LLP 1183.007 L6).
//!
//! All numbers are little endian. The 40-byte header is `EXAR`, kind 5,
//! version 2, two zero bytes; u32 counts at offsets 8..36 are geometry bytes,
//! nodes, joints, clips, weight rows, keys, and string bytes; offset 36 is zero.
//! Sections follow: a complete version-1 geometry record; 56-byte nodes;
//! 56-byte joints; 24-byte clips; one 8-byte binding per geometry part;
//! 20-byte weight rows; 8-byte curves (three per node per clip, TRS order);
//! 56-byte keys; UTF-8 strings. No section has implicit padding.
//!
//! Node: parent, source node, name byte start/length (four u32), then translation
//! xyz, quaternion xyzw, scale xyz. Joint: node, parent joint (u32), inverse bind
//! (12 floats, three rows of four). Clip: name start/length, name hash (u64),
//! length in ticks, zero reserved word. Binding: node, first weight row (`NONE`
//! for a rigid part). Weight: four u8 joint indices, four f32 weights. Curve:
//! first key/count. Key: tick, interpolation (0 step, 1 linear, 2 cubic), value,
//! outgoing tangent and next key's incoming tangent (each four floats).
//!
//! Parents precede children. Curves are indexed directly by clip, node and TRS;
//! A palette entry is a unique (node, inverse bind) pair, in node order; several
//! entries may share a node. Its node gives the curve index, including ancestors.
//! Empty curves use the rest pose. Names are stored verbatim; clips use their
//! SipHash-1-3 name hash on both sides of the presentation/simulation boundary.
//! Version 1 is also accepted, with no animation. Its existing reader and writer
//! remain separate so rigid consumers link no animation reader.

use crate::model::{ModelRecord, MAX_BYTES, NONE};
use crate::record::{u32_at, u64_at};
use crate::skeleton::Matrix;
use crate::Refused;
use exact_game_core::data::Hasher;
use exact_game_core::math::{Pose, Quat, Vec3};

#[path = "animation_write.rs"]
mod writer;
pub use writer::{write, Animation, Motion};

#[path = "animation_owner.rs"]
mod owner;
pub use owner::OwnedAnimatedModel;

/// A node's local rest pose and source identity. Parents precede children.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigNode<'a> {
    pub parent: u32,
    pub source: u32,
    pub name: &'a str,
    pub rest: Pose,
}

/// A unique node/inverse-bind pair. `parent` is the first palette entry at the
/// nearest ancestor node, or `NONE`; composition follows the node hierarchy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    pub node: u32,
    pub parent: u32,
    pub inverse_bind: Matrix,
}

/// Geometry is local to `node`; skinned parts read consecutive weight rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub node: u32,
    pub weights: u32,
}

/// Four influences of a skinned vertex; zero weights still carry valid indices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weights {
    pub joints: [u8; 4],
    pub weights: [f32; 4],
}

/// A key with tangents in units per tick, without a name or owned storage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveKey {
    pub tick: u32,
    pub interpolation: u32,
    pub value: [f32; 4],
    pub out: [f32; 4],
    pub into: [f32; 4],
}

/// A checked key run, read in place.
#[derive(Clone, Copy, Debug)]
pub struct Curve<'a>(&'a [u8]);

impl Curve<'_> {
    pub fn len(self) -> usize {
        self.0.len() / 56
    }
    pub fn is_empty(self) -> bool {
        self.0.is_empty()
    }
    pub fn key(self, i: usize) -> Option<CurveKey> {
        let b = self.0.get(i.checked_mul(56)?..)?.get(..56)?;
        Some(CurveKey {
            tick: u32_at(b, 0),
            interpolation: u32_at(b, 4),
            value: std::array::from_fn(|j| float(b, 8 + j * 4)),
            out: std::array::from_fn(|j| float(b, 24 + j * 4)),
            into: std::array::from_fn(|j| float(b, 40 + j * 4)),
        })
    }
}

/// A clip's presentation curves. Positions are resolved 16.16 tick positions.
#[derive(Clone, Copy, Debug)]
pub struct AnimationClip<'a> {
    pub name: &'a str,
    pub id: u64,
    pub length: u32,
    pub(crate) curves: &'a [u8],
    pub(crate) keys: &'a [u8],
}

impl<'a> AnimationClip<'a> {
    /// Translation (0), rotation (1), or scale (2) at a node index.
    pub fn curve(self, node: u32, track: u32) -> Option<Curve<'a>> {
        if track > 2 {
            return None;
        }
        let row = node.checked_mul(3)?.checked_add(track)?;
        let b = row_at(self.curves, row, 8)?;
        let start = (u32_at(b, 0) as usize).checked_mul(56)?;
        let size = (u32_at(b, 4) as usize).checked_mul(56)?;
        let end = start.checked_add(size)?;
        Some(Curve(self.keys.get(start..end)?))
    }
    pub fn node_count(self) -> u32 {
        (self.curves.len() / 24) as u32
    }
}

/// A checked model, borrowing all sections without allocation.
#[derive(Clone, Copy, Debug)]
pub struct AnimatedModel<'a> {
    pub geometry: ModelRecord<'a>,
    sections: [&'a [u8]; 8],
}

impl<'a> AnimatedModel<'a> {
    /// Refuses damaged fields, ranges, references and non-finite data before use.
    pub fn read(bytes: &'a [u8]) -> Result<Self, Refused> {
        if bytes.get(5) == Some(&1) {
            return Ok(Self {
                geometry: ModelRecord::read(bytes)?,
                sections: [&[]; 8],
            });
        }
        if bytes.len() < 40 {
            return Err(Refused::Short);
        }
        if bytes[..4] != *b"EXAR" {
            return Err(Refused::Magic);
        }
        if bytes[4] != 5 {
            return Err(Refused::Kind);
        }
        if bytes[5] != 2 {
            return Err(Refused::Version);
        }
        if bytes[6..8] != [0; 2] || bytes[36..40] != [0; 4] {
            return Err(Refused::Field);
        }
        let c: [usize; 7] = std::array::from_fn(|i| u32_at(bytes, 8 + i * 4) as usize);
        if c[1] == 0 || c[1] > 65535 || c[2] > 256 || c[3] > 65535 {
            return Err(Refused::Bound);
        }
        let end = 40usize.checked_add(c[0]).ok_or(Refused::Length)?;
        let geometry = ModelRecord::read(bytes.get(40..end).ok_or(Refused::Length)?)?;
        if c[1] != geometry.counts()[4] as usize {
            return Err(Refused::Length);
        }
        let sizes = [
            c[1] as u64 * 56,
            c[2] as u64 * 56,
            c[3] as u64 * 24,
            geometry.counts()[2] as u64 * 8,
            c[4] as u64 * 20,
            c[3] as u64 * c[1] as u64 * 24,
            c[5] as u64 * 56,
            c[6] as u64,
        ];
        let total = end as u64 + sizes.iter().sum::<u64>();
        if total != bytes.len() as u64 || total > MAX_BYTES as u64 {
            return Err(Refused::Length);
        }
        let mut at = end;
        let sections = sizes.map(|n| {
            let b = &bytes[at..at + n as usize];
            at += n as usize;
            b
        });
        let record = Self { geometry, sections };
        record.check()?;
        Ok(record)
    }
    pub fn node_count(self) -> u32 {
        (self.sections[0].len() / 56) as u32
    }
    pub fn joint_count(self) -> u32 {
        (self.sections[1].len() / 56) as u32
    }
    pub fn clip_count(self) -> u32 {
        (self.sections[2].len() / 24) as u32
    }
    pub fn node(self, i: u32) -> Option<RigNode<'a>> {
        let b = row_at(self.sections[0], i, 56)?;
        Some(RigNode {
            parent: u32_at(b, 0),
            source: u32_at(b, 4),
            name: self.name(b, 8)?,
            rest: self.rest_pose(i)?,
        })
    }
    /// A node's local rest pose, without reading its name.
    pub fn rest_pose(self, i: u32) -> Option<Pose> {
        let b = row_at(self.sections[0], i, 56)?;
        Some(Pose {
            translation: vector(b, 16),
            rotation: Quat {
                x: float(b, 28),
                y: float(b, 32),
                z: float(b, 36),
                w: float(b, 40),
            },
            scale: vector(b, 44),
        })
    }
    /// A node's parent index, without reading its name.
    pub fn parent(self, i: u32) -> Option<u32> {
        Some(u32_at(row_at(self.sections[0], i, 56)?, 0))
    }
    pub fn joint(self, i: u32) -> Option<Joint> {
        let b = row_at(self.sections[1], i, 56)?;
        Some(Joint {
            node: u32_at(b, 0),
            parent: u32_at(b, 4),
            inverse_bind: Matrix(std::array::from_fn(|r| {
                std::array::from_fn(|c| float(b, 8 + r * 16 + c * 4))
            })),
        })
    }
    pub fn binding(self, i: u32) -> Option<Binding> {
        let b = row_at(self.sections[3], i, 8)?;
        Some(Binding {
            node: u32_at(b, 0),
            weights: u32_at(b, 4),
        })
    }
    pub fn weights(self, i: u32) -> Option<Weights> {
        let b = row_at(self.sections[4], i, 20)?;
        Some(Weights {
            joints: b[..4].try_into().ok()?,
            weights: std::array::from_fn(|j| float(b, 4 + j * 4)),
        })
    }
    pub fn clip(self, i: u32) -> Option<AnimationClip<'a>> {
        let b = row_at(self.sections[2], i, 24)?;
        let stride = self.node_count() as usize * 24;
        Some(AnimationClip {
            name: self.name(b, 0)?,
            id: u64_at(b, 8),
            length: u32_at(b, 16),
            curves: row_at(self.sections[5], i, stride)?,
            keys: self.sections[6],
        })
    }
    fn name(self, b: &[u8], at: usize) -> Option<&'a str> {
        let start = u32_at(b, at) as usize;
        let end = start.checked_add(u32_at(b, at + 4) as usize)?;
        std::str::from_utf8(self.sections[7].get(start..end)?).ok()
    }
    fn check(self) -> Result<(), Refused> {
        for i in 0..self.node_count() {
            let n = self.node(i).ok_or(Refused::Field)?;
            if n.parent != NONE && n.parent >= i {
                return Err(Refused::Order);
            }
            let q = n.rest.rotation;
            let norm = q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w;
            if !(0.9998..=1.0002).contains(&norm) || !pose_finite(n.rest) {
                return Err(Refused::Field);
            }
        }
        for i in 0..self.joint_count() {
            let j = self.joint(i).ok_or(Refused::Index)?;
            if j.node >= self.node_count()
                || (j.parent != NONE && j.parent >= i)
                || (i > 0 && self.joint(i - 1).ok_or(Refused::Index)?.node > j.node)
                || (0..i).any(|k| {
                    self.joint(k)
                        .is_some_and(|p| p.node == j.node && p.inverse_bind == j.inverse_bind)
                })
            {
                return Err(Refused::Order);
            }
            if !j.inverse_bind.0.iter().flatten().all(|f| f.is_finite()) {
                return Err(Refused::Field);
            }
            let mut parent = self.node(j.node).ok_or(Refused::Index)?.parent;
            let mut found = NONE;
            while parent != NONE {
                if let Some(k) = (0..i).find(|k| self.joint(*k).is_some_and(|j| j.node == parent)) {
                    found = k;
                    break;
                }
                parent = self.node(parent).ok_or(Refused::Index)?.parent;
            }
            if j.parent != found {
                return Err(Refused::Index);
            }
        }
        let mut next_weight = 0u32;
        for i in 0..self.geometry.counts()[2] {
            let b = self.binding(i).ok_or(Refused::Index)?;
            if b.node >= self.node_count() {
                return Err(Refused::Index);
            }
            if b.weights != NONE {
                if b.weights != next_weight || self.joint_count() == 0 {
                    return Err(Refused::Index);
                }
                next_weight = next_weight
                    .checked_add(self.geometry.part(i).ok_or(Refused::Index)?.vertices[1])
                    .ok_or(Refused::Length)?;
            }
        }
        if (next_weight as usize).checked_mul(20) != Some(self.sections[4].len()) {
            return Err(Refused::Length);
        }
        for i in 0..next_weight {
            let w = self.weights(i).ok_or(Refused::Index)?;
            if w.joints.iter().any(|j| u32::from(*j) >= self.joint_count()) {
                return Err(Refused::Index);
            }
            if !w.weights.iter().all(|w| (0.0..=1.0).contains(w))
                || (w.weights.iter().sum::<f32>() - 1.0).abs() > 1e-4
            {
                return Err(Refused::Field);
            }
        }
        let mut next_key = 0usize;
        for i in 0..self.clip_count() {
            let c = self.clip(i).ok_or(Refused::Field)?;
            if c.name.is_empty()
                || c.id != clip_id(c.name)
                || c.length == 0
                || c.length > 65535
                || u32_at(self.sections[2], i as usize * 24 + 20) != 0
            {
                return Err(Refused::Field);
            }
            if (0..i).any(|j| self.clip(j).is_some_and(|p| p.id == c.id)) {
                return Err(Refused::Order);
            }
            for n in 0..self.node_count() {
                for track in 0..3 {
                    let descriptor = row_at(c.curves, n * 3 + track, 8).ok_or(Refused::Length)?;
                    if u32_at(descriptor, 0) as usize != next_key {
                        return Err(Refused::Order);
                    }
                    let curve = c.curve(n, track).ok_or(Refused::Length)?;
                    let mut previous = None;
                    for k in 0..curve.len() {
                        let key = curve.key(k).ok_or(Refused::Length)?;
                        if previous.is_some_and(|t| t >= key.tick) || key.tick > c.length {
                            return Err(Refused::Order);
                        }
                        previous = Some(key.tick);
                        if key.interpolation > 2
                            || !key
                                .value
                                .iter()
                                .chain(&key.out)
                                .chain(&key.into)
                                .all(|f| f.is_finite())
                            || (track != 1 && [key.value[3], key.out[3], key.into[3]] != [0.0; 3])
                            || (key.interpolation < 2
                                && (key.out != [0.0; 4] || key.into != [0.0; 4]))
                        {
                            return Err(Refused::Field);
                        }
                        let norm: f32 = key.value.iter().map(|f| f * f).sum();
                        if track == 1 && !(0.9998..=1.0002).contains(&norm) {
                            return Err(Refused::Field);
                        }
                    }
                    next_key += curve.len();
                }
            }
        }
        if next_key * 56 != self.sections[6].len() {
            return Err(Refused::Length);
        }
        Ok(())
    }
}

pub(crate) fn pose_finite(p: Pose) -> bool {
    [
        p.translation.x,
        p.translation.y,
        p.translation.z,
        p.rotation.x,
        p.rotation.y,
        p.rotation.z,
        p.rotation.w,
        p.scale.x,
        p.scale.y,
        p.scale.z,
    ]
    .iter()
    .all(|v| v.is_finite())
}
fn float(b: &[u8], at: usize) -> f32 {
    f32::from_bits(u32_at(b, at))
}
fn vector(b: &[u8], at: usize) -> Vec3 {
    Vec3::new(float(b, at), float(b, at + 4), float(b, at + 8))
}
fn row_at(b: &[u8], i: u32, stride: usize) -> Option<&[u8]> {
    b.get((i as usize).checked_mul(stride)?..)?.get(..stride)
}

/// The simulation clip id, hashing the UTF-8 name with the canonical hasher.
pub fn clip_id(name: &str) -> u64 {
    let mut hash = Hasher::new();
    hash.bytes(name.as_bytes());
    hash.finish()
}
