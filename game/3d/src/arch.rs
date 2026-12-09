//! Beveled, architectural, terrain, and organic foliage [`Shape`] builders.
//!
//! Every builder produces finite unit normals and counter-clockwise outward
//! triangle winding so shapes validate directly in [`crate::Solids::shape`].

use crate::shapes::{Shape, Vertex};
use exact_game_core::math::{floor, sin_cos, sqrt, Lerp, Vec3};
use std::collections::BTreeMap;
use std::f32::consts::PI;

const MAX_ORGANIC_SIZE: f32 = 1e4;

fn check_positive(what: &str, values: &[f32]) {
    assert!(
        values.iter().all(|v| v.is_finite() && *v > 0.0),
        "{what}: one is not positive and finite; give positive, finite sizes"
    );
}

fn check_bounded_positive(what: &str, values: &[f32]) {
    assert!(
        values
            .iter()
            .all(|v| v.is_finite() && *v > 0.0 && *v <= MAX_ORGANIC_SIZE),
        "{what}: every dimension must be finite and in (0, {MAX_ORGANIC_SIZE}]"
    );
}

fn check_segments(what: &str, segments: u32, min: u32, max: u32) {
    assert!(
        (min..=max).contains(&segments),
        "{what} must have between {min} and {max} segments"
    );
}

/// Pushes a flat-normal triangle whose CCW winding is guaranteed to agree with `normal`.
fn push_tri(shape: &mut Shape, a: Vec3, b: Vec3, c: Vec3, normal: Vec3) {
    let n = normal.normalize_or_zero();
    let base = shape.vertices.len() as u32;
    let flip = (b - a).cross(c - a).dot(n) < 0.0;
    let pts = if flip { [a, c, b] } else { [a, b, c] };
    for p in pts {
        shape.vertices.push(Vertex::new(p, n));
    }
    shape.indices.extend([base, base + 1, base + 2]);
}

