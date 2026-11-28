use crate::measure::Measured;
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

    /// Cut the centerline before expanding caps and joins, in stroke space:
    /// each subpath is measured as the browser measures it ([`Measured`]).
    pub fn stroke(
        &self,
        path: &Path,
        style: StrokeStyle,
        t: Transform,
        offset: f64,
        left: &mut Allowance,
    ) -> Result<Vec<Contour>, Refusal> {
        let cut = self.cut(
            Measured::contours(path, t, left)?,
            offset,
            style.cap != LineCap::Butt,
            t,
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
        contours: Vec<Measured>,
        offset: f64,
        dots: bool,
        t: Transform,
        budget: &mut Allowance,
    ) -> Result<Cuts, Refusal> {
        let start = self.phase(offset);
        let mut out = Cuts::default();
        let mut left = CUT_LIMIT;
        for c in contours {
            let length = c.length();
            if length == 0. {
                continue;
            }
            let first_run = out.runs.len();
            // The on interval being cut, from its start, and the first one's.
            let mut on: Option<f64> = None;
            let mut first_start = None;
            let mut emit =
                |out: &mut Cuts, on: &mut Option<f64>, to: f64, budget: &mut Allowance| {
                    if let Some(from) = on.take() {
                        first_start.get_or_insert(from);
                        let points = c.between(from, to, t, budget)?;
                        out.runs.push(Contour {
                            points,
                            closed: false,
                        });
                    }
                    Ok::<_, Exhausted>(())
                };
            let mut phase = start;
            let mut d = 0.;
            loop {
                // An on interval that reaches the end exactly stops there,
                // still on: the seam rule below decides it.
                if phase.left == 0.
                    && d == length
                    && phase.index.is_multiple_of(2)
                    && self.lengths[phase.index] > 0.
                {
                    break;
                }
                if phase.left == 0. {
                    left = left.checked_sub(1).ok_or(Refusal::Transitions)?;
                    if !phase.index.is_multiple_of(2) {
                        emit(&mut out, &mut on, d, budget)?;
                    } else if dots && self.lengths[phase.index] == 0. {
                        // Its cap, like a zero-length subpath's, is drawn later.
                        budget.take(1)?;
                        out.dots.push(c.point(d));
                    }
                    self.next(&mut phase);
                    continue;
                }
                if d == length {
                    break;
                }
                // An interval that ends at a closed subpath's seam within the
                // rounding of its points ends there: the author's lengths
                // reach the seam, and must neither run past it nor stop short.
                let reach = d + phase.left;
                let snapped = c.closed && reach != length && (length - reach).abs() <= c.rounding;
                let next = if snapped { length } else { reach.min(length) };
                if phase.index.is_multiple_of(2) {
                    on.get_or_insert(d);
                } else {
                    emit(&mut out, &mut on, d, budget)?;
                }
                // An interval that reaches its end is spent exactly: its
                // rounded remainder never returns to the same position.
                phase.left = if snapped || next >= reach {
                    0.
                } else {
                    phase.left - (next - d)
                };
                d = next;
            }
            // A dash still on past the seam of a closed subpath joins the
            // first when that begins there.
            let on_past = on.is_some() && phase.index.is_multiple_of(2);
            // Ending exactly at a closed seam, the browser joins the dash to
            // the first under butt caps; under square or round caps it keeps
            // the two ends apart and draws a zero-length dash's cap at the
            // seam (`dash-ends.mjs`).
            let exact = on_past && phase.left == 0.;
            emit(&mut out, &mut on, length, budget)?;
            if c.closed && exact && dots && first_start == Some(0.) {
                budget.take(1)?;
                out.dots.push(c.point(length));
            } else if c.closed && on_past && first_start == Some(0.) {
                if out.runs.len() - first_run == 1 {
                    out.runs[first_run].closed = true;
                } else {
                    let mut tail = out.runs.pop().unwrap();
                    tail.points.extend(out.runs[first_run].points.drain(1..));
                    out.runs[first_run] = tail;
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

#[cfg(test)]
#[path = "dash_tests.rs"]
mod tests;
