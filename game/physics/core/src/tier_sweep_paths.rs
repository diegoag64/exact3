//! The changed trajectories of one substep, including those an impact
//! adds. The step replays any pair these bounds discover before publication.
use super::*;

/// What holds a swept pair this tick: nothing yet (`Open`), a response that
/// was no strike (`Responded`), a strike (`Impact`), or the manifold it rested
/// on when the step gathered it. Physical support and whether a strike has
/// occurred are separate: a slow response supports a pair without striking it.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Support {
    Open,
    Responded,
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
    /// Records a response, and whether it was a strike.
    pub(super) fn respond(&mut self, struck: bool) {
        *self = match (*self, struck) {
            (Self::Open | Self::Responded, true) => Self::Impact,
            (Self::Open, false) => Self::Responded,
            (kept, _) => kept,
        };
    }
    /// Whether a response has held the pair this tick.
    pub(super) fn responded(self) -> bool {
        matches!(self, Self::Responded | Self::Impact)
    }
    /// Whether the pair was open when gathered and has not been struck.
    pub(super) fn unstruck(self) -> bool {
        matches!(self, Self::Open | Self::Responded)
    }
}

/// Whether a response is an impact (LLP 1188 D7): a pair open when the step
/// gathered it and not yet struck this tick that closes faster than a body
/// may sleep, or a pair resting on its manifold or already struck this tick
/// that closes faster than the restitution threshold, the speed a contact
/// answers with a bounce. A resting, rolling or sliding pair's responses hold
/// it on its surface and are contacts, which the touching set reports.
pub(super) fn strikes(support: Support, normal_speed: f32, config: PhysicsConfig) -> bool {
    let threshold = if support.unstruck() {
        config.linear_sleep_speed
    } else {
        config.restitution_threshold
    };
    -normal_speed > threshold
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
        // Ordered by the bound's lowest X, then by collider and the rest of
        // the bound: a total order, so every sort gives the same list.
        sort_by(&mut self.changed_paths, |a, b| {
            #[cfg(test)]
            d.visit(1);
            let rest = |bound: &Aabb| {
                [
                    bound.min.y,
                    bound.min.z,
                    bound.max.x,
                    bound.max.y,
                    bound.max.z,
                ]
            };
            let (x, y) = (rest(&a.1), rest(&b.1));
            let order = a.1.min.x.total_cmp(&b.1.min.x).then(a.0.cmp(&b.0));
            (0..5)
                .fold(order, |o, i| o.then(x[i].total_cmp(&y[i])))
                .is_lt()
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