/// Pushes a flat-normal quad (`p0..p3` in perimeter order) oriented to `normal`.
fn push_quad(shape: &mut Shape, p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, normal: Vec3) {
    let n = normal.normalize_or_zero();
    let base = shape.vertices.len() as u32;
    let flip = (p1 - p0).cross(p2 - p0).dot(n) < 0.0;
    for p in [p0, p1, p2, p3] {
        shape.vertices.push(Vertex::new(p, n));
    }
    if flip {
        shape
            .indices
            .extend([base, base + 2, base + 1, base, base + 3, base + 2]);
    } else {
        shape
            .indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

fn ring_dir(s: u32, segments: u32) -> (f32, f32) {
    let angle = 2.0 * PI * (s % segments) as f32 / segments as f32;
    sin_cos(angle)
}

fn signed_area_xz(points: &[[f32; 2]]) -> f32 {
    let mut area = 0.0f32;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        area += a[0] * b[1] - b[0] * a[1];
    }
    area * 0.5
}

fn cross2(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn point_in_tri(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> bool {
    let c1 = cross2(a, b, p);
    let c2 = cross2(b, c, p);
    let c3 = cross2(c, a, p);
    c1 >= -1e-6 && c2 >= -1e-6 && c3 >= -1e-6
}

fn hash_u32(mut x: u32) -> u32 {
    x = x.wrapping_add(0x9e37_79b9);
    x = (x ^ (x >> 16)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    x ^ (x >> 16)
}

/// Deterministic integer-hashed 3D lattice value in `[-1.0, 1.0]`.
fn hash3(ix: i32, iy: i32, iz: i32, seed: u32) -> f32 {
    let h = hash_u32(
        seed ^ (ix as u32).wrapping_mul(0x27d4_eb2d)
            ^ (iy as u32).wrapping_mul(0x1656_67b1)
            ^ (iz as u32).wrapping_mul(0x9e37_79b1),
    );
    ((h >> 8) as f32 / 16_777_215.0) * 2.0 - 1.0
}

/// Smooth trilinear value noise in `[-1.0, 1.0]` using `exact_game_core::math::floor`.
fn noise3(p: Vec3, seed: u32) -> f32 {
    let fx = floor(p.x);
    let fy = floor(p.y);
    let fz = floor(p.z);
    let (ix, iy, iz) = (fx as i32, fy as i32, fz as i32);
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty, tz) = (smooth(p.x - fx), smooth(p.y - fy), smooth(p.z - fz));
    let c000 = hash3(ix, iy, iz, seed);
    let c100 = hash3(ix + 1, iy, iz, seed);
    let c010 = hash3(ix, iy + 1, iz, seed);
    let c110 = hash3(ix + 1, iy + 1, iz, seed);
    let c001 = hash3(ix, iy, iz + 1, seed);
    let c101 = hash3(ix + 1, iy, iz + 1, seed);
    let c011 = hash3(ix, iy + 1, iz + 1, seed);
    let c111 = hash3(ix + 1, iy + 1, iz + 1, seed);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = mix(c000, c100, tx);
    let x10 = mix(c010, c110, tx);
    let x01 = mix(c001, c101, tx);
    let x11 = mix(c011, c111, tx);
    mix(mix(x00, x10, ty), mix(x01, x11, ty), tz).clamp(-1.0, 1.0)
}

/// Welded outward-CCW unit icosphere subdivided `detail` times (`1..=3`).
fn icosphere(detail: u32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let phi = (1.0 + sqrt(5.0)) * 0.5;
    let raw = [
        Vec3::new(-1.0, phi, 0.0),
        Vec3::new(1.0, phi, 0.0),
        Vec3::new(-1.0, -phi, 0.0),
        Vec3::new(1.0, -phi, 0.0),
        Vec3::new(0.0, -1.0, phi),
        Vec3::new(0.0, 1.0, phi),
        Vec3::new(0.0, -1.0, -phi),
        Vec3::new(0.0, 1.0, -phi),
        Vec3::new(phi, 0.0, -1.0),
        Vec3::new(phi, 0.0, 1.0),
        Vec3::new(-phi, 0.0, -1.0),
        Vec3::new(-phi, 0.0, 1.0),
    ];
    let mut dirs: Vec<Vec3> = raw.into_iter().map(|v| v.normalize_or_zero()).collect();
    let mut tris: Vec<[u32; 3]> = [
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ]
    .into_iter()
    .map(|[a, b, c]| {
        let (pa, pb, pc) = (dirs[a as usize], dirs[b as usize], dirs[c as usize]);
        if (pb - pa).cross(pc - pa).dot(pa + pb + pc) < 0.0 {
            [a, c, b]
        } else {
            [a, b, c]
        }
    })
    .collect();

    for _ in 0..detail {
        let mut midpoints: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        let mut next = Vec::with_capacity(tris.len() * 4);
        let mut mid = |a: u32, b: u32| -> u32 {
            let key = (a.min(b), a.max(b));
            if let Some(&idx) = midpoints.get(&key) {
                return idx;
            }
            let idx = dirs.len() as u32;
            dirs.push((dirs[a as usize] + dirs[b as usize]).normalize_or_zero());
            midpoints.insert(key, idx);
            idx
        };
        for [a, b, c] in tris {
            let ab = mid(a, b);
            let bc = mid(b, c);
            let ca = mid(c, a);
            next.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        tris = next;
    }
    (dirs, tris)
}

/// Area-weighted smooth outward unit normals for a closed welded triangle mesh.
fn smooth_normals(positions: &[Vec3], dirs: &[Vec3], tris: &[[u32; 3]]) -> Vec<Vec3> {
    let mut acc = vec![Vec3::ZERO; positions.len()];
    for &[a, b, c] in tris {
        let (pa, pb, pc) = (
            positions[a as usize],
            positions[b as usize],
            positions[c as usize],
        );
        let face = (pb - pa).cross(pc - pa);
        acc[a as usize] += face;
        acc[b as usize] += face;
        acc[c as usize] += face;
    }
    acc.into_iter()
        .zip(dirs.iter().copied())
        .map(|(n, fallback)| {
            if n.length_squared() > 1e-12 {
                n.normalize_or_zero()
            } else {
                fallback
            }
        })
        .collect()
}

/// Minimal-rotation parallel transport of `w` from unit tangent `from` to unit `to`.
fn transport_vec(w: Vec3, from: Vec3, to: Vec3) -> Vec3 {
    let c = from.dot(to);
    let v = from.cross(to);
    let vxw = v.cross(w);
    w + vxw + v.cross(vxw) * (1.0 / (1.0 + c))
}

/// Pushes a flat-normal quad only when it has non-degenerate area, deriving its
/// normal from the quad diagonal cross product oriented toward `hint`.
fn push_oriented_quad(shape: &mut Shape, p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, hint: Vec3) {
    let raw = (p2 - p0).cross(p3 - p1);
    let n = if raw.length_squared() > 1e-10 {
        let unit = raw.normalize_or_zero();
        if unit.dot(hint) < 0.0 {
            -unit
        } else {
            unit
        }
    } else if hint.length_squared() > 1e-10 {
        hint.normalize_or_zero()
    } else {
        return;
    };
    if (p1 - p0).cross(p2 - p0).length_squared() > 1e-12
        || (p2 - p0).cross(p3 - p0).length_squared() > 1e-12
    {
        push_quad(shape, p0, p1, p2, p3, n);
    }
}

/// Pushes a flat-normal triangle only when it has non-degenerate area.
fn push_oriented_tri(shape: &mut Shape, a: Vec3, b: Vec3, c: Vec3, hint: Vec3) {
    let raw = (b - a).cross(c - a);
    if raw.length_squared() <= 1e-12 {
        return;
    }
    let unit = raw.normalize_or_zero();
    let n = if unit.dot(hint) < 0.0 { -unit } else { unit };
    push_tri(shape, a, b, c, n);
}

#[derive(Clone, Copy)]
struct RibbonRing {
    lt: Vec3,
    rt: Vec3,
    rb: Vec3,
    lb: Vec3,
}

impl RibbonRing {
    fn from_frame(center: Vec3, right_off: Vec3, up_off: Vec3) -> Self {
        Self {
            lt: center - right_off + up_off,
            rt: center + right_off + up_off,
            rb: center + right_off - up_off,
            lb: center - right_off - up_off,
        }
    }
}

/// Ear-clipping triangulation of a simple CCW 2D polygon into vertex index triples.
fn triangulate_ccw(pts: &[[f32; 2]]) -> Vec<[usize; 3]> {
    let mut rem: Vec<usize> = (0..pts.len()).collect();
    let mut tris = Vec::with_capacity(pts.len().saturating_sub(2));
    let mut guard = pts.len() * pts.len() + 4;
    let mut i = 0usize;
    while rem.len() > 3 && guard > 0 {
        guard -= 1;
        let len = rem.len();
        let prev = rem[(i + len - 1) % len];
        let curr = rem[i % len];
        let next = rem[(i + 1) % len];
        let (a, b, c) = (pts[prev], pts[curr], pts[next]);
        if cross2(a, b, c) > 1e-6 {
            let contains_other = rem
                .iter()
                .copied()
                .filter(|&k| k != prev && k != curr && k != next)
                .any(|k| point_in_tri(pts[k], a, b, c));
            if !contains_other {
                tris.push([prev, curr, next]);
                rem.remove(i % len);
                continue;
            }
        }
        i = (i + 1) % len;
    }
    if rem.len() == 3 {
        tris.push([rem[0], rem[1], rem[2]]);
    }
    tris
}

impl Shape {
    /// A closed box with chamfered edges and corners that catch specular highlights.
    ///
    /// # Panics
    /// When `half` or `bevel` is not positive and finite, or `bevel` is not strictly
    /// less than every half extent.
    pub fn beveled_cuboid(half: Vec3, bevel: f32) -> Shape {
        check_positive(
            "a beveled cuboid's extents",
            &[half.x, half.y, half.z, bevel],
        );
        assert!(
            bevel < half.x && bevel < half.y && bevel < half.z,
            "bevel {bevel} must be smaller than every half extent {half:?}"
        );
        let inner = Vec3::new(half.x - bevel, half.y - bevel, half.z - bevel);
        let mut shape = Shape {
            vertices: Vec::with_capacity(96),
            indices: Vec::with_capacity(132),
        };
        let axes = [Vec3::X, Vec3::Y, Vec3::Z];
        let ext = [half.x, half.y, half.z];
        let inn = [inner.x, inner.y, inner.z];

        // 6 inset flat faces.
        for a in 0..3 {
            let (u, v) = ((a + 1) % 3, (a + 2) % 3);
            let du = axes[u] * inn[u];
            let dv = axes[v] * inn[v];
            for s in [-1.0f32, 1.0] {
                let n = axes[a] * s;
                let c = axes[a] * (ext[a] * s);
                push_quad(
                    &mut shape,
                    c - du - dv,
                    c + du - dv,
                    c + du + dv,
                    c - du + dv,
                    n,
                );
            }
        }

        // 12 chamfered edge bevel quads.
        for (a, b, c) in [(0, 1, 2), (1, 2, 0), (2, 0, 1)] {
            let dc = axes[c] * inn[c];
            for sa in [-1.0f32, 1.0] {
                for sb in [-1.0f32, 1.0] {
                    let n = (axes[a] * sa + axes[b] * sb).normalize_or_zero();
                    let on_a = axes[a] * (ext[a] * sa) + axes[b] * (inn[b] * sb);
                    let on_b = axes[a] * (inn[a] * sa) + axes[b] * (ext[b] * sb);
                    push_quad(&mut shape, on_a - dc, on_b - dc, on_b + dc, on_a + dc, n);
                }
            }
        }

        // 8 chamfered corner triangles.
        for sx in [-1.0f32, 1.0] {
            for sy in [-1.0f32, 1.0] {
                for sz in [-1.0f32, 1.0] {
                    let n = Vec3::new(sx, sy, sz).normalize_or_zero();
                    let px = Vec3::new(sx * half.x, sy * inner.y, sz * inner.z);
                    let py = Vec3::new(sx * inner.x, sy * half.y, sz * inner.z);
                    let pz = Vec3::new(sx * inner.x, sy * inner.y, sz * half.z);
                    push_tri(&mut shape, px, py, pz, n);
                }
            }
        }
        shape
    }

    /// A closed triangular ramp / buttress wedge: full height at `-half.z`,
    /// sloping linearly down to `-half.y` at `+half.z`.
    ///
    /// # Panics
    /// When a half extent is not positive and finite.
    pub fn wedge(half: Vec3) -> Shape {
        check_positive("a wedge's half extents", &[half.x, half.y, half.z]);
        let (hx, hy, hz) = (half.x, half.y, half.z);
        let blb = Vec3::new(-hx, -hy, -hz);
        let brb = Vec3::new(hx, -hy, -hz);
        let flb = Vec3::new(-hx, -hy, hz);
        let frb = Vec3::new(hx, -hy, hz);
        let tlb = Vec3::new(-hx, hy, -hz);
        let trb = Vec3::new(hx, hy, -hz);
        let slope_n = Vec3::new(0.0, hz, hy).normalize_or_zero();

        let mut shape = Shape {
            vertices: Vec::with_capacity(18),
            indices: Vec::with_capacity(24),
        };
        push_quad(&mut shape, blb, brb, frb, flb, -Vec3::Y);
        push_quad(&mut shape, blb, tlb, trb, brb, -Vec3::Z);
        push_quad(&mut shape, tlb, flb, frb, trb, slope_n);
        push_tri(&mut shape, blb, flb, tlb, -Vec3::X);
        push_tri(&mut shape, brb, trb, frb, Vec3::X);
        shape
    }

    /// A pitched architectural gable roof sitting at `y = 0` with ridge at `y = height`,
    /// running along the Z axis, widened and lengthened by `overhang` (`>= 0.0`).
    ///
    /// # Panics
    /// When `half_width`, `height`, or `half_length` is not positive and finite,
    /// or `overhang` is negative or non-finite.
    pub fn gable_roof(half_width: f32, height: f32, half_length: f32, overhang: f32) -> Shape {
        check_positive(
            "a gable roof's dimensions",
            &[half_width, height, half_length],
        );
        assert!(
            overhang.is_finite() && overhang >= 0.0,
            "a gable roof's overhang must be finite and non-negative"
        );
        let w = half_width + overhang;
        let l = half_length + overhang;
        let lb = Vec3::new(-w, 0.0, -l);
        let rb = Vec3::new(w, 0.0, -l);
        let lf = Vec3::new(-w, 0.0, l);
        let rf = Vec3::new(w, 0.0, l);
        let top_b = Vec3::new(0.0, height, -l);
        let top_f = Vec3::new(0.0, height, l);
        let n_left = Vec3::new(-height, w, 0.0).normalize_or_zero();
        let n_right = Vec3::new(height, w, 0.0).normalize_or_zero();

        let mut shape = Shape {
            vertices: Vec::with_capacity(18),
            indices: Vec::with_capacity(24),
        };
        push_quad(&mut shape, lb, rb, rf, lf, -Vec3::Y);
        push_quad(&mut shape, lb, lf, top_f, top_b, n_left);
        push_quad(&mut shape, rb, top_b, top_f, rf, n_right);
        push_tri(&mut shape, lf, rf, top_f, Vec3::Z);
        push_tri(&mut shape, rb, lb, top_b, -Vec3::Z);
        shape
    }

    /// A semicircular architectural arch standing on `y = 0` spanning `span` between
    /// its inner piers, with inner crown at `height`, ring thickness `thickness`,
    /// and Z depth `depth`.
    ///
    /// # Panics
    /// When dimensions are invalid, `height < span * 0.5`, or `segments` is not in `4..=128`.
    pub fn arch(span: f32, height: f32, thickness: f32, depth: f32, segments: u32) -> Shape {
        check_positive("an arch's dimensions", &[span, height, thickness, depth]);
        check_segments("an arch", segments, 4, 128);
        let r_in = span * 0.5;
        assert!(
            height >= r_in,
            "an arch's height ({height}) must be at least half its span ({r_in})"
        );
        let r_out = r_in + thickness;
        let spring = height - r_in;
        let hz = depth * 0.5;
        let mut shape = Shape {
            vertices: Vec::new(),
            indices: Vec::new(),
        };

        // Optional vertical jamb piers from y = 0 up to the springline.
        if spring > 1e-4 {
            for (x0, x1) in [(-r_out, -r_in), (r_in, r_out)] {
                let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
                push_quad(
                    &mut shape,
                    p(x0, 0.0, hz),
                    p(x1, 0.0, hz),
                    p(x1, spring, hz),
                    p(x0, spring, hz),
                    Vec3::Z,
                );
                push_quad(
                    &mut shape,
                    p(x1, 0.0, -hz),
                    p(x0, 0.0, -hz),
                    p(x0, spring, -hz),
                    p(x1, spring, -hz),
                    -Vec3::Z,
                );
                push_quad(
                    &mut shape,
                    p(x0, 0.0, -hz),
                    p(x0, 0.0, hz),
                    p(x0, spring, hz),
                    p(x0, spring, -hz),
                    -Vec3::X,
                );
                push_quad(
                    &mut shape,
                    p(x1, 0.0, hz),
                    p(x1, 0.0, -hz),
                    p(x1, spring, -hz),
                    p(x1, spring, hz),
                    Vec3::X,
                );
                push_quad(
                    &mut shape,
                    p(x0, 0.0, -hz),
                    p(x1, 0.0, -hz),
                    p(x1, 0.0, hz),
                    p(x0, 0.0, hz),
                    -Vec3::Y,
                );
            }
        } else {
            for (x0, x1) in [(-r_out, -r_in), (r_in, r_out)] {
                let p = |x: f32, z: f32| Vec3::new(x, 0.0, z);
                push_quad(
                    &mut shape,
                    p(x0, -hz),
                    p(x1, -hz),
                    p(x1, hz),
                    p(x0, hz),
                    -Vec3::Y,
                );
            }
        }

        // Semicircular arch ring from angle = PI (left) down to 0 (right).
        for s in 0..segments {
            let a0 = PI * (1.0 - s as f32 / segments as f32);
            let a1 = PI * (1.0 - (s + 1) as f32 / segments as f32);
            let (s0, c0) = sin_cos(a0);
            let (s1, c1) = sin_cos(a1);
            let in0 = Vec3::new(c0 * r_in, spring + s0 * r_in, 0.0);
            let in1 = Vec3::new(c1 * r_in, spring + s1 * r_in, 0.0);
            let out0 = Vec3::new(c0 * r_out, spring + s0 * r_out, 0.0);
            let out1 = Vec3::new(c1 * r_out, spring + s1 * r_out, 0.0);
            let dz = Vec3::Z * hz;

            // Front (+Z) and back (-Z) arch faces.
            push_quad(
                &mut shape,
                in0 + dz,
                out0 + dz,
                out1 + dz,
                in1 + dz,
                Vec3::Z,
            );
            push_quad(
                &mut shape,
                out0 - dz,
                in0 - dz,
                in1 - dz,
                out1 - dz,
                -Vec3::Z,
            );

            // Smooth curved outer extrados and inner intrados.
            let n0 = Vec3::new(c0, s0, 0.0).normalize_or_zero();
            let n1 = Vec3::new(c1, s1, 0.0).normalize_or_zero();
            let mid_out = (n0 + n1).normalize_or_zero();
            push_quad(
                &mut shape,
                out0 + dz,
                out0 - dz,
                out1 - dz,
                out1 + dz,
                mid_out,
            );
            push_quad(&mut shape, in0 - dz, in0 + dz, in1 + dz, in1 - dz, -mid_out);
        }
        shape
    }

    /// Extrudes a simple 2D polygon in the XZ plane (`>= 3` points) into a closed 3D
    /// prism spanning `-half_height..=+half_height` along Y. Supports convex and
    /// concave polygons and normalizes input winding automatically.
    ///
    /// # Panics
    /// When `points.len() < 3`, any coordinate or `half_height` is invalid, or the
    /// polygon has zero area.
    pub fn extrude_polygon(points: &[[f32; 2]], half_height: f32) -> Shape {
        check_positive("an extruded polygon's half height", &[half_height]);
        assert!(
            points.len() >= 3 && points.iter().all(|p| p[0].is_finite() && p[1].is_finite()),
            "extrude_polygon needs at least three finite 2D points"
        );
        let mut pts: Vec<[f32; 2]> = points.to_vec();
        let area = signed_area_xz(&pts);
        assert!(area.abs() > 1e-6, "extrude_polygon needs non-zero area");
        if area < 0.0 {
            pts.reverse();
        }
        let tris = triangulate_ccw(&pts);
        let mut shape = Shape {
            vertices: Vec::new(),
            indices: Vec::new(),
        };
        let p3 = |p: [f32; 2], y: f32| Vec3::new(p[0], y, p[1]);

        for [i0, i1, i2] in tris {
            push_tri(
                &mut shape,
                p3(pts[i0], half_height),
                p3(pts[i1], half_height),
                p3(pts[i2], half_height),
                Vec3::Y,
            );
            push_tri(
                &mut shape,
                p3(pts[i0], -half_height),
                p3(pts[i2], -half_height),
                p3(pts[i1], -half_height),
                -Vec3::Y,
            );
        }
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            let dx = b[0] - a[0];
            let dz = b[1] - a[1];
            // For CCW in (x, z), outward normal of edge (dx, dz) is (dz, 0, -dx).
            let side_n = Vec3::new(dz, 0.0, -dx).normalize_or_zero();
            if side_n.length_squared() < 0.5 {
                continue;
            }
            push_quad(
                &mut shape,
                p3(a, -half_height),
                p3(b, -half_height),
                p3(b, half_height),
                p3(a, half_height),
                side_n,
            );
        }
        shape
    }

    /// Revolves a `(radius, y)` 2D silhouette profile (`>= 2` points, ordered bottom
    /// to top) around the Y axis to build vases, pedestals, domes, and finials.
    /// Open endpoints with `radius > 0` are capped cleanly.
    ///
    /// # Panics
    /// When `profile.len() < 2`, any value is non-finite or radius is negative,
    /// or `segments` is not in `3..=128`.
    pub fn lathe(profile: &[[f32; 2]], segments: u32) -> Shape {
        check_segments("a lathe", segments, 3, 128);
        assert!(
            profile.len() >= 2
                && profile
                    .iter()
                    .all(|p| p[0].is_finite() && p[1].is_finite() && p[0] >= 0.0),
            "lathe needs at least two finite (radius >= 0, y) profile points"
        );
        let mut shape = Shape {
            vertices: Vec::new(),
            indices: Vec::new(),
        };

        // Revolve each profile segment as a ring of smooth-normal quads/triangles.
        for seg in 0..profile.len() - 1 {
            let [r0, y0] = profile[seg];
            let [r1, y1] = profile[seg + 1];
            let dr = r1 - r0;
            let dy = y1 - y0;
            let len = exact_game_core::math::sqrt(dr * dr + dy * dy);
            if len < 1e-6 {
                continue;
            }
            // Outward radial/vertical normal for upward-ordered profile: (nr, ny) = (dy, -dr) / len.
            let (nr, ny) = (dy / len, -dr / len);
            let base = shape.vertices.len() as u32;
            for s in 0..=segments {
                let (sn, cs) = ring_dir(s, segments);
                let n = Vec3::new(cs * nr, ny, sn * nr).normalize_or_zero();
                shape
                    .vertices
                    .push(Vertex::new(Vec3::new(cs * r0, y0, sn * r0), n));
                shape
                    .vertices
                    .push(Vertex::new(Vec3::new(cs * r1, y1, sn * r1), n));
            }
            for s in 0..segments {
                let i = base + s * 2;
                let (a0, a1, b0, b1) = (i, i + 1, i + 2, i + 3);
                if r0 > 1e-5 {
                    shape.indices.extend([a0, a1, b0]);
                }
                if r1 > 1e-5 {
                    shape.indices.extend([b0, a1, b1]);
                }
            }
        }

        // Cap open bottom / top rings when their radius is positive.
        let [r_bot, y_bot] = profile[0];
        if r_bot > 1e-5 {
            let center = Vec3::new(0.0, y_bot, 0.0);
            for s in 0..segments {
                let (s0, c0) = ring_dir(s, segments);
                let (s1, c1) = ring_dir(s + 1, segments);
                push_tri(
                    &mut shape,
                    center,
                    Vec3::new(c0 * r_bot, y_bot, s0 * r_bot),
                    Vec3::new(c1 * r_bot, y_bot, s1 * r_bot),
                    -Vec3::Y,
                );
            }
        }
        let [r_top, y_top] = profile[profile.len() - 1];
        if r_top > 1e-5 {
            let center = Vec3::new(0.0, y_top, 0.0);
            for s in 0..segments {
                let (s0, c0) = ring_dir(s, segments);
                let (s1, c1) = ring_dir(s + 1, segments);
                push_tri(
                    &mut shape,
                    center,
                    Vec3::new(c1 * r_top, y_top, s1 * r_top),
                    Vec3::new(c0 * r_top, y_top, s0 * r_top),
                    Vec3::Y,
                );
            }
        }
        assert!(
            !shape.indices.is_empty(),
            "lathe profile produced no triangles"
        );
        shape
    }

    /// A smooth terrain mesh centered on XZ (`size_x` by `size_z`) with `cols * rows`
    /// quads and exact central-difference unit normals sampled from `height(x, z)`.
    ///
    /// # Panics
    /// When `cols` or `rows` is not in `1..=256`, sizes are invalid, or any sampled
    /// height is non-finite.
    pub fn heightfield(
        cols: u32,
        rows: u32,
        size_x: f32,
        size_z: f32,
        height: impl Fn(f32, f32) -> f32,
    ) -> Shape {
        check_segments("a heightfield's columns", cols, 1, 256);
        check_segments("a heightfield's rows", rows, 1, 256);
        check_positive("a heightfield's extents", &[size_x, size_z]);
        let vx = (cols + 1) as usize;
        let vz = (rows + 1) as usize;
        let dx = size_x / cols as f32;
        let dz = size_z / rows as f32;
        let x0 = -size_x * 0.5;
        let z0 = -size_z * 0.5;

        let mut hs = vec![0.0f32; vx * vz];
        for iz in 0..vz {
            let z = z0 + iz as f32 * dz;
            for ix in 0..vx {
                let x = x0 + ix as f32 * dx;
                let y = height(x, z);
                assert!(
                    y.is_finite(),
                    "heightfield height at ({x}, {z}) is not finite"
                );
                hs[iz * vx + ix] = y;
            }
        }

        let mut vertices = Vec::with_capacity(vx * vz);
        for iz in 0..vz {
            let z = z0 + iz as f32 * dz;
            let iz_m = iz.saturating_sub(1);
            let iz_p = (iz + 1).min(vz - 1);
            let span_z = (iz_p - iz_m) as f32 * dz;
            for ix in 0..vx {
                let x = x0 + ix as f32 * dx;
                let ix_m = ix.saturating_sub(1);
                let ix_p = (ix + 1).min(vx - 1);
                let span_x = (ix_p - ix_m) as f32 * dx;
                let dh_dx = (hs[iz * vx + ix_p] - hs[iz * vx + ix_m]) / span_x;
                let dh_dz = (hs[iz_p * vx + ix] - hs[iz_m * vx + ix]) / span_z;
                let n = Vec3::new(-dh_dx, 1.0, -dh_dz).normalize_or_zero();
                vertices.push(Vertex::new(Vec3::new(x, hs[iz * vx + ix], z), n));
            }
        }

        let mut indices = Vec::with_capacity((cols * rows * 6) as usize);
        for iz in 0..rows {
            for ix in 0..cols {
                let a = iz * (cols + 1) + ix;
                let b = a + 1;
                let c = a + (cols + 1);
                let d = c + 1;
                // Upward (+Y) CCW winding: (a, c, b) and (b, c, d).
                indices.extend([a, c, b, b, c, d]);
            }
        }
        Shape { vertices, indices }
    }

    /// A stylized multi-blade grass or foliage tuft with curved tapered blades,
    /// upward-biased soft normals, and baked root-to-tip vertex AO.
    /// Pair with [`crate::Material::sway`] and [`crate::Material::translucency`].
    ///
    /// # Panics
    /// When `blades` is not in `2..=32` or `radius`/`height` are not positive and finite.
    pub fn grass_tuft(blades: u32, radius: f32, height: f32) -> Shape {
        check_segments("a grass tuft's blades", blades, 2, 32);
        check_positive("a grass tuft's dimensions", &[radius, height]);
        let mut shape = Shape {
            vertices: Vec::with_capacity((blades * 10) as usize),
            indices: Vec::with_capacity((blades * 18) as usize),
        };
        let root_col = [118u8, 130, 110, 255];
        let mid_col = [196u8, 208, 188, 255];
        let tip_col = [255u8, 255, 255, 255];

        for i in 0..blades {
            // Golden-angle distribution prevents symmetric star artifacts.
            let angle = i as f32 * 2.399_963_1;
            let (sa, ca) = sin_cos(angle);
            let dir = Vec3::new(ca, 0.0, sa);
            let side = Vec3::new(-sa, 0.0, ca);
            let frac = (i as f32 + 0.5) / blades as f32;
            let r_off = radius * (0.20 + 0.55 * frac);
            let h = height * (0.72 + 0.36 * ((i * 7 % blades) as f32 / blades as f32));
            let w0 = (radius * 0.24).max(0.03);
            let w1 = w0 * 0.55;
            let lean = radius * 0.42;

            let p0 = dir * r_off;
            let p1 = p0 + dir * (lean * 0.45) + Vec3::Y * (h * 0.54);
            let tip = p0 + dir * lean + Vec3::Y * h;

            let n_front = (dir * 0.42 + Vec3::Y * 0.90).normalize_or_zero();
            let n_back = (-dir * 0.42 + Vec3::Y * 0.90).normalize_or_zero();

            for (n, flip) in [(n_front, false), (n_back, true)] {
                let base = shape.vertices.len() as u32;
                let pts = [
                    (p0 - side * w0, root_col),
                    (p0 + side * w0, root_col),
                    (p1 - side * w1, mid_col),
                    (p1 + side * w1, mid_col),
                    (tip, tip_col),
                ];
                for (pos, col) in pts {
                    shape.vertices.push(Vertex::new(pos, n).colour(col));
                }
                if !flip {
                    shape.indices.extend([
                        base,
                        base + 1,
                        base + 3,
                        base,
                        base + 3,
                        base + 2,
                        base + 2,
                        base + 3,
                        base + 4,
                    ]);
                } else {
                    shape.indices.extend([
                        base,
                        base + 3,
                        base + 1,
                        base,
                        base + 2,
                        base + 3,
                        base + 2,
                        base + 4,
                        base + 3,
                    ]);
                }
            }
        }
        shape
    }

    /// A deterministic organic displaced-icosphere boulder bounded in `[0.72, 1.28] * radius`,
    /// with outward counter-clockwise winding and finite unit normals.
    ///
    /// # Panics
    /// When `radius` is not finite in `(0, 1e4]` or `detail` is not in `1..=3`.
    pub fn boulder(radius: f32, detail: u32, seed: u32) -> Shape {
        check_bounded_positive("a boulder's radius", &[radius]);
        check_segments("a boulder's detail", detail, 1, 3);
        let (dirs, tris) = icosphere(detail);
        let positions: Vec<Vec3> = dirs
            .iter()
            .map(|&dir| {
                let n1 = noise3(dir * 1.85, seed);
                let n2 = noise3(
                    dir * 3.7 + Vec3::new(3.1, 7.3, 5.7),
                    seed.wrapping_add(0x517c_c1b7),
                );
                let factor = (1.0 + 0.28 * (0.72 * n1 + 0.28 * n2)).clamp(0.72, 1.28);
                dir * (radius * factor)
            })
            .collect();
        let normals = smooth_normals(&positions, &dirs, &tris);
        let vertices = positions
            .into_iter()
            .zip(normals)
            .map(|(p, n)| Vertex::new(p, n))
            .collect();
        let mut indices = Vec::with_capacity(tris.len() * 3);
        for [a, b, c] in tris {
            indices.extend([a, b, c]);
        }
        Shape { vertices, indices }
    }

    /// A deterministic low-poly organic tree canopy made from `lobes` overlapping displaced
    /// foliage clusters, with upward-biased outward unit normals and interior-to-crown
    /// ambient vertex colour shading.
    ///
    /// # Panics
    /// When `radius` or `height` is not finite in `(0, 1e4]` or `lobes` is not in `3..=8`.
    pub fn canopy(radius: f32, height: f32, lobes: u32, seed: u32) -> Shape {
        check_bounded_positive("a canopy's dimensions", &[radius, height]);
        check_segments("a canopy's lobes", lobes, 3, 8);
        let (unit_dirs, unit_tris) = icosphere(1);
        let mut shape = Shape {
            vertices: Vec::with_capacity(unit_dirs.len() * lobes as usize),
            indices: Vec::with_capacity(unit_tris.len() * 3 * lobes as usize),
        };
        let inner_col = [122u8, 134, 118, 255];
        let crown_col = [255u8, 255, 255, 255];
        let crown_center = Vec3::new(0.0, height * 0.45, 0.0);

        for k in 0..lobes {
            let (center, sx, sy) = if k == 0 {
                (
                    Vec3::new(0.0, height * 0.64, 0.0),
                    radius * 0.66,
                    height * 0.36,
                )
            } else {
                let ring_count = (lobes - 1) as f32;
                let base_angle = (k - 1) as f32 * (2.0 * PI / ring_count);
                let jitter = hash3(k as i32, 1, 0, seed) * 0.32;
                let (sa, ca) = sin_cos(base_angle + jitter);
                let u = |tag: i32| 0.5 + 0.5 * hash3(k as i32, tag, 0, seed);
                let ring_r = radius * (0.36 + 0.14 * u(2));
                let cy = height * (0.42 + 0.14 * u(3));
                (
                    Vec3::new(ca * ring_r, cy, sa * ring_r),
                    radius * (0.44 + 0.10 * u(4)),
                    height * (0.28 + 0.08 * u(5)),
                )
            };
            let lobe_seed = seed.wrapping_add(k.wrapping_mul(0x9e37_79b9));
            let positions: Vec<Vec3> = unit_dirs
                .iter()
                .map(|&d| {
                    let bump = (1.0 + 0.12 * noise3(d * 2.1, lobe_seed)).clamp(0.88, 1.12);
                    center + Vec3::new(d.x * sx * bump, d.y * sy * bump, d.z * sx * bump)
                })
                .collect();
            let geo_normals = smooth_normals(&positions, &unit_dirs, &unit_tris);
            let base = shape.vertices.len() as u32;
            for (pos, gn) in positions.into_iter().zip(geo_normals) {
                // 0.65 > 0.35 guarantees dot(biased, gn) >= 0.30 > 0, preserving outward CCW.
                let n = (gn * 0.65 + Vec3::Y * 0.35).normalize_or_zero();
                let rel = pos - crown_center;
                let r_frac = (sqrt(rel.x * rel.x + rel.z * rel.z) / radius).clamp(0.0, 1.0);
                let dy = ((pos.y - height * 0.30) / (height * 0.65)).clamp(0.0, 1.0);
                let ao =
                    (dy.max(r_frac * 0.65) * 0.85 + r_frac * 0.15 + dy * dy * 0.20).clamp(0.0, 1.0);
                let col = inner_col.lerp(crown_col, ao);
                shape.vertices.push(Vertex::new(pos, n).colour(col));
            }
            for &[a, b, c] in &unit_tris {
                shape.indices.extend([base + a, base + b, base + c]);
            }
        }
        shape
    }

    /// A closed 3D ribbon swept along `points` (`>= 2`) with half-width `half_width` and
    /// vertical `thickness`, using a continuous parallel-transported frame with `(1, 0, 0)`
    /// vertical-tangent fallback and a `2.0 * half_width` miter-bevel corner limit.
    ///
    /// # Panics
    /// When `points.len() < 2`, any coordinate or dimension is non-finite or outside `(0, 1e4]`,
    /// consecutive points are closer than `1e-4`, or a segment reverses (`dot < -0.999`).
    pub fn ribbon(points: &[Vec3], half_width: f32, thickness: f32) -> Shape {
        assert!(points.len() >= 2, "a ribbon needs at least two points");
        check_bounded_positive("a ribbon's dimensions", &[half_width, thickness]);
        assert!(
            points
                .iter()
                .all(|p| p.x.is_finite() && p.y.is_finite() && p.z.is_finite()),
            "a ribbon's points must all be finite"
        );
        let segs = points.len() - 1;
        let mut dirs = Vec::with_capacity(segs);
        for i in 0..segs {
            let delta = points[i + 1] - points[i];
            let len = sqrt(delta.length_squared());
            assert!(
                len.is_finite() && len >= 1e-4,
                "a ribbon has consecutive duplicate points at segment {i} (distance {len})"
            );
            dirs.push(delta * (1.0 / len));
        }
        for i in 1..segs {
            let dot = dirs[i - 1].dot(dirs[i]);
            assert!(
                dot >= -0.999,
                "a ribbon reverses direction at point {i} (dot = {dot})"
            );
        }

        // Continuous frame per segment with vertical-tangent fallback `(1, 0, 0)`.
        let mut rights = Vec::with_capacity(segs);
        let mut ups = Vec::with_capacity(segs);
        let ref_up = if dirs[0].dot(Vec3::Y).abs() > 0.99 {
            Vec3::X
        } else {
            Vec3::Y
        };
        let r0 = dirs[0].cross(ref_up).normalize_or_zero();
        let u0 = r0.cross(dirs[0]).normalize_or_zero();
        rights.push(r0);
        ups.push(u0);
        for i in 1..segs {
            let mut r = transport_vec(rights[i - 1], dirs[i - 1], dirs[i]);
            r = (r - dirs[i] * r.dot(dirs[i])).normalize_or_zero();
            if r.length_squared() < 0.25 {
                let fallback = if dirs[i].dot(Vec3::Y).abs() > 0.99 {
                    Vec3::X
                } else {
                    Vec3::Y
                };
                r = dirs[i].cross(fallback).normalize_or_zero();
            }
            let u = r.cross(dirs[i]).normalize_or_zero();
            rights.push(r);
            ups.push(u);
        }

        let half_t = thickness * 0.5;
        let mut start_rings = Vec::with_capacity(segs);
        let mut end_rings = Vec::with_capacity(segs);
        start_rings.push(RibbonRing::from_frame(
            points[0],
            rights[0] * half_width,
            ups[0] * half_t,
        ));
        let mut bevels = Vec::new();
        for (j, &pt) in points.iter().enumerate().take(segs).skip(1) {
            let (a, b) = (j - 1, j);
            let dot_ab = dirs[a].dot(dirs[b]).clamp(-1.0, 1.0);
            let cos_half = sqrt(((1.0 + dot_ab) * 0.5).max(0.0));
            let up_sum = ups[a] + ups[b];
            let up_j = if up_sum.length_squared() > 1e-6 {
                up_sum.normalize_or_zero()
            } else {
                ups[a]
            };
            let t_j = (dirs[a] + dirs[b]).normalize_or_zero();
            let mut miter_dir = t_j.cross(up_j).normalize_or_zero();
            if miter_dir.length_squared() < 0.25 {
                miter_dir = (rights[a] + rights[b]).normalize_or_zero();
            }
            if miter_dir.dot(rights[a]) < 0.0 {
                miter_dir = -miter_dir;
            }
            let right_cos = miter_dir
                .dot(rights[a])
                .abs()
                .min(miter_dir.dot(rights[b]).abs());
            let up_cos = up_j.dot(ups[a]).abs().min(up_j.dot(ups[b]).abs());
            if cos_half >= 0.5 && right_cos >= 0.5 && up_cos >= 0.5 {
                let rw = (half_width / right_cos).min(2.0 * half_width);
                let rt = (half_t / up_cos).min(2.0 * half_t);
                let ring = RibbonRing::from_frame(pt, miter_dir * rw, up_j * rt);
                end_rings.push(ring);
                start_rings.push(ring);
            } else {
                let end_a = RibbonRing::from_frame(pt, rights[a] * half_width, ups[a] * half_t);
                let start_b = RibbonRing::from_frame(pt, rights[b] * half_width, ups[b] * half_t);
                end_rings.push(end_a);
                start_rings.push(start_b);
                bevels.push((j, end_a, start_b, up_j));
            }
        }
        end_rings.push(RibbonRing::from_frame(
            points[segs],
            rights[segs - 1] * half_width,
            ups[segs - 1] * half_t,
        ));

        let mut shape = Shape {
            vertices: Vec::with_capacity(segs * 16 + bevels.len() * 12 + 8),
            indices: Vec::with_capacity(segs * 24 + bevels.len() * 18 + 12),
        };
        let first = start_rings[0];
        push_oriented_quad(&mut shape, first.lt, first.lb, first.rb, first.rt, -dirs[0]);
        let last = end_rings[segs - 1];
        push_oriented_quad(
            &mut shape,
            last.lt,
            last.rt,
            last.rb,
            last.lb,
            dirs[segs - 1],
        );

        for i in 0..segs {
            let (s, e) = (start_rings[i], end_rings[i]);
            push_oriented_quad(&mut shape, s.lt, s.rt, e.rt, e.lt, ups[i]);
            push_oriented_quad(&mut shape, s.lb, e.lb, e.rb, s.rb, -ups[i]);
            push_oriented_quad(&mut shape, s.rt, s.rb, e.rb, e.rt, rights[i]);
            push_oriented_quad(&mut shape, s.lt, e.lt, e.lb, s.lb, -rights[i]);
        }

        for (j, end_a, start_b, up_j) in bevels {
            let (a, b) = (j - 1, j);
            let lateral = dirs[b].dot(rights[a]).abs() >= dirs[b].dot(ups[a]).abs();
            if lateral {
                let outer_left = dirs[b].dot(rights[a]) > 0.0;
                let (at, ab) = if outer_left {
                    (end_a.lt, end_a.lb)
                } else {
                    (end_a.rt, end_a.rb)
                };
                let (bt, bb) = if outer_left {
                    (start_b.lt, start_b.lb)
                } else {
                    (start_b.rt, start_b.rb)
                };
                let (it_a, ib_a) = if outer_left {
                    (end_a.rt, end_a.rb)
                } else {
                    (end_a.lt, end_a.lb)
                };
                let (it_b, ib_b) = if outer_left {
                    (start_b.rt, start_b.rb)
                } else {
                    (start_b.lt, start_b.lb)
                };
                let ct = points[j] + up_j * half_t;
                let cb = points[j] - up_j * half_t;
                push_oriented_tri(&mut shape, ct, at, bt, up_j);
                push_oriented_tri(&mut shape, cb, bb, ab, -up_j);
                let out_hint = ((at + bt) * 0.5 - ct).normalize_or_zero();
                push_oriented_quad(&mut shape, ab, bb, bt, at, out_hint);
                push_oriented_quad(&mut shape, ct, cb, ib_a, it_a, dirs[a]);
                push_oriented_quad(&mut shape, ct, it_b, ib_b, cb, -dirs[b]);
            } else {
                let outer_bot = dirs[b].dot(ups[a]) > 0.0;
                let (al, ar) = if outer_bot {
                    (end_a.lb, end_a.rb)
                } else {
                    (end_a.lt, end_a.rt)
                };
                let (bl, br) = if outer_bot {
                    (start_b.lb, start_b.rb)
                } else {
                    (start_b.lt, start_b.rt)
                };
                let cl = points[j] - rights[a] * half_width;
                let cr = points[j] + rights[a] * half_width;
                let out_hint = ((al + bl) * 0.5 - cl).normalize_or_zero();
                push_oriented_quad(&mut shape, al, ar, br, bl, out_hint);
                push_oriented_tri(&mut shape, cl, al, bl, -rights[a]);
                push_oriented_tri(&mut shape, cr, br, ar, rights[a]);
            }
        }

        assert!(
            !shape.indices.is_empty(),
            "ribbon produced no non-degenerate triangles"
        );
        for v in &shape.vertices {
            assert!(
                v.position.x.is_finite()
                    && v.position.y.is_finite()
                    && v.position.z.is_finite()
                    && v.normal.x.is_finite()
                    && v.normal.y.is_finite()
                    && v.normal.z.is_finite(),
                "ribbon emitted non-finite vertex position or normal"
            );
            let nlen = sqrt(v.normal.length_squared());
            assert!(
                (0.998..=1.002).contains(&nlen),
                "ribbon normal length {nlen} outside 0.998..=1.002"
            );
        }
        shape
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Solids;

    /// Signed volume of a closed triangle mesh (positive iff outward CCW).
    fn signed_volume(shape: &Shape) -> f32 {
        let mut sum = 0.0f32;
        for tri in shape.indices.chunks_exact(3) {
            let a = shape.vertices[tri[0] as usize].position;
            let b = shape.vertices[tri[1] as usize].position;
            let c = shape.vertices[tri[2] as usize].position;
            sum += a.dot(b.cross(c));
        }
        sum / 6.0
    }

    #[test]
    fn architectural_and_organic_shapes_validate_and_have_outward_winding() {
        let mut solids = Solids::new();
        let closed = [
            (
                "beveled_cuboid",
                Shape::beveled_cuboid(Vec3::new(1.0, 0.8, 0.6), 0.12),
            ),
            ("wedge", Shape::wedge(Vec3::new(1.0, 0.7, 1.2))),
            ("gable_roof", Shape::gable_roof(1.2, 0.9, 1.5, 0.15)),
            ("arch", Shape::arch(1.8, 2.4, 0.35, 0.5, 16)),
            (
                "extrude_concave",
                Shape::extrude_polygon(
                    &[
                        [0.0, 0.0],
                        [2.0, 0.0],
                        [2.0, 1.0],
                        [1.0, 1.0],
                        [1.0, 2.0],
                        [0.0, 2.0],
                    ],
                    0.5,
                ),
            ),
            (
                "lathe_pedestal",
                Shape::lathe(&[[0.4, 0.0], [0.28, 0.2], [0.22, 0.7], [0.36, 0.9]], 16),
            ),
        ];
        for (name, shape) in closed {
            let vol = signed_volume(&shape);
            assert!(
                vol > 0.01,
                "{name} should have positive outward volume, got {vol}"
            );
            solids.shape(shape);
        }

        let terrain = Shape::heightfield(16, 16, 20.0, 20.0, |x, z| {
            0.5 * sin_cos(x * 0.25).0 * sin_cos(z * 0.25).1
        });
        assert!(terrain.vertices.iter().all(|v| v.normal.y > 0.5));
        solids.shape(terrain);

        let tuft = Shape::grass_tuft(8, 0.35, 0.55);
        assert!(
            tuft.vertices.iter().any(|v| v.colour[0] < 140),
            "root AO baked"
        );
        assert!(
            tuft.vertices.iter().any(|v| v.colour[0] == 255),
            "bright tips"
        );
        solids.shape(tuft);
    }

    #[test]
    #[should_panic(expected = "bevel")]
    fn seeded_oversized_bevel_is_refused() {
        Shape::beveled_cuboid(Vec3::new(1.0, 0.5, 1.0), 0.5);
    }

    #[test]
    #[should_panic(expected = "half its span")]
    fn seeded_arch_shorter_than_radius_is_refused() {
        Shape::arch(2.0, 0.5, 0.3, 0.4, 12);
    }

    #[test]
    #[should_panic(expected = "non-zero area")]
    fn seeded_degenerate_polygon_is_refused() {
        Shape::extrude_polygon(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]], 0.5);
    }
}
