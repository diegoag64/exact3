//! The nearest points of two cores, and how deep two cores that meet are inside
//! each other.
//!
//! A shape is a core (a point, a segment or a box) and a radius about it: a sphere
//! is a point and its radius, a capsule a segment and its radius, a box a box and
//! none. Two shapes touch when the distance between their cores is at most the sum
//! of their radii, so every test between shapes is a test between cores.

use crate::wide::{clamp, Few, W};
use crate::{has, Seed};

/// A shape's core, placed in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Core {
    Point(W),
    /// From one end to the other.
    Segment(W, W),
    /// A centre, three axes at right angles of length one, and the half extents
    /// along them.
    Box {
        c: W,
        axes: [W; 3],
        half: W,
    },
    /// Three corners, not in a line, and the tests of a triangle: the source
    /// that makes triangles supplies them ([`Triangles`]), so a page with none
    /// links no test of one.
    Triangle([W; 3], Facet),
}

/// The nearest points of two cores, the first's then the second's, and the
/// distance between them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Near {
    pub a: W,
    pub b: W,
    pub d: f64,
}

impl Near {
    fn of(a: W, b: W) -> Near {
        Near {
            a,
            b,
            d: (a - b).length(),
        }
    }

    fn swapped(self) -> Near {
        Near {
            a: self.b,
            b: self.a,
            d: self.d,
        }
    }
}

impl Core {
    /// The core moved by `v`.
    pub fn shifted(&self, v: W) -> Core {
        match *self {
            Core::Point(p) => Core::Point(p + v),
            Core::Segment(p, q) => Core::Segment(p + v, q + v),
            Core::Box { c, axes, half } => Core::Box {
                c: c + v,
                axes,
                half,
            },
            Core::Triangle(t, f) => Core::Triangle(f.0.shifted(&t, v), f),
        }
    }

    /// The core's centre, and the radius of a ball about it that holds it.
    pub fn reach(&self) -> (W, f64) {
        match *self {
            Core::Point(p) => (p, 0.0),
            Core::Segment(p, q) => ((p + q) * 0.5, (q - p).length() * 0.5),
            Core::Box { c, half, .. } => (c, half.length()),
            Core::Triangle(t, f) => f.0.reach(&t),
        }
    }

    /// The least and greatest corners of the box that holds the core.
    pub fn bounds(&self) -> (W, W) {
        match *self {
            Core::Point(p) => (p, p),
            Core::Segment(p, q) => (p.min(q), p.max(q)),
            Core::Box { c, axes, half } => {
                let reach =
                    axes[0].abs() * half.x + axes[1].abs() * half.y + axes[2].abs() * half.z;
                (c - reach, c + reach)
            }
            Core::Triangle(t, f) => f.0.bounds(&t),
        }
    }

    /// The directions of the core's edges: none for a point, its own for a
    /// segment, the three axes for a box.
    fn edges(&self) -> Few<W, 3> {
        let mut out = Few::new();
        match *self {
            Core::Point(_) => {}
            Core::Segment(p, q) => out.extend((q - p).unit()),
            Core::Box { axes, .. } => out.extend(axes),
            Core::Triangle(t, f) => f.0.edges(&t, &mut out),
        }
        out
    }

    /// The least and greatest of the core's points along a unit axis.
    fn span(&self, n: W) -> (f64, f64) {
        match *self {
            Core::Point(p) => (p.dot(n), p.dot(n)),
            Core::Segment(p, q) => {
                let (x, y) = (p.dot(n), q.dot(n));
                (x.min(y), x.max(y))
            }
            Core::Box { c, axes, half } => {
                let r = half.x * axes[0].dot(n).abs()
                    + half.y * axes[1].dot(n).abs()
                    + half.z * axes[2].dot(n).abs();
                let m = c.dot(n);
                (m - r, m + r)
            }
            Core::Triangle(t, f) => f.0.span(&t, n),
        }
    }
}

