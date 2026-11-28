//! The changed trajectories of one substep, including those an impact
//! adds. The step replays any pair these bounds discover before publication.
use super::*;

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
