//! Canonical 36-byte cluster vertices, cluster/LOD metadata, and checked `EXCM1`
//! binary codec (LLP 1183.029).

use core::fmt;
use exact_game_core::math::sqrt;

/// 8-byte magic header for Exact clustered mesh payloads.
pub const EXCM1_MAGIC: [u8; 8] = *b"EXCM1\0\0\0";

/// Current `EXCM1` format version.
pub const EXCM1_VERSION: u32 = 1;

/// Maximum allowed decoded `EXCM1` payload size (128 MiB).
pub const MAX_EXCM1_BYTES: u64 = 128 * 1024 * 1024;

/// Maximum LOD levels stored in a clustered mesh.
pub const MAX_LOD_LEVELS: usize = 4;

const HEADER_BYTES: usize = 32;
const VERTEX_BYTES: usize = 36;
const CLUSTER_BYTES: usize = 56;
const LOD_BYTES: usize = 12;

/// Canonical 36-byte cluster vertex matching `game/asset/src/model.rs`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct ClusterVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub colour: [u8; 4],
    pub uv: [f32; 2],
}

impl ClusterVertex {
    /// Lossless conversion from a 28-byte `Shape` vertex (default UV `[0.0, 0.0]`).
    pub const fn from_shape_vertex(pos: [f32; 3], normal: [f32; 3], colour: [u8; 4]) -> Self {
        Self {
            pos,
            normal,
            colour,
            uv: [0.0, 0.0],
        }
    }

    pub fn is_finite(&self) -> bool {
        self.pos.iter().all(|v| v.is_finite())
            && self.normal.iter().all(|v| v.is_finite())
            && self.uv.iter().all(|v| v.is_finite())
    }
}

/// Metadata for one meshlet cluster (`<= 64` vertices, `<= 124` triangles).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClusterDesc {
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: i32,
    pub vertex_count: u32,
    pub bound_center: [f32; 3],
    pub bound_radius: f32,
    /// Unit average CCW face normal for Kapoulkine perspective cone culling.
    pub cone_axis: [f32; 3],
    /// `sin(half_angle)`, or `1.0` when normal-cone culling is disabled.
    pub cone_cutoff: f32,
    pub lod_level: u32,
    pub lod_error: f32,
}

/// Contiguous range of clusters belonging to one LOD level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodRange {
    pub first_cluster: u32,
    pub cluster_count: u32,
    pub error: f32,
}

/// Complete offline-baked meshlet and QEM LOD mesh payload.
#[derive(Clone, Debug, PartialEq)]
pub struct ClusteredMesh {
    pub vertices: Vec<ClusterVertex>,
    pub indices: Vec<u32>,
    pub clusters: Vec<ClusterDesc>,
    pub lods: Vec<LodRange>,
}

/// Validation and codec errors for `game/clusters`.
#[derive(Clone, Debug, PartialEq)]
pub enum ClusterError {
    EmptyMesh,
    InvalidIndexCount(usize),
    IndexOutOfBounds {
        index: u32,
        vertex_count: usize,
    },
    NonFiniteData(&'static str),
    InvalidLodCount(u32),
    BaseVertexOverflow(usize),
    BadMagic,
    UnsupportedVersion(u32),
    NonZeroReserved(u32),
    PayloadTooLarge(u64),
    LengthMismatch {
        expected: u64,
        actual: usize,
    },
    InvalidClusterRange(usize),
    NonMonotonicLodError {
        lod: usize,
        prev: f32,
        curr: f32,
    },
    SphereEnclosureViolated {
        cluster: usize,
        dist: f32,
        radius: f32,
    },
    InvalidDimensions([u32; 2]),
}

impl fmt::Display for ClusterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyMesh => write!(f, "input mesh has no triangles"),
            Self::InvalidIndexCount(n) => {
                write!(f, "index count {n} is not a positive multiple of 3")
            }
            Self::IndexOutOfBounds {
                index,
                vertex_count,
            } => write!(f, "index {index} out of bounds for {vertex_count} vertices"),
            Self::NonFiniteData(what) => write!(f, "non-finite floating-point value in {what}"),
            Self::InvalidLodCount(n) => write!(f, "LOD count must be in 1..=4 (got {n})"),
            Self::BaseVertexOverflow(v) => write!(f, "base_vertex {v} overflows i32"),
            Self::BadMagic => write!(f, "invalid EXCM1 magic bytes"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported EXCM1 version {v}"),
            Self::NonZeroReserved(r) => write!(f, "non-zero EXCM1 reserved field {r}"),
            Self::PayloadTooLarge(n) => {
                write!(f, "EXCM1 payload size {n} exceeds limit {MAX_EXCM1_BYTES}")
            }
            Self::LengthMismatch { expected, actual } => {
                write!(
                    f,
                    "EXCM1 byte length mismatch: expected {expected}, got {actual}"
                )
            }
            Self::InvalidClusterRange(c) => write!(f, "invalid index/vertex range in cluster {c}"),
            Self::NonMonotonicLodError { lod, prev, curr } => {
                write!(f, "non-monotonic LOD {lod} error: {curr} < {prev}")
            }
            Self::SphereEnclosureViolated {
                cluster,
                dist,
                radius,
            } => write!(
                f,
                "cluster {cluster} vertex distance {dist} exceeds bound_radius {radius}"
            ),
            Self::InvalidDimensions(d) => write!(f, "invalid non-zero texture dimensions: {d:?}"),
        }
    }
}

