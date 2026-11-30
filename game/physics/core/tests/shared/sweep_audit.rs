//! Development-only work counts and poses on the intervals the step actually flew.
use super::*;

pub(crate) type ClampSample = (V, [usize; 2], Vec<Body>, Vec<Body>);

#[derive(Default)]
pub(crate) struct Audit {
    pub law: Option<Vec<ClampSample>>,
    pub cost: Cost,
    pub clamps: Vec<([EntityKey; 2], u32, f32, V)>,
    pub watched_body: Option<EntityKey>,
    pub held_intervals: u64,
    pub redirections: Vec<(ManifoldKey, f32)>,
    pub record: Option<crate::capture::Capture>,
    pub counts: [u64; 5], // substeps, search entries, distance iterations, clamps, trial endpoints
}

impl Audit {
    pub(super) fn incoming(
        &self,
        d: &Derived,
        b: &[Body],
        flight: &[Flight],
        clock: f32,
    ) -> Result<Option<Vec<Body>>, StepError> {
        if self.law.is_none() {
            return Ok(None);
        }
        let mut input = b.to_vec();
        for (k, body) in input.iter_mut().enumerate() {
            if flight[k].clamped {
                *body = at_time(d, b, flight, (k, 0.), clock)?.0;
                body.rigid.motion_kind = MotionKind::KINEMATIC;
            }
        }
        Ok(Some(input))
    }
    pub(super) fn motion(
        &mut self,
        d: &Derived,
        n: V,
        clock: f32,
        input: Option<Vec<Body>>,
        ids: [usize; 2],
        bodies: &[Body],
        flight: &[Flight],
    ) -> Result<(), StepError> {
        if let (Some(samples), Some(input)) = (&mut self.law, input) {
            let output = (0..bodies.len())
                .map(|k| {
                    if !input[k].dynamic() {
                        return Ok(input[k]);
                    }
                    let mut b = bodies[k];
                    if flight[k].carrier.is_some() {
                        b.v = at_time(d, bodies, flight, (k, 0.), clock)?.0.v;
                    } else if flight[k].clamped && !flight[k].projected {
                        b.v = V::ZERO;
                    }
                    Ok(b)
                })
                .collect::<Result<_, StepError>>()?;
            samples.push((n, ids, input, output));
        }
        Ok(())
    }
    /// The first projection can leave a tangent flight. A different face
    /// reached later can stop that same pair a second time.
    pub(crate) fn later_planes(&self) -> u64 {
        let mut extra = 0;
        for (i, &(pair, sub, time, normal)) in self.clamps.iter().enumerate() {
            let prior = self.clamps[..i]
                .iter()
                .filter(|e| e.0 == pair && e.1 == sub);
            if normal != V::ZERO
                && prior.clone().any(|e| e.2 < time)
                && prior
                    .clone()
                    .all(|e| e.2 < time && e.3 != V::ZERO && normal.dot(e.3).abs() < 0.99)
            {
                extra += 1;
            }
        }
        extra
    }
    pub(super) fn observing(&self) -> bool {
        self.record.is_some() || std::env::var_os("SWEEP_MOTION").is_some()
    }
    pub(super) fn interval(
        &mut self,
        d: &Derived,
        b: &[Body],
        flight: &[Flight],
        from: f32,
        to: f32,
    ) {
        if to > from
            && self.watched_body.is_some_and(|id| {
                b.iter()
                    .zip(flight)
                    .any(|(body, f)| body.id == id && f.clamped)
            })
        {
            self.held_intervals += 1;
        }
        self.cost.frame(self.counts[0], d, b, flight, from, to);
        if let Some(cap) = &mut self.record {
            // Absolute holds and exhausted stationary projections apply to the
            // whole interval. A unilateral moving plane acts only at the samples
            // where it actually changes the root's unconstrained placement.
            let fixed: Vec<_> = flight
                .iter()
                .enumerate()
                .map(|(i, f)| {
                    f.carrier.is_none()
                        && (f.clamped
                            || f.projected
                                && at_time(d, b, flight, (i, 0.), from).unwrap().0.pose
                                    == at_time(d, b, flight, (i, 0.), to).unwrap().0.pose)
                })
                .collect();
            cap.flight(self.counts[0], from, to, |id, t| {
                let i = b.iter().position(|v| v.id.index == id)?;
                if flight.is_empty() {
                    let mut x = b[i];
                    x.drift(t).unwrap();
                    Some((x.pose, false))
                } else {
                    let p = at_time(d, b, flight, (i, 0.), t).unwrap().0.pose;
                    let mut held = fixed[i];
                    if let Some((_, anchor)) = flight[i].carrier {
                        let mut free = b[i];
                        if t > anchor.at {
                            free.unconstrained(t - anchor.at, flight[i]).unwrap();
                        }
                        held = p != free.pose;
                    }
                    Some((p, held))
                }
            });
        }
    }
}

