//! One step of a scene, judged pair by pair from its authored geometry: the
//! end overlap, a crossing of the start's separating axis or of a surface, and
//! the impact that a launch known to meet the other body must show.
use super::witness::*;
use exact_game_core::Entity;
use exact_game_math::{Pose, Vec3};

pub(crate) const SLOP: f32 = 0.005;
/// Free-path samples per step.
const SAMPLES: usize = 128;

#[derive(Clone)]
pub(crate) struct Tracked {
    pub entity: Entity,
    pub solid: Solid,
    /// Authored swept: a launch known to meet must show an impact.
    pub swept: bool,
    /// Collision layers: the body is on `.0` and touches `.1`.
    pub layers: (u32, u32),
}

impl Tracked {
    pub fn new(entity: Entity, solid: Solid, swept: bool) -> Self {
        Self {
            entity,
            solid,
            swept,
            layers: (1, u32::MAX),
        }
    }
}

/// A recorded impact: its pair and its time as a fraction of the substep.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    pub low: Entity,
    pub high: Entity,
    pub toi: f32,
    pub redirected: bool,
}

#[derive(Default, Debug)]
pub(crate) struct Verdict {
    pub penetration: f32,
    pub crossing: Vec<String>,
    pub early_redirects: Vec<[f32; 3]>,
    pub unanswered: Vec<String>,
    pub known: usize,
}

impl Verdict {
    pub fn merge(&mut self, other: Verdict) {
        self.penetration = self.penetration.max(other.penetration);
        self.crossing.extend(other.crossing);
        self.early_redirects.extend(other.early_redirects);
        self.unanswered.extend(other.unanswered);
        self.known += other.known;
    }
}

fn reach(parts: &[Part], centre: Vec3) -> f32 {
    parts
        .iter()
        .flat_map(|p| {
            p.points
                .iter()
                .map(move |&q| (q - centre).length() + p.radius)
        })
        .fold(0., f32::max)
}

/// Whether a straight path from `from` to `to` passes through a surface part
/// from its front, ending more than slop behind it.
fn through_surface(surface: &[Part], from: Vec3, to: Vec3) -> bool {
    surface.iter().any(|part| {
        let n = part.faces[0];
        let (h0, h1) = ((from - part.points[0]).dot(n), (to - part.points[0]).dot(n));
        h0 > 0. && h1 < -SLOP && part.covers(from + (to - from) * (h0 / (h0 - h1)))
    })
}

/// Whether the straight paths from the start poses to the end poses overlap
/// by more than slop somewhere between them.
fn chord_meets(a: (&Solid, Pose, Pose), b: (&Solid, Pose, Pose), planar: bool) -> bool {
    use exact_game_math::Lerp;
    let at = |(solid, p0, p1): (&Solid, Pose, Pose), s: f32| {
        solid.placed(Pose {
            translation: p0.translation + (p1.translation - p0.translation) * s,
            rotation: p0.rotation.lerp(p1.rotation, s),
            ..p0
        })
    };
    (1..32).any(|k| {
        let s = k as f32 / 32.;
        solid_separation(&at(a, s), &at(b, s), planar).0 < -SLOP
    })
}

/// The first sampled fraction of the step at which the free paths overlap by
/// more than twice the slop, with a surface met from its front.
fn first_meeting(a: (&Free, &Solid), b: (&Free, &Solid), planar: bool, h: f32) -> Option<f32> {
    for k in 1..=SAMPLES {
        let t = h * k as f32 / SAMPLES as f32;
        let (pa, pb) = (a.0.at(t, h), b.0.at(t, h));
        let (sa, sb) = (a.1.placed(pa), b.1.placed(pb));
        let met = if b.1.surface {
            let centre = pa.transform(a.0.centre);
            sb.iter().any(|part| {
                (centre - part.points[0]).dot(part.faces[0]) > 0.
                    && sa
                        .iter()
                        .any(|q| separation(q, part, planar).0 < -2. * SLOP)
            })
        } else {
            solid_separation(&sa, &sb, planar).0 < -2. * SLOP
        };
        if met {
            return Some(k as f32 / SAMPLES as f32);
        }
    }
    None
}