impl std::error::Error for ClusterError {}

/// Validates all structural, finiteness, monotonicity, and bounding-sphere invariants.
pub fn validate_clustered_mesh(mesh: &ClusteredMesh) -> Result<(), ClusterError> {
    if mesh.lods.is_empty() || mesh.lods.len() > MAX_LOD_LEVELS {
        return Err(ClusterError::InvalidLodCount(mesh.lods.len() as u32));
    }
    if mesh.vertices.is_empty() || mesh.indices.is_empty() || mesh.clusters.is_empty() {
        return Err(ClusterError::EmptyMesh);
    }
    for v in &mesh.vertices {
        if !v.is_finite() {
            return Err(ClusterError::NonFiniteData("vertex"));
        }
    }
    let mut prev_err = 0.0_f32;
    let mut expected_cluster = 0u32;
    for (lod_idx, lod) in mesh.lods.iter().enumerate() {
        if !lod.error.is_finite() || lod.error < 0.0 {
            return Err(ClusterError::NonFiniteData("lod.error"));
        }
        if lod_idx == 0 && lod.error != 0.0 {
            return Err(ClusterError::NonMonotonicLodError {
                lod: 0,
                prev: 0.0,
                curr: lod.error,
            });
        }
        if lod.error < prev_err {
            return Err(ClusterError::NonMonotonicLodError {
                lod: lod_idx,
                prev: prev_err,
                curr: lod.error,
            });
        }
        prev_err = lod.error;
        if lod.first_cluster != expected_cluster || lod.cluster_count == 0 {
            return Err(ClusterError::InvalidClusterRange(lod_idx));
        }
        expected_cluster = expected_cluster
            .checked_add(lod.cluster_count)
            .ok_or(ClusterError::InvalidClusterRange(lod_idx))?;
    }
    if expected_cluster as usize != mesh.clusters.len() {
        return Err(ClusterError::InvalidClusterRange(mesh.clusters.len()));
    }

    for (ci, c) in mesh.clusters.iter().enumerate() {
        if !c.bound_center.iter().all(|v| v.is_finite())
            || !c.bound_radius.is_finite()
            || c.bound_radius < 0.0
            || !c.cone_axis.iter().all(|v| v.is_finite())
            || !c.cone_cutoff.is_finite()
            || !c.lod_error.is_finite()
            || c.lod_error < 0.0
        {
            return Err(ClusterError::NonFiniteData("cluster"));
        }
        if c.index_count == 0
            || c.index_count % 3 != 0
            || c.vertex_count == 0
            || c.base_vertex < 0
            || (c.lod_level as usize) >= mesh.lods.len()
        {
            return Err(ClusterError::InvalidClusterRange(ci));
        }
        let i_start = c.first_index as usize;
        let i_end = i_start
            .checked_add(c.index_count as usize)
            .ok_or(ClusterError::InvalidClusterRange(ci))?;
        if i_end > mesh.indices.len() {
            return Err(ClusterError::InvalidClusterRange(ci));
        }
        let v_base = c.base_vertex as usize;
        let v_end = v_base
            .checked_add(c.vertex_count as usize)
            .ok_or(ClusterError::InvalidClusterRange(ci))?;
        if v_end > mesh.vertices.len() {
            return Err(ClusterError::InvalidClusterRange(ci));
        }
        for &local_idx in &mesh.indices[i_start..i_end] {
            if local_idx >= c.vertex_count {
                return Err(ClusterError::IndexOutOfBounds {
                    index: local_idx,
                    vertex_count: c.vertex_count as usize,
                });
            }
            let p = mesh.vertices[v_base + local_idx as usize].pos;
            let dx = p[0] - c.bound_center[0];
            let dy = p[1] - c.bound_center[1];
            let dz = p[2] - c.bound_center[2];
            let dist = sqrt(dx * dx + dy * dy + dz * dz);
            if dist > c.bound_radius {
                return Err(ClusterError::SphereEnclosureViolated {
                    cluster: ci,
                    dist,
                    radius: c.bound_radius,
                });
            }
        }
    }
    Ok(())
}

