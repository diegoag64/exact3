//! Deterministic offline meshlet partitioner (`<= 64` verts, `<= 124` tris) and
//! `Vec`-heap QEM LOD chain builder (LLP 1183.029).

use crate::codec::{
    validate_clustered_mesh, ClusterDesc, ClusterError, ClusterVertex, ClusteredMesh, LodRange,
    MAX_LOD_LEVELS,
};
use exact_game_core::math::{acos, sin, sqrt};

/// Maximum unique vertices per meshlet cluster.
pub const MAX_CLUSTER_VERTS: usize = 64;

/// Maximum triangles per meshlet cluster.
pub const MAX_CLUSTER_TRIS: usize = 124;

/// Options controlling offline meshlet partitioning and QEM LOD generation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuildOptions {
    /// Maximum LOD levels (`1..=4`). Generation stops early if no valid collapse
    /// reduces triangle count further.
    pub max_lods: u32,
    /// When true, normal-cone culling is disabled (`cone_cutoff = 1.0`) for every cluster.
    pub double_sided: bool,
    /// Target triangle-count multiplier between successive LODs (e.g., `0.5`).
    pub lod_ratio: f32,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            max_lods: 4,
            double_sided: false,
            lod_ratio: 0.5,
        }
    }
}

/// Builds a deterministic [`ClusteredMesh`] with 1..=4 QEM LOD levels and
/// compacted per-meshlet local vertex slices.
pub fn build_clustered_mesh(
    vertices: &[ClusterVertex],
    indices: &[u32],
    options: BuildOptions,
) -> Result<ClusteredMesh, ClusterError> {
    if options.max_lods == 0 || (options.max_lods as usize) > MAX_LOD_LEVELS {
        return Err(ClusterError::InvalidLodCount(options.max_lods));
    }
    if vertices.is_empty() || indices.is_empty() {
        return Err(ClusterError::EmptyMesh);
    }
    if !indices.len().is_multiple_of(3) {
        return Err(ClusterError::InvalidIndexCount(indices.len()));
    }
    for v in vertices {
        if !v.is_finite() {
            return Err(ClusterError::NonFiniteData("vertex"));
        }
    }
    for &idx in indices {
        if (idx as usize) >= vertices.len() {
            return Err(ClusterError::IndexOutOfBounds {
                index: idx,
                vertex_count: vertices.len(),
            });
        }
    }

    let mut out_vertices = Vec::new();
    let mut out_indices = Vec::new();
    let mut out_clusters = Vec::new();
    let mut out_lods = Vec::new();

    let mut cur_verts = vertices.to_vec();
    let mut cur_tris: Vec<[u32; 3]> = indices
        .chunks_exact(3)
        .map(|t| [t[0], t[1], t[2]])
        .collect();
    let mut cumulative_error = 0.0_f32;

    for lod_level in 0..options.max_lods {
        let first_cluster = out_clusters.len() as u32;
        pack_lod_meshlets(
            &cur_verts,
            &cur_tris,
            lod_level,
            cumulative_error,
            options.double_sided,
            &mut out_vertices,
            &mut out_indices,
            &mut out_clusters,
        )?;
        let cluster_count = out_clusters.len() as u32 - first_cluster;
        out_lods.push(LodRange {
            first_cluster,
            cluster_count,
            error: cumulative_error,
        });

        if lod_level + 1 >= options.max_lods || cur_tris.len() <= 4 {
            break;
        }
        let ratio = if options.lod_ratio.is_finite() {
            options.lod_ratio.clamp(0.1, 0.9)
        } else {
            0.5
        };
        let target_tris = ((cur_tris.len() as f32 * ratio) as usize).max(1);
        let Some((next_verts, next_tris, step_err)) =
            simplify_qem(&cur_verts, &cur_tris, target_tris)
        else {
            break;
        };
        if next_tris.is_empty() || next_tris.len() >= cur_tris.len() {
            break;
        }
        cumulative_error = cumulative_error.max(step_err);
        cur_verts = next_verts;
        cur_tris = next_tris;
    }

    let mesh = ClusteredMesh {
        vertices: out_vertices,
        indices: out_indices,
        clusters: out_clusters,
        lods: out_lods,
    };
    validate_clustered_mesh(&mesh)?;
    Ok(mesh)
}

