//! A subpath measured for dashing by chords, an approximation of the
//! browser's measure that is not verified (LLP 1187 D5): each curve is
//! halved in its parameter until it is flat to half a unit divided by the
//! matrix's larger column length, and its length is the sum of those chords. A distance falls in a
//! chord and takes the curve parameter interpolated linearly across it; the
//! point there, and every dash between two distances, lies on the curve
//! itself, flattened at the painter's tolerance. Each piece and chord is
//! taken from the callback's point allowance as it is made, by its size in
//! points, so a hostile curve is refused before it is stored.
use exact_gpu_painter::{Allowance, Exhausted, Path, PathVerb, Point, Transform};

type P = [f64; 2];

/// Flat enough at half a pixel of the stroke's scale.
const FLAT: f64 = 0.5;
/// The parameter's range in fixed point, and the shortest span halved.
const T_ONE: u32 = 0x3FFF_FFFF;
const T_SPAN: u32 = 1 << 10;

#[derive(Clone, Copy, Debug)]
enum Piece {
    Line([P; 2]),
    Quad([P; 3]),
    Cubic([P; 4]),
}

#[derive(Clone, Copy, Debug)]
struct Chord {
    /// Length up to the chord's end.
    distance: f64,
    piece: usize,
    /// The curve parameter at the chord's end.
    t: f64,
}

/// What a stored piece or chord costs of the allowance, in points.
const PIECE_POINTS: usize = size_of::<Piece>().div_ceil(size_of::<Point>());
const CHORD_POINTS: usize = size_of::<Chord>().div_ceil(size_of::<Point>());

#[derive(Debug, Default)]
pub(crate) struct Measured {
    pieces: Vec<Piece>,
    chords: Vec<Chord>,
    pub closed: bool,
    /// The most the length can differ from the author's by the rounding of
    /// its points to `f32`: each coordinate is within half a unit in the
    /// last place, which moves a point by at most √½ of a unit and the
    /// chords through it by no more.
    pub rounding: f64,
}

fn lerp(a: P, b: P, t: f64) -> P {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn distance(a: P, b: P) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn half_quad([a, b, c]: [P; 3]) -> [[P; 3]; 2] {
    let (ab, bc) = (lerp(a, b, 0.5), lerp(b, c, 0.5));
    let m = lerp(ab, bc, 0.5);
    [[a, ab, m], [m, bc, c]]
}

fn half_cubic([a, b, c, d]: [P; 4]) -> [[P; 4]; 2] {
    let (ab, bc, cd) = (lerp(a, b, 0.5), lerp(b, c, 0.5), lerp(c, d, 0.5));
    let (abc, bcd) = (lerp(ab, bc, 0.5), lerp(bc, cd, 0.5));
    let m = lerp(abc, bcd, 0.5);
    [[a, ab, abc, m], [m, bcd, cd, d]]
}

/// The larger coordinate distance of `p` from `q`.
fn apart(p: P, q: P) -> f64 {
    (p[0] - q[0]).abs().max((p[1] - q[1]).abs())
}

impl Piece {
    fn at(&self, t: f64) -> P {
        match *self {
            Self::Line([a, b]) => lerp(a, b, t),
            Self::Quad([a, b, c]) => lerp(lerp(a, b, t), lerp(b, c, t), t),
            Self::Cubic([a, b, c, d]) => {
                let (ab, bc, cd) = (lerp(a, b, t), lerp(b, c, t), lerp(c, d, t));
                lerp(lerp(ab, bc, t), lerp(bc, cd, t), t)
            }
        }
    }

    /// The control points of the piece between `t0` and `t1`, as a cubic.
    fn between(&self, t0: f64, t1: f64) -> [P; 4] {
        let cubic = match *self {
            Self::Line([a, b]) => [a, lerp(a, b, 1. / 3.), lerp(a, b, 2. / 3.), b],
            Self::Quad([a, b, c]) => [a, lerp(a, b, 2. / 3.), lerp(c, b, 2. / 3.), c],
            Self::Cubic(p) => p,
        };
        // A cubic's restriction keeps its end points and its derivative
        // there, scaled by the span.
        let derivative = |t: f64| {
            let [a, b, c, d] = cubic;
            let s = 1. - t;
            let k = [3. * s * s, 6. * s * t, 3. * t * t];
            [0, 1].map(|i| k[0] * (b[i] - a[i]) + k[1] * (c[i] - b[i]) + k[2] * (d[i] - c[i]))
        };
        let (p0, p1) = (self.at(t0), self.at(t1));
        let (d0, d1, h) = (derivative(t0), derivative(t1), (t1 - t0) / 3.);
        [
            p0,
            [p0[0] + d0[0] * h, p0[1] + d0[1] * h],
            [p1[0] - d1[0] * h, p1[1] - d1[1] * h],
            p1,
        ]
    }
}

/// One piece being halved into chords.
struct Cut<'a> {
    length: &'a mut f64,
    piece: usize,
    tolerance: f64,
    left: &'a mut Allowance,
}