impl Drop for Audit {
    fn drop(&mut self) {
        if self.counts[0] > 0 && std::env::var_os("PHYSICS_SWEEP_COUNTS").is_some() {
            let [steps, entries, iterations, clamps, probes] = self.counts;
            eprintln!("sweep-counts {steps} {entries} {iterations} {clamps} {probes}");
        }
    }
}
#[derive(Default)]
pub struct Cost {
    path: Option<Option<std::ffi::OsString>>,
    rows: Vec<(u64, u32, [f32; 7], [f32; 7], f32, f32, f32, f32)>,
}
impl Cost {
    pub(crate) fn reset(&mut self, sub: u64) {
        if self
            .path
            .get_or_insert_with(|| std::env::var_os("SWEEP_MOTION"))
            .is_some()
        {
            self.rows
                .push((sub, u32::MAX, [0.; 7], [0.; 7], 0., 0., 0., 0.));
        }
    }
    pub(crate) fn publish(&mut self, sub: u64) {
        if self
            .path
            .get_or_insert_with(|| std::env::var_os("SWEEP_MOTION"))
            .is_some()
        {
            self.rows
                .push((sub, u32::MAX - 1, [0.; 7], [0.; 7], 0., 0., 0., 0.));
        }
    }
    fn frame(&mut self, sub: u64, d: &Derived, b: &[Body], flight: &[Flight], from: f32, to: f32) {
        if self
            .path
            .get_or_insert_with(|| std::env::var_os("SWEEP_MOTION"))
            .is_none()
            || to <= from
        {
            return;
        }
        for (i, x) in b.iter().enumerate().filter(|(_, a)| a.dynamic()) {
            let at = |s| {
                if flight.is_empty() {
                    let mut v = *x;
                    v.drift(s).unwrap();
                    v.pose
                } else {
                    at_time(d, b, flight, (i, 0.), s).unwrap().0.pose
                }
            };
            let xyz = crate::capture::seven;
            let (start, end) = (xyz(at(from)), xyz(at(to)));
            let held = flight
                .get(i)
                .is_some_and(|f| (f.clamped || f.projected && start == end) && f.carrier.is_none());
            self.rows.push((
                sub,
                x.id.index,
                start,
                end,
                from,
                to,
                if held { to - from } else { 0. },
                if flight.get(i).is_some_and(|f| f.carrier.is_some()) {
                    to - from
                } else {
                    0.
                },
            ));
        }
    }
}
impl Drop for Cost {
    fn drop(&mut self) {
        use std::io::Write;
        let Some(Some(p)) = &self.path else { return };
        let mut out = std::io::BufWriter::new(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .unwrap(),
        );
        out.write_all(&(self.rows.len() as u32).to_le_bytes())
            .unwrap();
        for &(s, i, a, b, from, to, h, v) in &self.rows {
            out.write_all(&(s as u32).to_le_bytes()).unwrap();
            out.write_all(&i.to_le_bytes()).unwrap();
            for x in a.into_iter().chain(b).chain([from, to, h, v]) {
                out.write_all(&x.to_le_bytes()).unwrap();
            }
        }
    }
}

#[test]
fn a_second_clamp_needs_a_later_nonparallel_face() {
    let mut a = Audit::default();
    let pair = [
        EntityKey {
            index: 0,
            generation: 0,
        },
        EntityKey {
            index: 1,
            generation: 0,
        },
    ];
    a.clamps.push((pair, 0, 0.25, V::Y));
    a.clamps.push((pair, 0, 0.25, V::X));
    assert_eq!(a.later_planes(), 0);
    a.clamps.pop();
    a.clamps.push((pair, 0, 0.5, V::Y));
    assert_eq!(a.later_planes(), 0);
    a.clamps.pop();
    a.clamps.push((pair, 0, 0.5, V::X));
    assert_eq!(a.later_planes(), 1);
}