/// Judges one step. `before` holds each body's free trajectory at the start,
/// `after` its end pose; `hits` is what the step published.
pub(crate) fn judge(
    bodies: &[Tracked],
    before: &[Free],
    after: &[Pose],
    hits: &[Hit],
    planar: bool,
    h: f32,
) -> Verdict {
    let mut verdict = Verdict::default();
    for i in 0..bodies.len() {
        for j in 0..bodies.len() {
            let (a, b) = (&bodies[i], &bodies[j]);
            if i == j
                || a.solid.surface
                || (j < i && !b.solid.surface)
                || a.layers.0 & b.layers.1 == 0
                || b.layers.0 & a.layers.1 == 0
            {
                continue;
            }
            let moving = |k: usize| {
                let f = &before[k];
                f.linear != Vec3::ZERO
                    || f.angular != Vec3::ZERO
                    || f.target.is_some()
                    || after[k] != f.pose
            };
            let start = [
                a.solid.placed(before[i].pose),
                b.solid.placed(before[j].pose),
            ];
            let end = [a.solid.placed(after[i]), b.solid.placed(after[j])];
            let name = format!("{:?}/{:?}", a.entity, b.entity);
            let (gap, axis) = solid_separation(&start[0], &start[1], planar);
            let depth = -solid_separation(&end[0], &end[1], planar).0;
            verdict.penetration = verdict.penetration.max(depth);
            if !(moving(i) || moving(j)) || gap <= SLOP {
                continue;
            }
            let centres = [
                [before[i].pose.translation, after[i].translation],
                [before[j].pose.translation, after[j].translation],
            ];
            let crossed = if b.solid.surface {
                through_surface(&start[1], centres[0][0], centres[0][1])
            } else {
                let moved = (centres[0][1] - centres[0][0]) - (centres[1][1] - centres[1][0]);
                let aimed = moved.dot(axis) >= 0.8 * moved.length() && moved != Vec3::ZERO;
                let order = |parts: &[Vec<Part>; 2]| {
                    let (a0, a1) = extent(&parts[0], axis);
                    let (b0, b1) = extent(&parts[1], axis);
                    (b0 + b1) * 0.5 - (a0 + a1) * 0.5
                };
                aimed
                    && order(&start) > 0.
                    && order(&end) < 0.
                    && chord_meets(
                        (&a.solid, before[i].pose, after[i]),
                        (&b.solid, before[j].pose, after[j]),
                        planar,
                    )
            };
            if crossed {
                verdict.crossing.push(name.clone());
            }
            if !(a.swept || b.swept) {
                continue;
            }
            let bound = |k: usize, parts: &[Part]| {
                let f = &before[k];
                if f.target.is_some() {
                    return f32::INFINITY;
                }
                let centre = f.pose.transform(f.centre);
                (f.linear.length() + f.angular.length() * reach(parts, centre)) * h
            };
            if gap > bound(i, &start[0]) + bound(j, &start[1]) + 2. * SLOP {
                continue;
            }
            let Some(meet) =
                first_meeting((&before[i], &a.solid), (&before[j], &b.solid), planar, h)
            else {
                continue;
            };
            verdict.known += 1;
            let late = meet + 2. / SAMPLES as f32 + 1e-3;
            let pair = |x: &Hit| {
                (x.low == a.entity && x.high == b.entity)
                    || (x.low == b.entity && x.high == a.entity)
            };
            let touches = |x: &Hit| {
                [x.low, x.high]
                    .iter()
                    .any(|&e| e == a.entity || e == b.entity)
            };
            // A conservative projection answers a meeting only when it changed
            // the motion at a nearby material surface.
            let material = |x: &Hit| {
                if !x.redirected {
                    return true;
                }
                let t = x.toi * h;
                let sa = a.solid.placed(before[i].at(t, h));
                let sb = b.solid.placed(before[j].at(t, h));
                pair(x) && solid_separation(&sa, &sb, planar).0 <= SLOP
            };
            let answered = hits.iter().any(|x| material(x) && pair(x) && x.toi <= late)
                || hits
                    .iter()
                    .any(|x| material(x) && touches(x) && x.toi <= meet);
            if !answered {
                for x in hits.iter().filter(|x| x.redirected && pair(x)) {
                    let t = x.toi * h;
                    let sa = a.solid.placed(before[i].at(t, h));
                    let sb = b.solid.placed(before[j].at(t, h));
                    verdict.early_redirects.push([
                        x.toi,
                        solid_separation(&sa, &sb, planar).0,
                        meet,
                    ]);
                }
                verdict.unanswered.push(format!("{name} meets at {meet}"));
            }
        }
    }
    verdict
}