/// The nearest points of two cores, under the seeds of the shapes they are of.
pub(crate) fn near(a: &Core, b: &Core, seeds: u32) -> Near {
    match (*a, *b) {
        (Core::Point(p), Core::Point(q)) => Near::of(p, q),
        (Core::Point(p), Core::Segment(s, e)) => Near::of(p, on_segment(p, s, e)),
        (Core::Segment(..), Core::Point(_)) => near(b, a, seeds).swapped(),
        (Core::Segment(p, q), Core::Segment(s, e)) => {
            segments(p, q, s, e, has(seeds, Seed::LineDeterminant))
        }
        (Core::Point(p), Core::Box { c, axes, half }) => Near::of(p, on_box(p, c, &axes, half)),
        (Core::Box { .. }, Core::Point(_)) => near(b, a, seeds).swapped(),
        (Core::Segment(p, q), Core::Box { c, axes, half }) => segment_box(p, q, c, &axes, half),
        (Core::Box { .. }, Core::Segment(..)) => near(b, a, seeds).swapped(),
        (Core::Box { .. }, Core::Box { .. }) => boxes(a, b),
        (_, Core::Triangle(t, f)) => f.0.near(a, &t),
        (Core::Triangle(t, f), _) => f.0.near(b, &t).swapped(),
    }
}

/// The tests of a triangle core, reached through the core alone. Every one
/// gives the same answers for the same corners, so triangles compare by their
/// corners alone.
#[derive(Clone, Copy)]
pub(crate) struct Facet(pub &'static dyn Facets);

impl PartialEq for Facet {
    fn eq(&self, _: &Facet) -> bool {
        true
    }
}

impl std::fmt::Debug for Facet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Facet")
    }
}

/// The tests of a triangle, which [`Core`]'s arms for one call: a trait, so
/// that only a page that makes a triangle ([`Triangles`]) links them.
pub(crate) trait Facets {
    fn shifted(&self, t: &[W; 3], v: W) -> [W; 3];
    fn reach(&self, t: &[W; 3]) -> (W, f64);
    fn bounds(&self, t: &[W; 3]) -> (W, W);
    fn edges(&self, t: &[W; 3], out: &mut Few<W, 3>);
    fn span(&self, t: &[W; 3], n: W) -> (f64, f64);
    fn normal(&self, t: &[W; 3]) -> Option<W>;
    fn near(&self, a: &Core, t: &[W; 3]) -> Near;
}

/// A triangle's tests.
pub(crate) struct Triangles;

impl Facets for Triangles {
    fn shifted(&self, [a, b, c]: &[W; 3], v: W) -> [W; 3] {
        [*a + v, *b + v, *c + v]
    }

    fn reach(&self, &[a, b, c]: &[W; 3]) -> (W, f64) {
        let m = (a + b + c) * (1.0 / 3.0);
        let r = (a - m).length().max((b - m).length()).max((c - m).length());
        (m, r)
    }

    fn bounds(&self, &[a, b, c]: &[W; 3]) -> (W, W) {
        (a.min(b).min(c), a.max(b).max(c))
    }

    fn edges(&self, &[a, b, c]: &[W; 3], out: &mut Few<W, 3>) {
        out.extend([b - a, c - b, a - c].into_iter().flat_map(W::unit))
    }

    fn span(&self, &[a, b, c]: &[W; 3], n: W) -> (f64, f64) {
        let (x, y, z) = (a.dot(n), b.dot(n), c.dot(n));
        (x.min(y).min(z), x.max(y).max(z))
    }

    fn normal(&self, t: &[W; 3]) -> Option<W> {
        (t[1] - t[0]).cross(t[2] - t[0]).unit()
    }