impl Measured {
    /// The subpaths of `path`, in stroke space, measured at the scale of `t`,
    /// each piece and chord taken from `left`.
    pub fn contours(
        path: &Path,
        t: Transform,
        left: &mut Allowance,
    ) -> Result<Vec<Self>, Exhausted> {
        let [a, b, c, d, _, _] = t.0.map(f64::from);
        let scale = a.hypot(b).max(c.hypot(d));
        let tolerance = FLAT
            / if scale.is_finite() && scale > 0. {
                scale
            } else {
                1.
            };
        let mut out = vec![];
        let mut current = Self::default();
        let (mut start, mut at): (Option<P>, Option<P>) = (None, None);
        let point = |p: Point| p.map(f64::from);
        let finish = |m: &mut Self, out: &mut Vec<Self>| {
            if !m.pieces.is_empty() {
                out.push(std::mem::take(m));
            }
        };
        for verb in path.verbs() {
            let piece = match *verb {
                PathVerb::Move(p) => {
                    finish(&mut current, &mut out);
                    (start, at) = (Some(point(p)), Some(point(p)));
                    continue;
                }
                PathVerb::Close => {
                    if let (Some(s), Some(a)) = (start, at)
                        && !current.pieces.is_empty()
                    {
                        current.push(Piece::Line([a, s]), tolerance, left)?;
                        current.closed = true;
                        finish(&mut current, &mut out);
                    }
                    at = start;
                    continue;
                }
                PathVerb::Line(p) => Piece::Line([at.unwrap_or(point(p)), point(p)]),
                PathVerb::Quad(b, p) => Piece::Quad([at.unwrap_or(point(b)), point(b), point(p)]),
                PathVerb::Cubic(b, c, p) => {
                    Piece::Cubic([at.unwrap_or(point(b)), point(b), point(c), point(p)])
                }
                // A rounded corner the adapter never records: its chord.
                PathVerb::QuarterArc(o, _, b) => {
                    let end = [o[0] + b[0], o[1] + b[1]].map(f64::from);
                    Piece::Line([at.unwrap_or(end), end])
                }
            };
            if start.is_none() {
                start = Some(piece.at(0.));
            }
            at = Some(piece.at(1.));
            current.push(piece, tolerance, left)?;
        }
        finish(&mut current, &mut out);
        Ok(out)
    }

    /// One straight subpath through `points`, for tests.
    #[cfg(test)]
    pub fn polyline(points: &[Point], closed: bool) -> Self {
        let mut m = Self::default();
        let p: Vec<P> = points.iter().map(|p| p.map(f64::from)).collect();
        let left = &mut Allowance::unlimited();
        for w in p.windows(2) {
            m.push(Piece::Line([w[0], w[1]]), FLAT, left).unwrap();
        }
        if closed && let (Some(&a), Some(&b)) = (p.last(), p.first()) {
            m.push(Piece::Line([a, b]), FLAT, left).unwrap();
            m.closed = true;
        }
        m
    }

    fn push(
        &mut self,
        piece: Piece,
        tolerance: f64,
        left: &mut Allowance,
    ) -> Result<(), Exhausted> {
        left.take(PIECE_POINTS)?;
        let index = self.pieces.len();
        self.pieces.push(piece);
        let points: &[P] = match &piece {
            Piece::Line(p) => p,
            Piece::Quad(p) => p,
            Piece::Cubic(p) => p,
        };
        let largest = points.iter().flatten().fold(0f64, |m, v| m.max(v.abs()));
        self.rounding += points.len() as f64
            * largest
            * f64::from(f32::EPSILON)
            * std::f64::consts::FRAC_1_SQRT_2;
        let mut length = self.length();
        let mut cut = Cut {
            length: &mut length,
            piece: index,
            tolerance,
            left,
        };
        match piece {
            Piece::Line([a, b]) => self.chord(&mut cut, distance(a, b), T_ONE),
            Piece::Quad(q) => self.quad(&mut cut, q, 0, T_ONE),
            Piece::Cubic(c) => self.cubic(&mut cut, c, 0, T_ONE),
        }
    }

