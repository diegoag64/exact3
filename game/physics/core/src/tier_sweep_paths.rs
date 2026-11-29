//! The changed trajectories of one substep, including those an impact
//! adds. The step replays any pair these bounds discover before publication.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Support {
    Open,
    Impact,
    Manifold,
}

impl Support {
    pub(crate) fn at_gap(gap: f32, slop: f32) -> Self {
        if gap <= slop {
            Self::Manifold
        } else {
            Self::Open
        }
    }
    pub(super) fn impact(&mut self) {
        if *self == Self::Open {
            *self = Self::Impact;
        }
    }
}

/// A closing witness of a moving or rebounding pair requires a response at
/// geometric contact, including a witness at the substep's end.
pub(super) fn owes_impact(
    normal_speed: f32,
    moving: bool,
    restitution: f32,
    config: PhysicsConfig,
) -> bool {
    normal_speed < -1e-6
        && (moving || restitution > 0. && normal_speed < -config.restitution_threshold)
}

/// Contacts on one plane. The fastest geometric contact remains the fallback
/// when the face cannot stay together during a substep.
pub(super) struct ClosingFace {
    fastest: Option<(f32, [V; 2])>,
    speed_range: [f32; 2],
    sum: [V; 2],
    speed_sum: f32,
    count: u32,
}

impl ClosingFace {
    pub(super) fn new() -> Self {
        Self {
            fastest: None,
            speed_range: [f32::INFINITY, f32::NEG_INFINITY],
            sum: [V::ZERO; 2],
            speed_sum: 0.,
            count: 0,
        }
    }

    pub(super) fn add(&mut self, speed: f32, arms: [V; 2], touching: bool, share: bool) {
        if touching && self.fastest.is_none_or(|old| speed < old.0) {
            self.fastest = Some((speed, arms));
        }
        if share {
            self.speed_range[0] = self.speed_range[0].min(speed);
            self.speed_range[1] = self.speed_range[1].max(speed);
            self.speed_sum += speed;
            self.sum[0] += arms[0];
            self.sum[1] += arms[1];
            self.count += 1;
        }
    }

    pub(super) fn witness(&self, tolerance: f32) -> Option<(f32, [V; 2])> {
        let fastest = self.fastest?;
        if self.count > 1
            && self.speed_range[1] - self.speed_range[0] <= tolerance
            && self.speed_range[1] < 0.
        {
            let count = self.count as f32;
            Some((self.speed_sum / count, self.sum.map(|arm| arm / count)))
        } else {
            Some(fastest)
        }
    }
}

impl Drift {
    pub(super) fn stage_path(paths: &mut Vec<(u32, Aabb)>, d: &Derived, body: &Body, h: f32) {
        // Drift owns the refusal for an unrepresentable trajectory.
        let Some((travel, angle)) = displacement(body, h) else {
            return;
        };
        #[cfg(test)]
        d.visit(1);
        for id in d.family(body.id.index) {
            #[cfg(test)]
            d.visit(1);
            let Some(p) = d.get(id).filter(|p| p.collider.is_some()) else {
                continue;
            };
            if body.p == p.body.p && body.rot == p.body.rot && travel == Vec3::ZERO && angle == 0. {
                continue;
            }
            let margin = p.body.radius * angle.min(2.);
            let start = if body.p == p.body.p && body.rot == p.body.rot {
                p.placed.bounds(margin)
            } else {
                p.parts.placed(body).bounds(margin)
            };
            let path = Aabb {
                min: start.min + Vec3::new(travel.x.min(0.), travel.y.min(0.), travel.z.min(0.)),
                max: start.max + Vec3::new(travel.x.max(0.), travel.y.max(0.), travel.z.max(0.)),
            };
            if !p.bound.contains(&path) {
                paths.push((id, path));
            }
        }
    }

    pub(super) fn gather_paths(&mut self, w: &World, d: &Derived) {
        let swept = |p: &Proxy, q: &Proxy| {
            (p.body.rigid.ccd_mode | q.body.rigid.ccd_mode) & !NO_SLEEP == CcdMode::SWEPT
        };
        self.changed_paths.sort_unstable_by(|a, b| {
            #[cfg(test)]
            d.visit(1);
            a.1.min.x.total_cmp(&b.1.min.x)
        });
        for (i, &(id, path)) in self.changed_paths.iter().enumerate() {
            let p = d.get(id).unwrap();
            query_path(w, d, path, |other| {
                #[cfg(test)]
                d.visit(1);
                if d.get(other).is_some_and(|q| swept(p, q)) {
                    self.discovered.extend(d.candidate(p, other, path));
                }
            });
            for &(other, bound) in &self.changed_paths[i + 1..] {
                #[cfg(test)]
                d.visit(1);
                if bound.min.x > path.max.x {
                    break;
                }
                let q = d.get(other).unwrap();
                if p.body.id != q.body.id && path.intersects(&bound) && p.allows(q) && swept(p, q) {
                    self.discovered
                        .push(Pair::new(p.id, q.id).expect("distinct colliders"));
                }
            }
        }
    }
}
