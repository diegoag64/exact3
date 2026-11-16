//! A record's geometry as a browser reports it (`getBBox`, `getTotalLength`,
//! `getPointAtLength`, `getCTM`), for the comparison with Chrome.

use serde::Serialize;

use crate::record::{Align, Record, Seg};

/// The measures of one shape.
#[derive(Debug, Clone, Serialize)]
pub struct Measure {
    /// x, y, width, height in the shape's user units.
    pub bbox: [f64; 4],
    pub length: f64,
    /// Points at 16 stations: length × k / 15 for k in 0..16.
    pub points: Vec<[f64; 2]>,
    /// From the shape's user units to the svg's box: `[a, b, c, d, e, f]`.
    pub ctm: [f64; 6],
    /// The outline flattened to polylines, 64 chords a cubic, for a
    /// point-to-outline distance.
    pub outline: Vec<[f64; 4]>,
}

type P = (f64, f64);

/// The pieces of a path as cubics (lines degree-elevated), each with its subpath start.
fn cubics(segs: &[Seg]) -> Vec<[P; 4]> {
    let (mut cur, mut start) = ((0.0, 0.0), (0.0, 0.0));
    let mut out = vec![];
    let line = |a: P, b: P| [a, lerp(a, b, 1.0 / 3.0), lerp(a, b, 2.0 / 3.0), b];
    for s in segs {
        match *s {
            Seg::Move(x, y) => {
                cur = (x as f64, y as f64);
                start = cur;
            }
            Seg::Line(x, y) => {
                let p = (x as f64, y as f64);
                out.push(line(cur, p));
                cur = p;
            }
            Seg::Cubic(a, b, c, d, e, f) => {
                let p = (e as f64, f as f64);
                out.push([cur, (a as f64, b as f64), (c as f64, d as f64), p]);
                cur = p;
            }
            Seg::Close => {
                if cur != start {
                    out.push(line(cur, start));
                }
                cur = start;
            }
        }
    }
    out
}

fn lerp(a: P, b: P, t: f64) -> P {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn at(c: &[P; 4], t: f64) -> P {
    let u = 1.0 - t;
    let (a, b, cc, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    (
        a * c[0].0 + b * c[1].0 + cc * c[2].0 + d * c[3].0,
        a * c[0].1 + b * c[1].1 + cc * c[2].1 + d * c[3].1,
    )
}

/// Tight bounds: endpoints and the roots of each cubic's derivative. A
/// move with no drawing segment after it counts as a point, as Chrome's
/// bounds of a path include every move.
fn bbox(segs: &[Seg]) -> [f64; 4] {
    let mut pts: Vec<P> = segs
        .iter()
        .filter_map(|s| match *s {
            Seg::Move(x, y) => Some((x as f64, y as f64)),
            _ => None,
        })
        .collect();
    for c in cubics(segs) {
        pts.push(c[0]);
        pts.push(c[3]);
        for axis in 0..2 {
            let v = |p: P| if axis == 0 { p.0 } else { p.1 };
            let (p0, p1, p2, p3) = (v(c[0]), v(c[1]), v(c[2]), v(c[3]));
            let a = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
            let b = 2.0 * (p0 - 2.0 * p1 + p2);
            let cc = p1 - p0;
            let mut roots = vec![];
            if a.abs() < 1e-12 {
                if b.abs() > 1e-12 {
                    roots.push(-cc / b);
                }
            } else {
                let disc = b * b - 4.0 * a * cc;
                if disc >= 0.0 {
                    roots.push((-b + disc.sqrt()) / (2.0 * a));
                    roots.push((-b - disc.sqrt()) / (2.0 * a));
                }
            }
            for t in roots.into_iter().filter(|t| *t > 0.0 && *t < 1.0) {
                pts.push(at(&c, t));
            }
        }
    }
    if pts.is_empty() {
        return [0.0; 4];
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for (x, y) in pts {
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    [x0, y0, x1 - x0, y1 - y0]
}

/// Each cubic flattened finely enough that length error is below 1e-6 of a unit.
fn flatten(c: &[P; 4]) -> Vec<P> {
    let n = 256;
    (0..=n).map(|i| at(c, i as f64 / n as f64)).collect()
}

/// Total length and the points at 16 even stations, along drawn segments only.
fn walk(segs: &[Seg]) -> (f64, Vec<[f64; 2]>) {
    let polys: Vec<Vec<P>> = cubics(segs).iter().map(flatten).collect();
    let total: f64 = polys.iter().flat_map(|p| p.windows(2)).map(|w| dist(w[0], w[1])).sum();
    let first = polys.first().map(|p| p[0]).or_else(|| match segs.first() {
        Some(Seg::Move(x, y)) => Some((*x as f64, *y as f64)),
        _ => None,
    });
    let mut points = vec![];
    for k in 0..16 {
        let mut want = total * k as f64 / 15.0;
        let mut found = first.unwrap_or((0.0, 0.0));
        'outer: for p in &polys {
            for w in p.windows(2) {
                let d = dist(w[0], w[1]);
                if want <= d && d > 0.0 {
                    found = lerp(w[0], w[1], want / d);
                    break 'outer;
                }
                want -= d;
                found = w[1];
            }
        }
        points.push([found.0, found.1]);
    }
    (total, points)
}

fn dist(a: P, b: P) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn mul(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

/// The viewBox transform into a `w` × `h` box (SVG 2 §8.2).
pub fn view_box(r: &Record, w: f64, h: f64) -> [f64; 6] {
    let Some([vx, vy, vw, vh]) = r.view_box.map(|v| v.map(|x| x as f64)) else {
        return [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    };
    let (mut sx, mut sy) = (w / vw, h / vh);
    let (ax, ay) = match r.align {
        Align::None => (0, 0),
        Align::Fit(x, y) => {
            let s = if r.slice { sx.max(sy) } else { sx.min(sy) };
            (sx, sy) = (s, s);
            (x, y)
        }
    };
    let tx = -vx * sx + (w - vw * sx) * ax as f64 / 2.0;
    let ty = -vy * sy + (h - vh * sy) * ay as f64 / 2.0;
    [sx, 0.0, 0.0, sy, tx, ty]
}

/// Every shape's measures, in record order (groups have none).
pub fn measure(r: &Record, w: f64, h: f64) -> Vec<Option<Measure>> {
    let mut ctms: Vec<[f64; 6]> = vec![];
    let root = view_box(r, w, h);
    r.nodes
        .iter()
        .map(|n| {
            let parent = n.parent.map(|p| ctms[p as usize]).unwrap_or(root);
            let own = n.transform.map(|t| t.map(|x| x as f64)).unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            let ctm = mul(parent, own);
            ctms.push(ctm);
            let s = n.shape.as_ref()?;
            let segs = s.geometry.segments();
            let (length, points) = walk(&segs);
            let outline = cubics(&segs)
                .iter()
                .flat_map(|c| {
                    let pts: Vec<P> = (0..=64).map(|i| at(c, i as f64 / 64.0)).collect();
                    pts.windows(2).map(|w| [w[0].0, w[0].1, w[1].0, w[1].1]).collect::<Vec<_>>()
                })
                .collect();
            Some(Measure { bbox: bbox(&segs), length, points, ctm, outline })
        })
        .collect()
}