fn checked_payload_bytes(
    v_count: u32,
    i_count: u32,
    c_count: u32,
    l_count: u32,
) -> Result<u64, ClusterError> {
    let v_bytes = (v_count as u64)
        .checked_mul(VERTEX_BYTES as u64)
        .ok_or(ClusterError::PayloadTooLarge(u64::MAX))?;
    let i_bytes = (i_count as u64)
        .checked_mul(4)
        .ok_or(ClusterError::PayloadTooLarge(u64::MAX))?;
    let c_bytes = (c_count as u64)
        .checked_mul(CLUSTER_BYTES as u64)
        .ok_or(ClusterError::PayloadTooLarge(u64::MAX))?;
    let l_bytes = (l_count as u64)
        .checked_mul(LOD_BYTES as u64)
        .ok_or(ClusterError::PayloadTooLarge(u64::MAX))?;
    let total = (HEADER_BYTES as u64)
        .checked_add(v_bytes)
        .and_then(|n| n.checked_add(i_bytes))
        .and_then(|n| n.checked_add(c_bytes))
        .and_then(|n| n.checked_add(l_bytes))
        .ok_or(ClusterError::PayloadTooLarge(u64::MAX))?;
    if total > MAX_EXCM1_BYTES {
        return Err(ClusterError::PayloadTooLarge(total));
    }
    Ok(total)
}

/// Encodes a validated [`ClusteredMesh`] into the deterministic `EXCM1` binary format.
pub fn encode_excm1(mesh: &ClusteredMesh) -> Result<Vec<u8>, ClusterError> {
    validate_clustered_mesh(mesh)?;
    let v_count =
        u32::try_from(mesh.vertices.len()).map_err(|_| ClusterError::PayloadTooLarge(u64::MAX))?;
    let i_count =
        u32::try_from(mesh.indices.len()).map_err(|_| ClusterError::PayloadTooLarge(u64::MAX))?;
    let c_count =
        u32::try_from(mesh.clusters.len()).map_err(|_| ClusterError::PayloadTooLarge(u64::MAX))?;
    let l_count =
        u32::try_from(mesh.lods.len()).map_err(|_| ClusterError::PayloadTooLarge(u64::MAX))?;
    let total = checked_payload_bytes(v_count, i_count, c_count, l_count)?;

    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(&EXCM1_MAGIC);
    out.extend_from_slice(&EXCM1_VERSION.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&v_count.to_le_bytes());
    out.extend_from_slice(&i_count.to_le_bytes());
    out.extend_from_slice(&c_count.to_le_bytes());
    out.extend_from_slice(&l_count.to_le_bytes());

    for v in &mesh.vertices {
        for f in v.pos {
            out.extend_from_slice(&f.to_le_bytes());
        }
        for f in v.normal {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&v.colour);
        for f in v.uv {
            out.extend_from_slice(&f.to_le_bytes());
        }
    }
    for &idx in &mesh.indices {
        out.extend_from_slice(&idx.to_le_bytes());
    }
    for c in &mesh.clusters {
        out.extend_from_slice(&c.first_index.to_le_bytes());
        out.extend_from_slice(&c.index_count.to_le_bytes());
        out.extend_from_slice(&c.base_vertex.to_le_bytes());
        out.extend_from_slice(&c.vertex_count.to_le_bytes());
        for f in c.bound_center {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&c.bound_radius.to_le_bytes());
        for f in c.cone_axis {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&c.cone_cutoff.to_le_bytes());
        out.extend_from_slice(&c.lod_level.to_le_bytes());
        out.extend_from_slice(&c.lod_error.to_le_bytes());
    }
    for l in &mesh.lods {
        out.extend_from_slice(&l.first_cluster.to_le_bytes());
        out.extend_from_slice(&l.cluster_count.to_le_bytes());
        out.extend_from_slice(&l.error.to_le_bytes());
    }
    debug_assert_eq!(out.len() as u64, total);
    Ok(out)
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], ClusterError> {
        let end = self
            .pos
            .checked_add(N)
            .ok_or(ClusterError::LengthMismatch {
                expected: u64::MAX,
                actual: self.bytes.len(),
            })?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or(ClusterError::LengthMismatch {
                expected: end as u64,
                actual: self.bytes.len(),
            })?;
        self.pos = end;
        let mut arr = [0u8; N];
        arr.copy_from_slice(slice);
        Ok(arr)
    }
    fn u32(&mut self) -> Result<u32, ClusterError> {
        Ok(u32::from_le_bytes(self.take::<4>()?))
    }
    fn i32(&mut self) -> Result<i32, ClusterError> {
        Ok(i32::from_le_bytes(self.take::<4>()?))
    }
    fn f32(&mut self) -> Result<f32, ClusterError> {
        Ok(f32::from_le_bytes(self.take::<4>()?))
    }
}