    fn chord(&mut self, cut: &mut Cut<'_>, d: f64, t: u32) -> Result<(), Exhausted> {
        let before = *cut.length;
        *cut.length += d;
        if *cut.length > before {
            cut.left.take(CHORD_POINTS)?;
            self.chords.push(Chord {
                distance: *cut.length,
                piece: cut.piece,
                t: f64::from(t) / f64::from(T_ONE),
            });
        }
        Ok(())
    }

    fn quad(&mut self, cut: &mut Cut<'_>, q: [P; 3], t0: u32, t1: u32) -> Result<(), Exhausted> {
        let mid = lerp(lerp(q[0], q[2], 0.5), q[1], 0.5);
        if t1 - t0 >= T_SPAN && apart(mid, lerp(q[0], q[2], 0.5)) > cut.tolerance {
            let half = t0 + (t1 - t0) / 2;
            let [a, b] = half_quad(q);
            self.quad(cut, a, t0, half)?;
            self.quad(cut, b, half, t1)
        } else {
            self.chord(cut, distance(q[0], q[2]), t1)
        }
    }

    fn cubic(&mut self, cut: &mut Cut<'_>, c: [P; 4], t0: u32, t1: u32) -> Result<(), Exhausted> {
        let curvy = apart(c[1], lerp(c[0], c[3], 1. / 3.)) > cut.tolerance
            || apart(c[2], lerp(c[0], c[3], 2. / 3.)) > cut.tolerance;
        if t1 - t0 >= T_SPAN && curvy {
            let half = t0 + (t1 - t0) / 2;
            let [a, b] = half_cubic(c);
            self.cubic(cut, a, t0, half)?;
            self.cubic(cut, b, half, t1)
        } else {
            self.chord(cut, distance(c[0], c[3]), t1)
        }
    }

    pub fn length(&self) -> f64 {
        self.chords.last().map_or(0., |c| c.distance)
    }

    /// The piece and its parameter at distance `d`.
    fn locate(&self, d: f64) -> (usize, f64) {
        let i = self
            .chords
            .partition_point(|c| c.distance < d)
            .min(self.chords.len() - 1);
        let chord = self.chords[i];
        let (mut t0, mut d0) = (0., 0.);
        if i > 0 {
            let before = self.chords[i - 1];
            d0 = before.distance;
            if before.piece == chord.piece {
                t0 = before.t;
            }
        }
        let k = ((d - d0) / (chord.distance - d0)).clamp(0., 1.);
        (chord.piece, t0 + (chord.t - t0) * k)
    }

    pub fn point(&self, d: f64) -> Point {
        let (piece, t) = self.locate(d);
        self.pieces[piece].at(t).map(|v| v as f32)
    }

    /// The subpath between distances `a` and `b`, flattened at the painter's
    /// tolerance under `t`, each point taken from `left`.
    pub fn between(
        &self,
        a: f64,
        b: f64,
        t: Transform,
        left: &mut Allowance,
    ) -> Result<Vec<Point>, Exhausted> {
        let ((first, t0), (last, t1)) = (self.locate(a), self.locate(b));
        left.take(1)?;
        let mut out = vec![self.point(a)];
        for i in first..=last {
            let from = if i == first { t0 } else { 0. };
            let to = if i == last { t1 } else { 1. };
            if to <= from && !(i == first && i == last) {
                continue;
            }
            let end = self.pieces[i].at(to).map(|v| v as f32);
            if let Piece::Line(_) = self.pieces[i] {
                left.take(1)?;
                out.push(end);
                continue;
            }
            let [p0, p1, p2, p3] = self.pieces[i]
                .between(from, to)
                .map(|p| p.map(|v| v as f32));
            let mut curve = Path::new();
            curve
                .move_to(p0[0], p0[1])
                .cubic_to(p1[0], p1[1], p2[0], p2[1], p3[0], p3[1]);
            let flat = curve.user_contours_within(t, left)?;
            out.extend(flat.into_iter().flat_map(|c| c.points).skip(1));
            if let Some(last) = out.last_mut() {
                *last = end;
            }
        }
        out.dedup();
        if let [p] = out[..] {
            out.push(p);
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "measure_tests.rs"]
mod tests;
