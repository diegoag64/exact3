//! Presentation curves indexed by node or joint, with no library or name lookup.

#![forbid(unsafe_code)]

use exact_game_asset::animation::{AnimatedModel, AnimationClip, CurveKey};
use exact_game_asset::Refused;
use exact_game_clips::curves::{blend, sample as value_from};
use exact_game_clips::{Interp, Key, Kind, Value};
use exact_game_math::{Pose, Quat, Vec3};

/// A resolved model clip, its position in 16.16 ticks, and a nonnegative weight.
#[derive(Clone, Copy, Debug)]
pub struct InPlay<'a> {
    pub clip: AnimationClip<'a>,
    pub position: u64,
    pub weight: f32,
}

impl<'a> InPlay<'a> {
    /// Pairs simulation and presentation by name hash and length, refusing a
    /// stale bake before sampling. This path is optional for index-only players.
    pub fn paired(
        clip: AnimationClip<'a>,
        id: u64,
        length: u32,
        position: u64,
        weight: f32,
    ) -> Result<Self, Refused> {
        if clip.id != id || clip.length != length {
            return Err(Refused::Unlike);
        }
        if !weight.is_finite() || weight < 0.0 {
            return Err(Refused::Field);
        }
        Ok(Self {
            clip,
            position,
            weight,
        })
    }
}

/// Counts only exist in development; each invocation owns its reading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    #[cfg(debug_assertions)]
    pub nodes: u64,
    #[cfg(debug_assertions)]
    pub curves: u64,
    #[cfg(debug_assertions)]
    pub keys: u64,
}

/// Writes a contiguous run of nodes' local poses. Missing tracks use rest poses;
/// missing tracks in a blend use only clips having that track, as the named form.
/// Refuses too many clips, invalid weights and ranges before writing. No allocation.
pub fn sample_nodes(
    model: AnimatedModel<'_>,
    entries: &[InPlay<'_>],
    first: u32,
    output: &mut [Pose],
) -> Result<Work, Refused> {
    sample(model, entries, first, output, false)
}

/// Writes a contiguous run of palette joints' local poses, indexed through each
/// joint's node. Non-joint ancestors are sampled separately with `sample_nodes`.
pub fn sample_joints(
    model: AnimatedModel<'_>,
    entries: &[InPlay<'_>],
    first: u32,
    output: &mut [Pose],
) -> Result<Work, Refused> {
    sample(model, entries, first, output, true)
}

fn sample(
    model: AnimatedModel<'_>,
    entries: &[InPlay<'_>],
    first: u32,
    output: &mut [Pose],
    joints: bool,
) -> Result<Work, Refused> {
    let count = if joints {
        model.joint_count()
    } else {
        model.node_count()
    };
    if u64::from(first) + output.len() as u64 > u64::from(count) {
        return Err(Refused::Index);
    }
    if entries.len() > 3
        || entries.iter().any(|e| {
            !e.weight.is_finite() || e.weight < 0.0 || e.clip.node_count() != model.node_count()
        })
    {
        return Err(Refused::Field);
    }
    #[cfg(debug_assertions)]
    let mut work = Work::default();
    #[cfg(not(debug_assertions))]
    let work = Work::default();
    for (i, out) in output.iter_mut().enumerate() {
        let index = first + i as u32;
        let node = if joints {
            model.joint(index).ok_or(Refused::Index)?.node
        } else {
            index
        };
        *out = model.rest_pose(node).ok_or(Refused::Index)?;
        #[cfg(debug_assertions)]
        {
            work.nodes += 1;
        }
        for (track, kind) in [Kind::Vec3, Kind::Rotation, Kind::Vec3]
            .into_iter()
            .enumerate()
        {
            let mut values = [([0.0; 4], 0.0, false); 3];
            let mut n = 0;
            for e in entries.iter().filter(|e| e.weight > 0.0) {
                let curve = e.clip.curve(node, track as u32).ok_or(Refused::Index)?;
                #[cfg(debug_assertions)]
                {
                    work.curves += 1;
                }
                if curve.is_empty() {
                    continue;
                }
                let (value, step) = value_from(
                    kind,
                    curve.len(),
                    |i| {
                        #[cfg(debug_assertions)]
                        {
                            work.keys += 1;
                        }
                        unpack(curve.key(i).expect("checked curve index"))
                    },
                    e.position.min(u64::from(e.clip.length) << 16),
                )
                .ok_or(Refused::Field)?;
                values[n] = (value, e.weight, step);
                n += 1;
            }
            if n == 0 {
                continue;
            }
            let value = blend(kind, &values[..n]).ok_or(Refused::Field)?;
            match track {
                0 => out.translation = Vec3::unpack(value),
                1 => out.rotation = Quat::unpack(value),
                _ => out.scale = Vec3::unpack(value),
            }
        }
    }
    Ok(work)
}

fn unpack(k: CurveKey) -> Key {
    Key {
        tick: k.tick,
        value: k.value,
        interp: match k.interpolation {
            0 => Interp::Step,
            1 => Interp::Linear,
            _ => Interp::Cubic {
                out: k.out,
                into: k.into,
            },
        },
    }
}