/// Decodes and validates an `EXCM1` binary payload, checking all sizes before allocation.
pub fn decode_excm1(bytes: &[u8]) -> Result<ClusteredMesh, ClusterError> {
    if bytes.len() < HEADER_BYTES {
        return Err(ClusterError::LengthMismatch {
            expected: HEADER_BYTES as u64,
            actual: bytes.len(),
        });
    }
    let mut r = Cursor { bytes, pos: 0 };
    if r.take::<8>()? != EXCM1_MAGIC {
        return Err(ClusterError::BadMagic);
    }
    let version = r.u32()?;
    if version != EXCM1_VERSION {
        return Err(ClusterError::UnsupportedVersion(version));
    }
    let reserved = r.u32()?;
    if reserved != 0 {
        return Err(ClusterError::NonZeroReserved(reserved));
    }
    let v_count = r.u32()?;
    let i_count = r.u32()?;
    let c_count = r.u32()?;
    let l_count = r.u32()?;
    if l_count == 0 || (l_count as usize) > MAX_LOD_LEVELS {
        return Err(ClusterError::InvalidLodCount(l_count));
    }
    let expected = checked_payload_bytes(v_count, i_count, c_count, l_count)?;
    if bytes.len() as u64 != expected {
        return Err(ClusterError::LengthMismatch {
            expected,
            actual: bytes.len(),
        });
    }

    let mut vertices = Vec::with_capacity(v_count as usize);
    for _ in 0..v_count {
        let pos = [r.f32()?, r.f32()?, r.f32()?];
        let normal = [r.f32()?, r.f32()?, r.f32()?];
        let colour = r.take::<4>()?;
        let uv = [r.f32()?, r.f32()?];
        vertices.push(ClusterVertex {
            pos,
            normal,
            colour,
            uv,
        });
    }
    let mut indices = Vec::with_capacity(i_count as usize);
    for _ in 0..i_count {
        indices.push(r.u32()?);
    }
    let mut clusters = Vec::with_capacity(c_count as usize);
    for _ in 0..c_count {
        clusters.push(ClusterDesc {
            first_index: r.u32()?,
            index_count: r.u32()?,
            base_vertex: r.i32()?,
            vertex_count: r.u32()?,
            bound_center: [r.f32()?, r.f32()?, r.f32()?],
            bound_radius: r.f32()?,
            cone_axis: [r.f32()?, r.f32()?, r.f32()?],
            cone_cutoff: r.f32()?,
            lod_level: r.u32()?,
            lod_error: r.f32()?,
        });
    }
    let mut lods = Vec::with_capacity(l_count as usize);
    for _ in 0..l_count {
        lods.push(LodRange {
            first_cluster: r.u32()?,
            cluster_count: r.u32()?,
            error: r.f32()?,
        });
    }
    let mesh = ClusteredMesh {
        vertices,
        indices,
        clusters,
        lods,
    };
    validate_clustered_mesh(&mesh)?;
    Ok(mesh)
}