fn expand_bits_10(v: u32) -> u32 {
    let mut x = v & 0x3ff;
    x = (x | (x << 16)) & 0x0300_00ff;
    x = (x | (x << 8)) & 0x0300_f00f;
    x = (x | (x << 4)) & 0x030c_30c3;
    x = (x | (x << 2)) & 0x0924_9249;
    x
}

fn morton_3d(nx: f64, ny: f64, nz: f64) -> u32 {
    let q = |v: f64| -> u32 { (v.clamp(0.0, 1.0) * 1023.0) as u32 };
    expand_bits_10(q(nx)) | (expand_bits_10(q(ny)) << 1) | (expand_bits_10(q(nz)) << 2)
}

#[allow(clippy::too_many_arguments)]
fn pack_lod_meshlets(
    verts: &[ClusterVertex],
    tris: &[[u32; 3]],
    lod_level: u32,
    lod_error: f32,
    double_sided: bool,
    out_verts: &mut Vec<ClusterVertex>,
    out_indices: &mut Vec<u32>,
    out_clusters: &mut Vec<ClusterDesc>,
) -> Result<(), ClusterError> {
    let mut min_p = [f64::INFINITY; 3];
    let mut max_p = [f64::NEG_INFINITY; 3];
    for t in tris {
        for &vi in t {
            let p = verts[vi as usize].pos;
            for k in 0..3 {
                let d = p[k] as f64;
                if d < min_p[k] {
                    min_p[k] = d;
                }
                if d > max_p[k] {
                    max_p[k] = d;
                }
            }
        }
    }
    let ext = [
        max_p[0] - min_p[0],
        max_p[1] - min_p[1],
        max_p[2] - min_p[2],
    ];

    let mut order: Vec<(u32, usize)> = tris
        .iter()
        .enumerate()
        .map(|(ti, t)| {
            let mut c = [0.0_f64; 3];
            for &vi in t {
                let p = verts[vi as usize].pos;
                c[0] += p[0] as f64;
                c[1] += p[1] as f64;
                c[2] += p[2] as f64;
            }
            let norm = |k: usize| -> f64 {
                if ext[k] == 0.0 {
                    0.0
                } else {
                    (c[k] / 3.0 - min_p[k]) / ext[k]
                }
            };
            (morton_3d(norm(0), norm(1), norm(2)), ti)
        })
        .collect();
    order.sort_unstable();

    let mut global_to_local = vec![u32::MAX; verts.len()];
    let mut local_verts: Vec<u32> = Vec::with_capacity(MAX_CLUSTER_VERTS);
    let mut local_tris: Vec<[u32; 3]> = Vec::with_capacity(MAX_CLUSTER_TRIS);

    let flush = |local_verts: &mut Vec<u32>,
                 local_tris: &mut Vec<[u32; 3]>,
                 global_to_local: &mut [u32],
                 out_verts: &mut Vec<ClusterVertex>,
                 out_indices: &mut Vec<u32>,
                 out_clusters: &mut Vec<ClusterDesc>|
     -> Result<(), ClusterError> {
        if local_tris.is_empty() {
            return Ok(());
        }
        let base_vertex = i32::try_from(out_verts.len())
            .map_err(|_| ClusterError::BaseVertexOverflow(out_verts.len()))?;
        let first_index = out_indices.len() as u32;
        let v_start = out_verts.len();
        for &g in local_verts.iter() {
            out_verts.push(verts[g as usize]);
            global_to_local[g as usize] = u32::MAX;
        }
        for t in local_tris.iter() {
            out_indices.extend_from_slice(t);
        }
        let slice = &out_verts[v_start..];
        let (bound_center, bound_radius) = compute_bounding_sphere(slice);
        let (cone_axis, cone_cutoff) = compute_normal_cone(slice, local_tris, double_sided);
        out_clusters.push(ClusterDesc {
            first_index,
            index_count: (local_tris.len() * 3) as u32,
            base_vertex,
            vertex_count: local_verts.len() as u32,
            bound_center,
            bound_radius,
            cone_axis,
            cone_cutoff,
            lod_level,
            lod_error,
        });
        local_verts.clear();
        local_tris.clear();
        Ok(())
    };

    for &(_, ti) in &order {
        let t = tris[ti];
        let mut needed = 0usize;
        for (i, &vi) in t.iter().enumerate() {
            if global_to_local[vi as usize] == u32::MAX && !t[..i].contains(&vi) {
                needed += 1;
            }
        }
        if local_tris.len() >= MAX_CLUSTER_TRIS || local_verts.len() + needed > MAX_CLUSTER_VERTS {
            flush(
                &mut local_verts,
                &mut local_tris,
                &mut global_to_local,
                out_verts,
                out_indices,
                out_clusters,
            )?;
        }
        let mut lt = [0u32; 3];
        for k in 0..3 {
            let g = t[k] as usize;
            let mut l = global_to_local[g];
            if l == u32::MAX {
                l = local_verts.len() as u32;
                global_to_local[g] = l;
                local_verts.push(t[k]);
            }
            lt[k] = l;
        }
        local_tris.push(lt);
    }
    flush(
        &mut local_verts,
        &mut local_tris,
        &mut global_to_local,
        out_verts,
        out_indices,
        out_clusters,
    )
}

fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    sqrt(dx * dx + dy * dy + dz * dz)
}

/// Ritter + farthest-point bounding sphere, inflated by `1 + 4 * EPSILON` for strict enclosure.
fn compute_bounding_sphere(verts: &[ClusterVertex]) -> ([f32; 3], f32) {
    let p0 = verts[0].pos;
    let mut a = p0;
    let mut best_d = -1.0_f32;
    for v in verts {
        let d = dist3(p0, v.pos);
        if d > best_d {
            best_d = d;
            a = v.pos;
        }
    }
    let mut b = a;
    best_d = -1.0;
    for v in verts {
        let d = dist3(a, v.pos);
        if d > best_d {
            best_d = d;
            b = v.pos;
        }
    }
    let mut center = [
        0.5 * (a[0] + b[0]),
        0.5 * (a[1] + b[1]),
        0.5 * (a[2] + b[2]),
    ];
    let mut radius = 0.5 * dist3(a, b);
    for v in verts {
        let d = dist3(center, v.pos);
        if d > radius {
            let new_r = 0.5 * (radius + d);
            let k = (new_r - radius) / d;
            center[0] += (v.pos[0] - center[0]) * k;
            center[1] += (v.pos[1] - center[1]) * k;
            center[2] += (v.pos[2] - center[2]) * k;
            radius = new_r;
        }
    }
    let mut max_d = 0.0_f32;
    for v in verts {
        let d = dist3(center, v.pos);
        if d > max_d {
            max_d = d;
        }
    }
    let inflated = if max_d == 0.0 {
        0.0
    } else {
        max_d * (1.0 + 4.0 * f32::EPSILON)
    };
    (center, inflated)
}

fn face_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Option<[f32; 3]> {
    let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        e1[1] * e2[2] - e1[2] * e2[1],
        e1[2] * e2[0] - e1[0] * e2[2],
        e1[0] * e2[1] - e1[1] * e2[0],
    ];
    let len_sq = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
    if len_sq <= 1e-12 || !len_sq.is_finite() {
        return None;
    }
    let inv = 1.0 / sqrt(len_sq);
    Some([n[0] * inv, n[1] * inv, n[2] * inv])
}

/// Computes Kapoulkine perspective cone `(cone_axis, cone_cutoff = sin(half_angle))`.
fn compute_normal_cone(
    verts: &[ClusterVertex],
    tris: &[[u32; 3]],
    double_sided: bool,
) -> ([f32; 3], f32) {
    if double_sided || tris.is_empty() {
        return ([0.0, 0.0, 0.0], 1.0);
    }
    let mut normals = Vec::with_capacity(tris.len());
    let mut sum = [0.0_f32; 3];
    for t in tris {
        let Some(n) = face_normal(
            verts[t[0] as usize].pos,
            verts[t[1] as usize].pos,
            verts[t[2] as usize].pos,
        ) else {
            return ([0.0, 0.0, 0.0], 1.0);
        };
        sum[0] += n[0];
        sum[1] += n[1];
        sum[2] += n[2];
        normals.push(n);
    }
    let len_sq = sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2];
    if len_sq <= 1e-12 || !len_sq.is_finite() {
        return ([0.0, 0.0, 0.0], 1.0);
    }
    let inv = 1.0 / sqrt(len_sq);
    let axis = [sum[0] * inv, sum[1] * inv, sum[2] * inv];
    let mut min_dot = 1.0_f32;
    for n in &normals {
        let d = axis[0] * n[0] + axis[1] * n[1] + axis[2] * n[2];
        if d < min_dot {
            min_dot = d;
        }
    }
    if min_dot <= 0.0 {
        return ([0.0, 0.0, 0.0], 1.0);
    }
    let half_angle = acos(min_dot.clamp(-1.0, 1.0));
    let cutoff = sin(half_angle).clamp(0.0, 1.0);
    (axis, cutoff)
}