    /// The nearest points of a point, a segment or a box and a triangle.
    fn near(&self, a: &Core, t: &[W; 3]) -> Near {
        let t = *t;
        match *a {
            Core::Point(p) => Near::of(p, on_triangle(p, t)),
            Core::Segment(p, q) => segment_triangle(p, q, t),
            Core::Box { c, axes, half } => {
                let edges = box_edges(c, &axes, half).map(|(s, e)| segment_triangle(s, e, t));
                let sides =
                    [0, 1, 2].map(|i| segment_box(t[i], t[(i + 1) % 3], c, &axes, half).swapped());
                nearest(edges.into_iter().chain(sides))
            }
            Core::Triangle(..) => crate::refusal::triangles(),
        }
    }
}

/// The nearest of several pairs of points.
fn nearest(pairs: impl Iterator<Item = Near>) -> Near {
    pairs
        .reduce(|a, b| if b.d < a.d { b } else { a })
        .expect("a pair")
}

/// The point of a triangle nearest `p`, by which of its corners, sides or face
/// `p` lies beyond.
fn on_triangle(p: W, [a, b, c]: [W; 3]) -> W {
    let (ab, ac) = (b - a, c - a);
    let (d1, d2) = (ab.dot(p - a), ac.dot(p - a));
    let (d3, d4) = (ab.dot(p - b), ac.dot(p - b));
    let (d5, d6) = (ab.dot(p - c), ac.dot(p - c));
    let (va, vb, vc) = (d3 * d6 - d5 * d4, d5 * d2 - d1 * d6, d1 * d4 - d3 * d2);
    if d1 <= 0.0 && d2 <= 0.0 {
        a
    } else if d3 >= 0.0 && d4 <= d3 {
        b
    } else if d6 >= 0.0 && d5 <= d6 {
        c
    } else if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        a + ab * (d1 / (d1 - d3))
    } else if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        a + ac * (d2 / (d2 - d6))
    } else if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)))
    } else {
        let s = 1.0 / (va + vb + vc);
        a + ab * (vb * s) + ac * (vc * s)
    }
}

/// The nearest points of a segment and a triangle: where the segment crosses
/// the triangle's face, or of its ends against the triangle and the triangle's
/// sides against it, whichever is nearest.
fn segment_triangle(p: W, q: W, t: [W; 3]) -> Near {
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    let (dp, dq) = ((p - t[0]).dot(n), (q - t[0]).dot(n));
    if dp * dq <= 0.0 && dp != dq {
        let x = p + (q - p) * (dp / (dp - dq));
        let inside = (0..3).all(|i| (t[(i + 1) % 3] - t[i]).cross(x - t[i]).dot(n) >= 0.0);
        if inside {
            return Near::of(x, x);
        }
    }
    let ends = [p, q].map(|e| Near::of(e, on_triangle(e, t)));
    let sides = [0, 1, 2].map(|i| {
        near(
            &Core::Segment(p, q),
            &Core::Segment(t[i], t[(i + 1) % 3]),
            0,
        )
    });
    nearest(ends.into_iter().chain(sides))
}

/// The point of a segment nearest `p`.
fn on_segment(p: W, s: W, e: W) -> W {
    let d = e - s;
    let dd = d.dot(d);
    if dd == 0.0 {
        return s;
    }
    let u = clamp((p - s).dot(d) / dd, 0.0, 1.0);
    s + d * u
}

/// The point of a box nearest `p`: `p` itself, exactly, when it is inside, so a
/// point inside is at distance zero and not at a rounding's.
fn on_box(p: W, c: W, axes: &[W; 3], half: W) -> W {
    let r = p - c;
    let local = [r.dot(axes[0]), r.dot(axes[1]), r.dot(axes[2])];
    if local[0].abs() <= half.x && local[1].abs() <= half.y && local[2].abs() <= half.z {
        return p;
    }
    c + axes[0] * clamp(local[0], -half.x, half.x)
        + axes[1] * clamp(local[1], -half.y, half.y)
        + axes[2] * clamp(local[2], -half.z, half.z)
}

