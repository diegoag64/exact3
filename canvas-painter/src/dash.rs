use crate::shapes::dot;
use exact_gpu_painter::{
    Allowance, Contour, Exhausted, LineCap, Path, Point, StrokeStyle, Transform, stroke_within,
};
use std::sync::Arc;

pub(crate) const CUT_LIMIT: usize = 1 << 18;

/// Why a dashed stroke was not expanded.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    Transitions,
    Exhausted,
}

impl From<Exhausted> for Refusal {
    fn from(_: Exhausted) -> Self {
        Self::Exhausted
    }
}

#[derive(Clone, Default)]
pub(crate) struct Dash {
    lengths: Arc<[f64]>,
    period: f64,
}

#[derive(Clone, Copy)]
struct Phase {
    index: usize,
    left: f64,
}

impl Dash {
    pub fn new(lengths: impl Iterator<Item = f64>) -> Option<Self> {
        let lengths: Arc<[f64]> = lengths.collect();
        let period: f64 = lengths.iter().sum();
        (lengths.len().is_multiple_of(2) && lengths.iter().all(|n| *n >= 0.) && period.is_finite())
            .then_some(Self { lengths, period })
    }

    pub fn active(&self) -> bool {
        self.period > 0.
    }

    /// The same dash list, by identity.
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.lengths, &other.lengths)
    }

    fn phase(&self, offset: f64) -> Phase {
        let mut offset = offset.rem_euclid(self.period);
        let mut phase = Phase {
            index: 0,
            left: self.lengths[0],
        };
        while offset > 0. && offset >= phase.left {
            offset -= phase.left;
            self.next(&mut phase);
        }
        phase.left -= offset;
        phase
    }

    fn next(&self, phase: &mut Phase) {
        phase.index = (phase.index + 1) % self.lengths.len();
        phase.left = self.lengths[phase.index];
    }

    /// Cut the flattened centerline before expanding caps and joins, in stroke space.
    pub fn stroke(
        &self,
        path: &Path,
        style: StrokeStyle,
        t: Transform,
        offset: f64,
        left: &mut Allowance,
    ) -> Result<Vec<Contour>, Refusal> {
        let cut = self.cut(
            path.user_contours_within(t, left)?,
            offset,
            style.cap != LineCap::Butt,
            left,
        )?;
        let mut outline = stroke_within(cut.runs, style, t, left)?;
        for o in cut.dots {
            outline.extend(dot(o, style, t, left)?);
        }
        Ok(outline)
    }

    fn cut(
        &self,
        contours: Vec<Contour>,
        offset: f64,
        dots: bool,
        budget: &mut Allowance,
    ) -> Result<Cuts, Refusal> {
        let start = self.phase(offset);
        let mut out = Cuts::default();
        let mut left = CUT_LIMIT;
        for mut c in contours {
            c.points.dedup();
            if c.closed && c.points.first() == c.points.last() {
                c.points.pop();
            }
            if c.points.len() < 2 {
                continue;
            }
            let count = c.points.len() - usize::from(!c.closed);
            let first_run = out.runs.len();
            let mut run = Vec::new();
            let mut phase = start;
            for (i, (&a, &b)) in c
                .points
                .iter()
                .zip(c.points.iter().cycle().skip(1))
                .take(count)
                .enumerate()
            {
                let [x, y] = a.map(f64::from);
                let [dx, dy] = [f64::from(b[0]) - x, f64::from(b[1]) - y];
                let len = dx.hypot(dy);
                let point = |s| {
                    if s == len {
                        return b;
                    }
                    [(x + dx * s / len) as f32, (y + dy * s / len) as f32]
                };
                let mut s = 0.;
                loop {
                    if phase.left == 0. {
                        left = left.checked_sub(1).ok_or(Refusal::Transitions)?;
                        if !phase.index.is_multiple_of(2) {
                            finish(&mut out, &mut run);
                        } else if dots && self.lengths[phase.index] == 0. {
                            // Its cap, like a zero-length subpath's, is drawn later.
                            budget.take(1)?;
                            out.dots.push(point(s));
                        }
                        self.next(&mut phase);
                    }
                    if s == len {
                        if i + 1 == count && phase.left == 0. {
                            continue;
                        }
                        break;
                    }
                    let step = phase.left.min(len - s);
                    if step == 0. {
                        continue;
                    }
                    let next = (s + step).min(len);
                    if next == s {
                        return Err(Refusal::Transitions);
                    }
                    if phase.index.is_multiple_of(2) {
                        budget.take(1 + usize::from(run.is_empty()))?;
                        if run.is_empty() {
                            run.push(point(s));
                        }
                        run.push(point(next));
                    } else {
                        finish(&mut out, &mut run);
                    }
                    s = next;
                    phase.left -= step;
                }
            }
            finish(&mut out, &mut run);
            if c.closed {
                let origin = c.points[0];
                let runs = &out.runs[first_run..];
                if let (Some(first), Some(last)) = (runs.first(), runs.last())
                    && first.points.first() == Some(&origin)
                    && last.points.last() == Some(&origin)
                    && phase.left < self.lengths[phase.index]
                {
                    if runs.len() == 1 {
                        out.runs[first_run].closed = true;
                    } else {
                        let mut tail = out.runs.pop().unwrap();
                        tail.points.extend(out.runs[first_run].points.drain(1..));
                        out.runs[first_run] = tail;
                    }
                }
            }
        }
        #[cfg(debug_assertions)]
        {
            out.events = CUT_LIMIT - left;
        }
        Ok(out)
    }
}

#[derive(Default)]
struct Cuts {
    runs: Vec<Contour>,
    dots: Vec<Point>,
    #[cfg(debug_assertions)]
    events: usize,
}

fn finish(out: &mut Cuts, points: &mut Vec<Point>) {
    if !points.is_empty() {
        out.runs.push(Contour {
            points: std::mem::take(points),
            closed: false,
        });
    }
}

#[cfg(test)]
#[path = "dash_tests.rs"]
mod tests;