// --- Deterministic Vec-heap QEM simplifier (zero HashMap / BTreeMap) ---

#[derive(Clone, Copy, Default)]
struct Quadric([f64; 10]);

impl Quadric {
    fn from_plane(a: f64, b: f64, c: f64, d: f64) -> Self {
        Self([
            a * a,
            a * b,
            a * c,
            a * d,
            b * b,
            b * c,
            b * d,
            c * c,
            c * d,
            d * d,
        ])
    }

    fn add(self, o: Self) -> Self {
        let mut q = [0.0; 10];
        for (slot, (a, b)) in q.iter_mut().zip(self.0.iter().zip(o.0.iter())) {
            *slot = a + b;
        }
        Self(q)
    }

    fn evaluate(&self, p: [f64; 3]) -> f64 {
        let q = &self.0;
        let [x, y, z] = p;
        let v = q[0] * x * x
            + 2.0 * q[1] * x * y
            + 2.0 * q[2] * x * z
            + 2.0 * q[3] * x
            + q[4] * y * y
            + 2.0 * q[5] * y * z
            + 2.0 * q[6] * y
            + q[7] * z * z
            + 2.0 * q[8] * z
            + q[9];
        if v > 0.0 {
            v
        } else {
            0.0
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct HeapEntry {
    cost_bits: u64,
    u: u32,
    v: u32,
    gen_u: u32,
    gen_v: u32,
}

struct MinHeap {
    data: Vec<HeapEntry>,
}

impl MinHeap {
    fn new() -> Self {
        Self { data: Vec::new() }
    }
    fn push(&mut self, item: HeapEntry) {
        self.data.push(item);
        let mut i = self.data.len() - 1;
        while i > 0 {
            let parent = (i - 1) / 2;
            if self.data[i] < self.data[parent] {
                self.data.swap(i, parent);
                i = parent;
            } else {
                break;
            }
        }
    }
    fn pop(&mut self) -> Option<HeapEntry> {
        if self.data.is_empty() {
            return None;
        }
        let last = self.data.len() - 1;
        self.data.swap(0, last);
        let res = self.data.pop();
        let mut i = 0;
        let n = self.data.len();
        loop {
            let l = 2 * i + 1;
            let r = 2 * i + 2;
            let mut smallest = i;
            if l < n && self.data[l] < self.data[smallest] {
                smallest = l;
            }
            if r < n && self.data[r] < self.data[smallest] {
                smallest = r;
            }
            if smallest == i {
                break;
            }
            self.data.swap(i, smallest);
            i = smallest;
        }
        res
    }
}

fn f64_to_ordered_bits(v: f64) -> u64 {
    let clamped = if v.is_finite() && v >= 0.0 {
        v
    } else {
        f64::MAX
    };
    clamped.to_bits()
}

fn best_collapse_vertex(a: ClusterVertex, b: ClusterVertex, q: &Quadric) -> (ClusterVertex, f64) {
    let pa = [a.pos[0] as f64, a.pos[1] as f64, a.pos[2] as f64];
    let pb = [b.pos[0] as f64, b.pos[1] as f64, b.pos[2] as f64];
    let pm = [
        0.5 * (pa[0] + pb[0]),
        0.5 * (pa[1] + pb[1]),
        0.5 * (pa[2] + pb[2]),
    ];
    let ea = q.evaluate(pa);
    let eb = q.evaluate(pb);
    let em = q.evaluate(pm);
    if em <= ea && em <= eb {
        let mut n = [
            a.normal[0] + b.normal[0],
            a.normal[1] + b.normal[1],
            a.normal[2] + b.normal[2],
        ];
        let nl = sqrt(n[0] * n[0] + n[1] * n[1] + n[2] * n[2]);
        if nl > 1e-6 {
            n = [n[0] / nl, n[1] / nl, n[2] / nl];
        } else {
            n = a.normal;
        }
        let col = [
            ((a.colour[0] as u16 + b.colour[0] as u16) / 2) as u8,
            ((a.colour[1] as u16 + b.colour[1] as u16) / 2) as u8,
            ((a.colour[2] as u16 + b.colour[2] as u16) / 2) as u8,
            ((a.colour[3] as u16 + b.colour[3] as u16) / 2) as u8,
        ];
        (
            ClusterVertex {
                pos: [pm[0] as f32, pm[1] as f32, pm[2] as f32],
                normal: n,
                colour: col,
                uv: [0.5 * (a.uv[0] + b.uv[0]), 0.5 * (a.uv[1] + b.uv[1])],
            },
            em,
        )
    } else if ea <= eb {
        (a, ea)
    } else {
        (b, eb)
    }
}

fn simplify_qem(
    verts: &[ClusterVertex],
    tris: &[[u32; 3]],
    target_tris: usize,
) -> Option<(Vec<ClusterVertex>, Vec<[u32; 3]>, f32)> {
    let v_count = verts.len();
    let mut locked = vec![false; v_count];

    // 1. Lock attribute-seam vertices (same exact position, differing attributes).
    let mut pos_order: Vec<([u32; 3], usize)> = verts
        .iter()
        .enumerate()
        .map(|(i, v)| {
            (
                [v.pos[0].to_bits(), v.pos[1].to_bits(), v.pos[2].to_bits()],
                i,
            )
        })
        .collect();
    pos_order.sort_unstable();
    let mut start = 0;
    while start < pos_order.len() {
        let mut end = start + 1;
        while end < pos_order.len() && pos_order[end].0 == pos_order[start].0 {
            end += 1;
        }
        if end - start > 1 {
            let first = verts[pos_order[start].1];
            let mut differs = false;
            for &(_, idx) in &pos_order[start + 1..end] {
                if verts[idx] != first {
                    differs = true;
                    break;
                }
            }
            if differs {
                for &(_, idx) in &pos_order[start..end] {
                    locked[idx] = true;
                }
            }
        }
        start = end;
    }

    // 2. Collect undirected edges and lock boundary vertices (edge count == 1).
    let mut all_edges: Vec<(u32, u32)> = Vec::with_capacity(tris.len() * 3);
    for t in tris {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if a != b {
                all_edges.push(if a < b { (a, b) } else { (b, a) });
            }
        }
    }
    all_edges.sort_unstable();
    let mut unique_edges: Vec<(u32, u32)> = Vec::new();
    let mut ei = 0;
    while ei < all_edges.len() {
        let e = all_edges[ei];
        let mut count = 1usize;
        while ei + count < all_edges.len() && all_edges[ei + count] == e {
            count += 1;
        }
        if count == 1 {
            locked[e.0 as usize] = true;
            locked[e.1 as usize] = true;
        }
        unique_edges.push(e);
        ei += count;
    }

    // 3. Build per-vertex quadrics and vertex->triangle adjacency.
    let mut quadrics = vec![Quadric::default(); v_count];
    let mut vert_tris: Vec<Vec<usize>> = vec![Vec::new(); v_count];
    for (ti, t) in tris.iter().enumerate() {
        for &vi in t {
            vert_tris[vi as usize].push(ti);
        }
        let a = verts[t[0] as usize].pos;
        let b = verts[t[1] as usize].pos;
        let c = verts[t[2] as usize].pos;
        if let Some(n) = face_normal(a, b, c) {
            let (nx, ny, nz) = (n[0] as f64, n[1] as f64, n[2] as f64);
            let d = -(nx * a[0] as f64 + ny * a[1] as f64 + nz * a[2] as f64);
            let q = Quadric::from_plane(nx, ny, nz, d);
            for &vi in t {
                quadrics[vi as usize] = quadrics[vi as usize].add(q);
            }
        }
    }

    let mut cur_verts = verts.to_vec();
    let mut cur_tris = tris.to_vec();
    let mut tri_alive = vec![true; tris.len()];
    let mut vert_alive = vec![true; v_count];
    let mut vert_gen = vec![0u32; v_count];
    let mut live_tris = tris.len();
    let mut max_err_sq = 0.0_f64;

    let mut heap = MinHeap::new();
    for &(u, v) in &unique_edges {
        if !locked[u as usize] && !locked[v as usize] {
            let q = quadrics[u as usize].add(quadrics[v as usize]);
            let (_, err) = best_collapse_vertex(cur_verts[u as usize], cur_verts[v as usize], &q);
            heap.push(HeapEntry {
                cost_bits: f64_to_ordered_bits(err),
                u,
                v,
                gen_u: 0,
                gen_v: 0,
            });
        }
    }

    let mut collapsed_any = false;
    while live_tris > target_tris {
        let Some(entry) = heap.pop() else {
            break;
        };
        let u = entry.u as usize;
        let v = entry.v as usize;
        if !vert_alive[u]
            || !vert_alive[v]
            || locked[u]
            || locked[v]
            || vert_gen[u] != entry.gen_u
            || vert_gen[v] != entry.gen_v
        {
            continue;
        }
        let q = quadrics[u].add(quadrics[v]);
        let (new_v, err_sq) = best_collapse_vertex(cur_verts[u], cur_verts[v], &q);

        // Reject any collapse that flips a surviving incident triangle's normal.
        let mut flipped = false;
        let mut shares_tri = false;
        for &ti in vert_tris[u].iter().chain(vert_tris[v].iter()) {
            if !tri_alive[ti] {
                continue;
            }
            let t = cur_tris[ti];
            let has_u = t.contains(&(u as u32));
            let has_v = t.contains(&(v as u32));
            if has_u && has_v {
                shares_tri = true;
                continue;
            }
            let old_n = face_normal(
                cur_verts[t[0] as usize].pos,
                cur_verts[t[1] as usize].pos,
                cur_verts[t[2] as usize].pos,
            );
            let p_at = |vi: u32| -> [f32; 3] {
                if vi as usize == u || vi as usize == v {
                    new_v.pos
                } else {
                    cur_verts[vi as usize].pos
                }
            };
            let new_n = face_normal(p_at(t[0]), p_at(t[1]), p_at(t[2]));
            match (old_n, new_n) {
                (Some(on), Some(nn)) => {
                    let dot = on[0] * nn[0] + on[1] * nn[1] + on[2] * nn[2];
                    if dot <= 0.0 {
                        flipped = true;
                        break;
                    }
                }
                _ => {
                    flipped = true;
                    break;
                }
            }
        }
        if flipped || !shares_tri {
            continue;
        }

        // Commit collapse v -> u.
        cur_verts[u] = new_v;
        quadrics[u] = q;
        vert_alive[v] = false;
        vert_gen[u] = vert_gen[u].wrapping_add(1);
        collapsed_any = true;
        if err_sq > max_err_sq {
            max_err_sq = err_sq;
        }

        let moved_tris = core::mem::take(&mut vert_tris[v]);
        for ti in moved_tris {
            if !tri_alive[ti] {
                continue;
            }
            let t = &mut cur_tris[ti];
            for vi in t.iter_mut() {
                if *vi == v as u32 {
                    *vi = u as u32;
                }
            }
            if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                tri_alive[ti] = false;
                live_tris -= 1;
            } else {
                vert_tris[u].push(ti);
            }
        }

        // Push updated candidate edges incident to u in deterministic order.
        let mut neighbors: Vec<u32> = Vec::new();
        for &ti in &vert_tris[u] {
            if !tri_alive[ti] {
                continue;
            }
            for &vi in &cur_tris[ti] {
                if vi != u as u32 && vert_alive[vi as usize] && !locked[vi as usize] {
                    neighbors.push(vi);
                }
            }
        }
        neighbors.sort_unstable();
        neighbors.dedup();
        for nb in neighbors {
            let (a, b) = if (u as u32) < nb {
                (u as u32, nb)
            } else {
                (nb, u as u32)
            };
            let eq = quadrics[a as usize].add(quadrics[b as usize]);
            let (_, err) = best_collapse_vertex(cur_verts[a as usize], cur_verts[b as usize], &eq);
            heap.push(HeapEntry {
                cost_bits: f64_to_ordered_bits(err),
                u: a,
                v: b,
                gen_u: vert_gen[a as usize],
                gen_v: vert_gen[b as usize],
            });
        }
    }

    if !collapsed_any || live_tris == 0 {
        return None;
    }

    // Compact live vertices and triangles deterministically.
    let mut remap = vec![u32::MAX; v_count];
    let mut next_verts = Vec::new();
    let mut next_tris = Vec::with_capacity(live_tris);
    for (ti, &alive) in tri_alive.iter().enumerate() {
        if !alive {
            continue;
        }
        let mut nt = [0u32; 3];
        for k in 0..3 {
            let old = cur_tris[ti][k] as usize;
            let mut r = remap[old];
            if r == u32::MAX {
                r = next_verts.len() as u32;
                remap[old] = r;
                next_verts.push(cur_verts[old]);
            }
            nt[k] = r;
        }
        next_tris.push(nt);
    }
    Some((next_verts, next_tris, sqrt(max_err_sq as f32)))
}
