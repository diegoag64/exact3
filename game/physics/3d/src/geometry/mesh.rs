use super::*;
use exact_game_physics_core::query::geometry::Point;

const END: u32 = u32::MAX;
#[derive(Clone, Copy, Debug, PartialEq)]
struct Node {
    lo: V,
    hi: V,
    end: u32,
    triangle: u32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TriMesh3D {
    pub(super) vertices: Vec<V>,
    triangles: Vec<[u32; 3]>,
    normals: Vec<V>,
    neighbors: Vec<[u32; 3]>,
    incident: Vec<Vec<u32>>,
    pub(super) clusters: Vec<u32>,
    representatives: Vec<u32>,
    plane_eps: f32,
    nodes: Vec<Node>,
    pub(super) lo: V,
    pub(super) hi: V,
}
impl Data for TriMesh3D {
    fn shape() -> exact_game_data::Shape {
        super::shape_record::<Vec<[u32; 3]>>("exact.physics.tri_mesh_3d", "triangles")
    }
    fn encode(&self, w: &mut exact_game_data::Writer) {
        self.vertices.encode(w);
        self.triangles.encode(w);
    }
    fn decode(r: &mut exact_game_data::Reader) -> Result<Self, exact_game_data::DecodeError> {
        let at = r.position();
        Self::seal(Vec::decode(r)?, Vec::decode(r)?).map_err(|_| {
            exact_game_data::DecodeError::Invalid {
                at,
                what: "invalid sealed topology",
            }
        })
    }
}
impl TriMesh3D {
    /// Front faces use counterclockwise winding. Each edge has at most two incident faces.
    pub fn seal(vertices: Vec<V>, triangles: Vec<[u32; 3]>) -> Result<Self, StepError> {
        valid(!triangles.is_empty(), "empty triangle mesh")?;
        for &v in &vertices {
            check_vec3(v)?;
        }
        let mut normals = Vec::new();
        let mut edges = Vec::new();
        let mut incident = vec![Vec::new(); vertices.len()];
        for (i, &t) in triangles.iter().enumerate() {
            valid(
                t.iter().all(|&v| (v as usize) < vertices.len()),
                "triangle index",
            )?;
            let [a, b, c] = t.map(|j| vertices[j as usize]);
            let n = (b - a).cross(c - a).normalize_or_zero();
            valid(n != V::ZERO, "triangle area")?;
            normals.push(n);
            for j in 0..3 {
                incident[t[j] as usize].push(i as u32);
                let (v, w) = (t[j], t[(j + 1) % 3]);
                edges.push((v.min(w), v.max(w), v < w, i, j));
            }
        }
        edges.sort_unstable();
        let mut neighbors = vec![[END; 3]; triangles.len()];
        for group in edges.chunk_by(|a, b| a.0 == b.0 && a.1 == b.1) {
            valid(group.len() < 3, "nonmanifold mesh edge")?;
            if let [a, b] = group {
                valid(a.2 != b.2, "mesh winding")?;
                neighbors[a.3][a.4] = b.3 as u32;
                neighbors[b.3][b.4] = a.3 as u32;
            }
        }
        let bb = bounds(&vertices, 0.);
        let eps = 1e-6 * (bb.max - bb.min).length().max(1.);
        let mut mesh = Self {
            vertices,
            triangles,
            normals,
            neighbors,
            incident,
            clusters: Vec::new(),
            representatives: Vec::new(),
            plane_eps: eps,
            nodes: Vec::new(),
            lo: bb.min,
            hi: bb.max,
        };
        let mut used = vec![false; mesh.triangles.len()];
        let mut group = Vec::new();
        for i in 0..used.len() {
            if used[i] {
                continue;
            }
            let n = mesh.normals[i];
            let origin = mesh.vertices[mesh.triangles[i][0] as usize];
            group.clear();
            group.push(i as u32);
            used[i] = true;
            let mut j = 0;
            while j < group.len() {
                for k in mesh.neighbors[group[j] as usize] {
                    if k == END || used[k as usize] {
                        continue;
                    }
                    let k = k as usize;
                    if n.dot(mesh.normals[k]) >= 1. - 1e-6
                        && mesh.triangles[k]
                            .iter()
                            .all(|&id| (mesh.vertices[id as usize] - origin).dot(n).abs() <= eps)
                    {
                        used[k] = true;
                        group.push(k as u32);
                    }
                }
                j += 1;
            }
            mesh.clusters.push(mesh.nodes.len() as u32);
            mesh.representatives.push(i as u32);
            mesh.build(&mut group);
        }
        Ok(mesh)
    }
    fn plane(&self, cluster: usize) -> (V, V) {
        let i = self.representatives[cluster] as usize;
        (
            self.vertices[self.triangles[i][0] as usize],
            self.normals[i],
        )
    }
    fn bounds(&self, g: &Geometry, cluster: usize, slop: f32) -> Aabb {
        let node = &self.nodes[self.clusters[cluster] as usize];
        let half = (node.hi - node.lo) * 0.5;
        let centre = g.vertex((node.hi + node.lo) * 0.5);
        let [x, y, z] = g.axes.map(|v| maxv(v, -v));
        let d = x * half.x + y * half.y + z * half.z + V::splat(slop);
        Aabb {
            min: centre - d,
            max: centre + d,
        }
    }
    pub(super) fn intersects(&self, g: &Geometry, cluster: usize, other: Aabb, slop: f32) -> bool {
        self.bounds(g, cluster, slop).intersects(&other)
    }
    /// Calls `f(n, sigma)` once for each front triangle of a cluster within
    /// `reach` of the other shape's centre: a separating axis `n`, from the mesh
    /// toward the other shape, and the gap along it. Each region is certified
    /// on its own, so one triangle's plane never stands for another's.
    pub(super) fn regions(
        &self,
        g: &Geometry,
        cluster: usize,
        other: &Geometry,
        (reach, last, slop): (f32, V, f32),
        mut witness: Option<(f32, &mut GeoScratch)>,
        mut f: impl FnMut(V, f32, Option<Witness>),
    ) {
        let mut at = self.clusters[cluster] as usize;
        let end = self.nodes[at].end as usize;
        let local = g.inverse_rotate(other.centre - g.centre);
        let query = bounds(&[local], reach);
        while at < end {
            let node = &self.nodes[at];
            if !query.intersects(&Aabb {
                min: node.lo,
                max: node.hi,
            }) {
                at = node.end as usize;
                continue;
            }
            at += 1;
            if node.triangle == END {
                continue;
            }
            let i = node.triangle as usize;
            let tri = self.triangles[i].map(|v| g.vertex(self.vertices[v as usize]));
            let n = g.vector(self.normals[i]);
            let height = (other.interior() - tri[0]).dot(n);
            if height < 0. && (height < -slop || last.dot(n) <= 0.) {
                continue;
            }
            let mut best = (n, f32::NEG_INFINITY);
            let mut axis = |dir: V| {
                let dir = dir.normalize_or_zero();
                if dir == V::ZERO {
                    return;
                }
                let top = tri
                    .iter()
                    .map(|p| p.dot(dir))
                    .fold(f32::NEG_INFINITY, f32::max);
                let gap = other.lowest(dir) - top;
                if gap > best.1 {
                    best = (dir, gap);
                }
            };
            axis(n);
            for face in 0..other.face_count() {
                axis(-other.normal(face));
            }
            for j in 0..3 {
                let edge = [tri[j], tri[(j + 1) % 3]];
                axis((edge[1] - edge[0]).cross(n));
                if let Kind::Round { .. } = other.kind {
                    let (seg, _) = rounded::core(other);
                    let (p, q) = rounded::segments(seg, edge);
                    axis(p - q);
                    for c in seg {
                        let q = rounded::closest(c, edge);
                        axis(c - q);
                    }
                } else {
                    for e in other.edges() {
                        let d = other.point(e[1]) - other.point(e[0]);
                        let cross = (edge[1] - edge[0]).cross(d);
                        axis(cross);
                        axis(-cross);
                    }
                }
            }
            if let Kind::Round { .. } = other.kind {
                let (seg, _) = rounded::core(other);
                for c in seg {
                    let (q, feature) = region(tri, n, c);
                    if feature == 6 {
                        axis(c - q);
                    }
                }
            }
            let (dir, gap) = best;
            let point = witness.as_mut().and_then(|(eps, s)| {
                if gap.abs() > *eps || dir.dot(n) < -1e-6 || other.face_count() == 0 {
                    return None;
                }
                s.clip.clear();
                s.clip.extend(tri);
                for face in 0..other.face_count() {
                    let outward = other.normal(face);
                    let limit = other.point(other.face(face)[0]) + outward * (*eps * 2.);
                    clip::plane(&mut s.clip, &mut s.buffer, limit, -outward);
                }
                s.clip.iter().find_map(|&p| {
                    let local = g.inverse_rotate(p - g.centre);
                    let (_, feature) = region(
                        self.triangles[i].map(|v| self.vertices[v as usize]),
                        self.normals[i],
                        local,
                    );
                    admits(self, i, feature, local, g.inverse_rotate(dir)).then_some(Witness {
                        a: p,
                        b: p + dir * gap,
                        feature: [i as u32 * 7 + feature as u32, other.support(-dir)],
                    })
                })
            });
            f(dir, gap, point);
        }
    }
    fn build(&mut self, ids: &mut [u32]) {
        let tri = |i: u32| self.triangles[i as usize].map(|v| self.vertices[v as usize]);
        let bound = ids
            .iter()
            .map(|&i| bounds(&tri(i), 0.))
            .reduce(tree::union)
            .unwrap();
        let node = self.nodes.len();
        self.nodes.push(Node {
            lo: bound.min,
            hi: bound.max,
            end: 0,
            triangle: if ids.len() == 1 { ids[0] } else { END },
        });
        if ids.len() > 1 {
            let span = array(bound.max - bound.min);
            let axis = (0..3)
                .max_by(|&i, &j| norm_zero(span[i]).total_cmp(&norm_zero(span[j])))
                .unwrap();
            let coord = |k: u32| {
                let [a, b, c] = tri(k);
                array(a + b + c)[axis]
            };
            ids.sort_unstable_by(|&a, &b| {
                norm_zero(coord(a))
                    .total_cmp(&norm_zero(coord(b)))
                    .then(a.cmp(&b))
            });
            let (a, b) = ids.split_at_mut(ids.len() / 2);
            self.build(a);
            self.build(b);
        }
        self.nodes[node].end = self.nodes.len() as u32;
    }
}
fn region(tri: [V; 3], n: V, p: V) -> (V, usize) {
    let mut best = f32::INFINITY;
    let mut out = (p, 6);
    let mut inside = true;
    for i in 0..3 {
        let a = tri[i];
        let b = tri[(i + 1) % 3];
        inside &= n.cross(b - a).dot(p - a) >= 0.;
        let q = rounded::closest(p, [a, b]);
        let d = (q - p).length_squared();
        if d < best {
            best = d;
            out = (
                q,
                if q == a {
                    i
                } else if q == b {
                    (i + 1) % 3
                } else {
                    3 + i
                },
            );
        }
    }
    if inside {
        (p - n * (p - tri[0]).dot(n), 6)
    } else {
        out
    }
}
pub(super) fn admits(m: &TriMesh3D, i: usize, feature: usize, q: V, n: V) -> bool {
    let support = |j: u32| {
        m.triangles[j as usize]
            .iter()
            .all(|&v| n.dot(m.vertices[v as usize] - q) <= 1e-5)
    };
    match feature {
        0..=2 => m.incident[m.triangles[i][feature] as usize]
            .iter()
            .all(|&j| support(j)),
        3..=5 => {
            let j = m.neighbors[i][feature - 3];
            j == END || support(j)
        }
        _ => true,
    }
}
pub(super) fn contact(
    g: &Geometry,
    m: &TriMesh3D,
    cluster: usize,
    other: &Geometry,
    (last, slop): (V, f32),
    s: &mut GeoScratch,
) -> Patch {
    let mut at = m.clusters[cluster] as usize;
    let end = m.nodes[at].end as usize;
    let (origin, normal) = m.plane(cluster);
    let n = g.vector(normal);
    let local = g.inverse_rotate(other.centre - g.centre);
    let height = (local - origin).dot(normal);
    // Sidedness is read at a point inside the shape, wherever its origin is.
    let inside = (g.inverse_rotate(other.interior() - g.centre) - origin).dot(normal);
    if inside < 0. && (inside < -slop || last.dot(n) <= 0.) {
        return Patch::default();
    }
    // Project the enclosing sphere onto the cluster plane before traversing its tree.
    let radius = other.reach(other.centre);
    let query = bounds(&[local - normal * height], radius + 1e-5);
    s.cluster.clear();
    let mut selected = n;
    let mut nearest = f32::INFINITY;
    let mut span: [Option<(f32, Witness)>; 2] = [None, None];
    while at < end {
        let node = &m.nodes[at];
        if !query.intersects(&Aabb {
            min: node.lo,
            max: node.hi,
        }) {
            at = node.end as usize;
            continue;
        }
        at += 1;
        if node.triangle == END {
            continue;
        }
        let i = node.triangle as usize;
        let ids = m.triangles[i];
        let tri = ids.map(|v| m.vertices[v as usize]);
        if matches!(other.kind, Kind::Round { .. }) {
            let (seg, r) = rounded::core(other);
            let seg = seg.map(|v| g.inverse_rotate(v - g.centre));
            let mut test = |p: V, q: V, feature: usize| {
                let delta = p - q;
                let dir = if feature == 6 || delta == V::ZERO {
                    normal
                } else {
                    delta.normalize_or_zero()
                };
                if dir.dot(normal) < 0. || !admits(m, i, feature, q, dir) {
                    return;
                }
                let gap = delta.dot(dir) - r;
                if gap < nearest {
                    nearest = gap;
                    selected = g.vector(dir);
                    s.cluster.clear();
                    s.cluster.push(Witness {
                        a: g.vertex(q),
                        b: g.vertex(p) - selected * r,
                        feature: [i as u32 * 7 + feature as u32, 0],
                    });
                }
            };
            for p in seg {
                let (q, f) = region(tri, normal, p);
                test(p, q, f)
            }
            let mut interval = [0., 1.];
            for j in 0..3 {
                let k = (j + 1) % 3;
                let edge = [tri[j], tri[k]];
                let inward = normal.cross(edge[1] - edge[0]);
                rounded::clip_interval(&mut interval, seg.map(|p| inward.dot(p - edge[0])));
                let (p, q) = rounded::segments(seg, edge);
                let feature = if q == edge[0] {
                    j
                } else if q == edge[1] {
                    k
                } else {
                    3 + j
                };
                test(p, q, feature);
            }
            let [lo, hi] = interval;
            if lo <= hi {
                let axis = seg[1] - seg[0];
                let p = seg[0] + axis * if axis.dot(normal) < 0. { hi } else { lo };
                test(p, p - normal * (p - tri[0]).dot(normal), 6);
                if rounded::face_parallel(axis, normal) {
                    // Each end passes the admission any feature passes.
                    let ends = interval.map(|t| {
                        let p = seg[0] + axis * t;
                        let q = p - normal * (p - tri[0]).dot(normal);
                        let (_, feature) = region(tri, normal, q);
                        let witness = Witness {
                            a: g.vertex(q),
                            b: g.vertex(p) - n * r,
                            feature: [i as u32 * 7 + feature as u32, 0],
                        };
                        let admitted = admits(m, i, feature, q, normal);
                        #[cfg(test)]
                        let admitted = admitted || s.span_admission_seed;
                        (t, witness, admitted)
                    });
                    let [lo, hi] = ends;
                    if lo.2 && span[0].is_none_or(|(t, _)| lo.0 < t) {
                        span[0] = Some((lo.0, lo.1));
                    }
                    if hi.2 && span[1].is_none_or(|(t, _)| hi.0 > t) {
                        span[1] = Some((hi.0, hi.1));
                    }
                }
            }
        } else {
            let inc = other.incident(n);
            s.clip.clear();
            s.clip
                .extend(other.face(inc).iter().map(|&id| other.point(id)));
            let world = tri.map(|p| g.vertex(p));
            for j in 0..3 {
                clip::plane(
                    &mut s.clip,
                    &mut s.buffer,
                    world[j],
                    n.cross(world[(j + 1) % 3] - world[j]),
                );
            }
            for &q in &s.clip {
                let p = q - n * (q - world[0]).dot(n);
                let mut feature = 6;
                for j in 0..3 {
                    let edge = world[(j + 1) % 3] - world[j];
                    if (p - world[j]).length_squared() < 1e-10 {
                        feature = j;
                        break;
                    }
                    if edge.cross(p - world[j]).length_squared() < 1e-10 * edge.length_squared() {
                        feature = 3 + j
                    }
                }
                s.cluster.push(Witness {
                    a: p,
                    b: q,
                    feature: [i as u32 * 7 + feature as u32, clip::feature(other, inc, q)],
                });
            }
        }
    }
    if let [Some((_, mut a)), Some((_, mut b))] = span {
        let depth = (a.b - a.a).dot(n).min((b.b - b.a).dot(n));
        if (b.a - a.a).length_squared() > 1e-10 && nearest >= depth - 1e-5 {
            a.feature[1] = rounded::SPAN_END;
            b.feature[1] = rounded::SPAN_END | 1;
            return Patch::two(n, [a, b]);
        }
    }
    clip::reduce(selected, &mut s.cluster)
}

impl TriMesh3D {
    /// Visits each triangle whose node meets the request, placed in binary64.
    /// A node's bound is taken in binary64 and widened by more than its
    /// rounding, so no node excludes a vertex it holds.
    pub(super) fn query_triangles(
        &self,
        geometry: &Geometry,
        at: Pose,
        request: Aabb,
        mut visit: impl FnMut([Point; 3]),
    ) {
        let frame = super::query_shapes::Frame::new(geometry, at);
        let (lo, hi) = (Point::from(request.min), Point::from(request.max));
        let mut at = 0;
        while at < self.nodes.len() {
            let node = &self.nodes[at];
            let (a, b) = (Point::from(node.lo), Point::from(node.hi));
            let centre = frame.place((a + b) * 0.5);
            let radius = frame.reach((b - a) * 0.5);
            let outside = (0..3).any(|i| {
                let slack = (centre.0[i].abs() + radius.0[i]) * 1e-12;
                centre.0[i] - radius.0[i] - slack > hi.0[i]
                    || centre.0[i] + radius.0[i] + slack < lo.0[i]
            });
            if outside {
                at = node.end as usize;
                continue;
            }
            at += 1;
            if node.triangle != END {
                let triangle = self.triangles[node.triangle as usize];
                visit(triangle.map(|i| frame.place(Point::from(self.vertices[i as usize]))));
            }
        }
    }
}