/// The nearest points of two segments: each end against the other segment, and
/// the two lines' nearest pair where it lies on both segments, whichever is
/// nearest. The squared distance is convex over the pairs of points, so its
/// least is the lines' pair inside both or lies at an end of one. The lines'
/// pair is found from the cross product of the directions, whose squared length
/// stays above zero for lines that are not parallel however near they come, so
/// segments that cross at the smallest angle are found where they cross.
///
/// Under its seed the lines' pair is found from the determinant `a e - b^2` of
/// the directions' dot products, which rounds to zero as they near parallel.
fn segments(p: W, q: W, s: W, e: W, determinant: bool) -> Near {
    let (d1, d2) = (q - p, e - s);
    let mut best = Near::of(p, on_segment(p, s, e));
    let mut take = |n: Near| {
        if n.d < best.d {
            best = n;
        }
    };
    take(Near::of(q, on_segment(q, s, e)));
    take(Near::of(on_segment(s, p, q), s));
    take(Near::of(on_segment(e, p, q), e));
    #[cfg(debug_assertions)]
    if determinant {
        let r = p - s;
        let (a, b, c) = (d1.dot(d1), d1.dot(d2), d1.dot(r));
        let (ee, f) = (d2.dot(d2), d2.dot(r));
        let denom = a * ee - b * b;
        if a > 0.0 && ee > 0.0 && denom > 0.0 {
            let u = clamp((b * f - c * ee) / denom, 0.0, 1.0);
            let v = clamp((b * u + f) / ee, 0.0, 1.0);
            let u = clamp((b * v - c) / a, 0.0, 1.0);
            take(Near::of(p + d1 * u, s + d2 * v));
        }
        return best;
    }
    #[cfg(not(debug_assertions))]
    let _ = determinant;
    let n = d1.cross(d2);
    let nn = n.dot(n);
    if nn > 0.0 {
        let r = s - p;
        let (u, v) = (r.cross(d2).dot(n) / nn, r.cross(d1).dot(n) / nn);
        if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
            take(Near::of(p + d1 * u, s + d2 * v));
        }
    }
    best
}

/// The nearest points of a segment and a box. Along the segment the squared
/// distance to the box is a convex quadratic between the places it crosses a
/// face's plane; each piece's least value is found in closed form.
fn segment_box(p: W, q: W, c: W, axes: &[W; 3], half: W) -> Near {
    let local = |x: W| W::new(x.dot(axes[0]), x.dot(axes[1]), x.dot(axes[2]));
    let (lp, ld) = (local(p - c), local(q - p));
    let mut ts: Few<f64, 8> = Few::new();
    ts.extend([0.0, 1.0]);
    for i in 0..3 {
        let (x, d, h) = (lp.at(i), ld.at(i), half.at(i));
        if d != 0.0 {
            for bound in [-h, h] {
                let t = (bound - x) / d;
                if t > 0.0 && t < 1.0 {
                    ts.push(t);
                }
            }
        }
    }
    let s = ts.as_mut_slice();
    for i in 1..s.len() {
        let v = s[i];
        let mut j = i;
        while j > 0 && s[j - 1].total_cmp(&v).is_gt() {
            s[j] = s[j - 1];
            j -= 1;
        }
        s[j] = v;
    }
    let at = |t: f64| {
        let x = p + (q - p) * t;
        Near::of(x, on_box(x, c, axes, half))
    };
    let mut best = at(0.0);
    for pair in ts.as_slice().windows(2) {
        let (t0, t1) = (pair[0], pair[1]);
        let mid = (t0 + t1) * 0.5;
        let (mut qa, mut qb) = (0.0, 0.0);
        for i in 0..3 {
            let (x, d, h) = (lp.at(i), ld.at(i), half.at(i));
            let m = x + d * mid;
            let k = if m > h {
                x - h
            } else if m < -h {
                x + h
            } else {
                continue;
            };
            qa += d * d;
            qb += 2.0 * k * d;
        }
        // A piece with no square term is constant: inside the box on every axis
        // or level with it, and its middle is a point of it away from rounding.
        let star = match qa > 0.0 {
            true => clamp(-qb / (2.0 * qa), t0, t1),
            false => mid,
        };
        for t in [star, t1] {
            let n = at(t);
            if n.d < best.d {
                best = n;
            }
        }
    }
    best
}

/// The twelve edges of a box, as segments.
fn box_edges(c: W, axes: &[W; 3], half: W) -> [(W, W); 12] {
    let mut out = [(W::ZERO, W::ZERO); 12];
    for i in 0..3 {
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        let along = axes[i] * half.at(i);
        for (n, (sj, sk)) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)]
            .into_iter()
            .enumerate()
        {
            let m = c + axes[j] * (half.at(j) * sj) + axes[k] * (half.at(k) * sk);
            out[i * 4 + n] = (m - along, m + along);
        }
    }
    out
}

/// The nearest points of two boxes: of each edge of either against the other
/// box. The nearest pair of two boxes has a point on an edge of one of them, or
/// lies between parallel faces, where a pair with a point on an edge is as near.
fn boxes(a: &Core, b: &Core) -> Near {
    let (
        Core::Box { c, axes, half },
        Core::Box {
            c: d,
            axes: bx,
            half: bh,
        },
    ) = (*a, *b)
    else {
        unreachable!("two boxes")
    };
    let mut best: Option<Near> = None;
    let mut take = |n: Near| {
        if best.is_none_or(|b| n.d < b.d) {
            best = Some(n);
        }
    };
    for (s, e) in box_edges(c, &axes, half) {
        take(segment_box(s, e, d, &bx, bh));
    }
    for (s, e) in box_edges(d, &bx, bh) {
        take(segment_box(s, e, c, &axes, half).swapped());
    }
    best.expect("twelve edges")
}

/// How far the first core must move to leave the second, the shortest way, and
/// the unit direction it moves in: the least push among the axes that separate a
/// point, a segment and a box (each core's face normals and the products of its
/// edges' directions with the other's). A push below zero is a gap along that
/// direction. Where no axis separates them (two points, or a point and a
/// segment, or segments that cross) the push is zero across them. Under its
/// seed the products of the edges' directions are left out.
pub(crate) fn depth(a: &Core, b: &Core, seeds: u32) -> (f64, W) {
    let (ea, eb) = (a.edges(), b.edges());
    let (ea, eb) = (ea.as_slice(), eb.as_slice());
    let mut axes: Few<W, 15> = Few::new();
    for (core, edges) in [(a, ea), (b, eb)] {
        match core {
            Core::Box { .. } => axes.extend(edges.iter().copied()),
            Core::Triangle(t, f) => axes.extend(f.0.normal(t)),
            _ => {}
        }
    }
    for x in ea.iter().filter(|_| !has(seeds, Seed::FaceAxesOnly)) {
        for y in eb {
            axes.extend(x.cross(*y).unit());
        }
    }
    if axes.as_slice().is_empty() {
        axes.push(ea.first().or(eb.first()).map_or(W::Y, |d| d.across()));
    }
    let (ca, cb) = (a.reach().0, b.reach().0);
    let mut best: Option<(f64, W)> = None;
    for &n in axes.as_slice() {
        let ((alo, ahi), (blo, bhi)) = (a.span(n), b.span(n));
        let (up, down) = (bhi - alo, ahi - blo);
        let step = match up.total_cmp(&down) {
            std::cmp::Ordering::Less => (up, n),
            std::cmp::Ordering::Greater => (down, -n),
            std::cmp::Ordering::Equal if (ca - cb).dot(n) >= 0.0 => (up, n),
            std::cmp::Ordering::Equal => (down, -n),
        };
        if best.is_none_or(|b| step.0 < b.0) {
            best = Some(step);
        }
    }
    best.expect("an axis")
}

#[cfg(test)]
#[path = "../tests/unit/triangles.rs"]
mod triangles_tests;
