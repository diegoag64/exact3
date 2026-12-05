//! GPU-driven frustum, Kapoulkine perspective cone, and reverse-Z 4-corner Hi-Z
//! indirect culling pass plus exact CPU oracle (`cpu_cull_reference`) (LLP 1183.029).

use crate::codec::ClusterDesc;
use crate::hiz::{hiz_mip_count, hiz_mip_size};
use exact_game_core::math::{ceil, log2, sqrt};
use exact_gpu_device::{
    BindGroup, BindGroupLayout, Binding, BindingKind, BindingLayout, BindingResource, Buffer,
    BufferDesc, BufferUsage, ByteRange, Capabilities, Command, ComputePassDesc, ComputePipeline,
    ComputePipelineDesc, Handle, Kind, PipelineLayout, ShaderModule, Stages, TextureView,
};

/// Compute entry point for [`CULL_SHADER`].
pub const CULL_ENTRY: &str = "cull_clusters";

/// 1D compute workgroup size (`64`) for cluster culling.
pub const CULL_WORKGROUP_SIZE: u32 = 64;

/// Output mode for GPU cluster culling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CullMode {
    /// Primary portable path: writes one `DrawIndexedIndirectArgs` per input slot,
    /// setting `instance_count = 0` for culled clusters (deterministic slot order).
    FixedSlot = 0,
    /// Opt-in compacted path: atomically increments `draw_count` and appends only
    /// visible draws for readback audits and future `MultiDrawIndexedIndirectCount`.
    Compacted = 1,
}

/// 20-byte `DrawIndexedIndirect` command payload matching WebGPU / `exact-gpu-device`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DrawIndexedIndirectArgs {
    pub index_count: u32,
    pub instance_count: u32,
    pub first_index: u32,
    pub base_vertex: i32,
    pub first_instance: u32,
}

impl DrawIndexedIndirectArgs {
    pub const BYTE_SIZE: usize = 20;

    pub fn from_le_bytes(b: &[u8]) -> Option<Self> {
        if b.len() < Self::BYTE_SIZE {
            return None;
        }
        Some(Self {
            index_count: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            instance_count: u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            first_index: u32::from_le_bytes([b[8], b[9], b[10], b[11]]),
            base_vertex: i32::from_le_bytes([b[12], b[13], b[14], b[15]]),
            first_instance: u32::from_le_bytes([b[16], b[17], b[18], b[19]]),
        })
    }
}

/// One cluster draw instance submitted to the GPU/CPU cull pass (128 bytes aligned).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CullItem {
    pub model: [f32; 16],
    pub bound_center: [f32; 3],
    pub bound_radius: f32,
    pub cone_axis: [f32; 3],
    pub cone_cutoff: f32,
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: i32,
    pub first_instance: u32,
}

impl CullItem {
    pub const BYTE_SIZE: usize = 112;

    pub const fn from_cluster(c: &ClusterDesc, model: [f32; 16], first_instance: u32) -> Self {
        Self {
            model,
            bound_center: c.bound_center,
            bound_radius: c.bound_radius,
            cone_axis: c.cone_axis,
            cone_cutoff: c.cone_cutoff,
            first_index: c.first_index,
            index_count: c.index_count,
            base_vertex: c.base_vertex,
            first_instance,
        }
    }

    pub fn to_bytes(&self) -> [u8; Self::BYTE_SIZE] {
        let mut out = [0u8; Self::BYTE_SIZE];
        for (i, &f) in self.model.iter().enumerate() {
            out[i * 4..(i + 1) * 4].copy_from_slice(&f.to_le_bytes());
        }
        out[64..68].copy_from_slice(&self.bound_center[0].to_le_bytes());
        out[68..72].copy_from_slice(&self.bound_center[1].to_le_bytes());
        out[72..76].copy_from_slice(&self.bound_center[2].to_le_bytes());
        out[76..80].copy_from_slice(&self.bound_radius.to_le_bytes());
        out[80..84].copy_from_slice(&self.cone_axis[0].to_le_bytes());
        out[84..88].copy_from_slice(&self.cone_axis[1].to_le_bytes());
        out[88..92].copy_from_slice(&self.cone_axis[2].to_le_bytes());
        out[92..96].copy_from_slice(&self.cone_cutoff.to_le_bytes());
        out[96..100].copy_from_slice(&self.first_index.to_le_bytes());
        out[100..104].copy_from_slice(&self.index_count.to_le_bytes());
        out[104..108].copy_from_slice(&self.base_vertex.to_le_bytes());
        out[108..112].copy_from_slice(&self.first_instance.to_le_bytes());
        out
    }
}

/// Camera, frustum, and Hi-Z parameters for cluster culling (224 bytes std140).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CullCamera {
    pub view: [f32; 16],
    pub frustum_planes: [[f32; 4]; 6],
    pub camera_pos: [f32; 3],
    pub near_plane: f32,
    pub proj_p00: f32,
    pub proj_p11: f32,
    pub lens_shift: [f32; 2],
    pub hiz_size: [u32; 2],
    pub hiz_max_mip: u32,
    pub is_ortho: bool,
    pub enable_hiz: bool,
    pub enable_cone: bool,
    pub mode: CullMode,
    pub item_count: u32,
}

impl CullCamera {
    pub const BYTE_SIZE: u64 = 224;

    /// Constructs a perspective culling camera from `view`, `view_proj`, and projection metrics.
    pub fn from_perspective(
        view: [f32; 16],
        view_proj: [f32; 16],
        camera_pos: [f32; 3],
        near_and_proj: [f32; 3],
        lens_shift: [f32; 2],
        hiz_size: [u32; 2],
        mode_and_count: (CullMode, u32),
    ) -> Self {
        let hiz_max_mip = hiz_mip_count(hiz_size[0], hiz_size[1]).saturating_sub(1);
        Self {
            view,
            frustum_planes: extract_frustum_planes(&view_proj),
            camera_pos,
            near_plane: near_and_proj[0],
            proj_p00: near_and_proj[1],
            proj_p11: near_and_proj[2],
            lens_shift,
            hiz_size,
            hiz_max_mip,
            is_ortho: false,
            enable_hiz: true,
            enable_cone: true,
            mode: mode_and_count.0,
            item_count: mode_and_count.1,
        }
    }

    pub fn to_bytes(&self) -> [u8; Self::BYTE_SIZE as usize] {
        let mut out = [0u8; Self::BYTE_SIZE as usize];
        let mut o = 0usize;
        let mut push = |b: [u8; 4]| {
            out[o..o + 4].copy_from_slice(&b);
            o += 4;
        };
        for f in self.view {
            push(f.to_le_bytes());
        }
        for plane in self.frustum_planes {
            for f in plane {
                push(f.to_le_bytes());
            }
        }
        push(self.camera_pos[0].to_le_bytes());
        push(self.camera_pos[1].to_le_bytes());
        push(self.camera_pos[2].to_le_bytes());
        push(self.near_plane.to_le_bytes());
        push(self.proj_p00.to_le_bytes());
        push(self.proj_p11.to_le_bytes());
        push(self.lens_shift[0].to_le_bytes());
        push(self.lens_shift[1].to_le_bytes());
        push(self.hiz_size[0].to_le_bytes());
        push(self.hiz_size[1].to_le_bytes());
        push(self.hiz_max_mip.to_le_bytes());
        push(u32::from(self.is_ortho).to_le_bytes());
        push(u32::from(self.enable_hiz).to_le_bytes());
        push(u32::from(self.enable_cone).to_le_bytes());
        push((self.mode as u32).to_le_bytes());
        push(self.item_count.to_le_bytes());
        debug_assert_eq!(o, Self::BYTE_SIZE as usize);
        out
    }
}

/// Extracts 6 normalized inward frustum planes (Left, Right, Bottom, Top, Far, Near)
/// from a column-major Exact3 reverse-Z `view_proj` matrix (`0 <= z <= w`).
pub fn extract_frustum_planes(vp: &[f32; 16]) -> [[f32; 4]; 6] {
    let row = |r: usize| [vp[r], vp[4 + r], vp[8 + r], vp[12 + r]];
    let r0 = row(0);
    let r1 = row(1);
    let r2 = row(2);
    let r3 = row(3);
    let add = |a: [f32; 4], b: [f32; 4]| [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]];
    let sub = |a: [f32; 4], b: [f32; 4]| [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]];
    let norm = |p: [f32; 4]| {
        let len = sqrt(p[0] * p[0] + p[1] * p[1] + p[2] * p[2]);
        if len > 1e-6 && len.is_finite() {
            [p[0] / len, p[1] / len, p[2] / len, p[3] / len]
        } else {
            // Degenerate plane (e.g., infinite far plane in reverse-Z): always visible.
            [0.0, 0.0, 0.0, 1.0]
        }
    };
    [
        norm(add(r3, r0)), // Left:   x + w >= 0
        norm(sub(r3, r0)), // Right:  w - x >= 0
        norm(add(r3, r1)), // Bottom: y + w >= 0
        norm(sub(r3, r1)), // Top:    w - y >= 0
        norm(r2),          // Far:    z >= 0 (reverse-Z)
        norm(sub(r3, r2)), // Near:   w - z >= 0 (reverse-Z)
    ]
}

/// Portable WGSL compute shader performing frustum, Kapoulkine perspective cone,
/// and 4-corner reverse-Z Hi-Z occlusion culling.
pub const CULL_SHADER: &str = r#"
struct CullCamera {
    view: mat4x4<f32>,
    planes: array<vec4<f32>, 6>,
    camera_pos: vec3<f32>,
    near_plane: f32,
    proj_p00: f32,
    proj_p11: f32,
    lens_shift: vec2<f32>,
    hiz_size: vec2<u32>,
    hiz_max_mip: u32,
    is_ortho: u32,
    enable_hiz: u32,
    enable_cone: u32,
    mode: u32,
    item_count: u32,
};

struct CullItem {
    model: mat4x4<f32>,
    bound_center: vec3<f32>,
    bound_radius: f32,
    cone_axis: vec3<f32>,
    cone_cutoff: f32,
    first_index: u32,
    index_count: u32,
    base_vertex: i32,
    first_instance: u32,
};

struct DrawArgs {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
};

struct Counter {
    draw_count: atomic<u32>,
};

@group(0) @binding(0) var<uniform> cam: CullCamera;
@group(0) @binding(1) var<storage, read> items: array<CullItem>;
@group(0) @binding(2) var hiz_tex: texture_2d<f32>;
@group(0) @binding(3) var<storage, read_write> draws: array<DrawArgs>;
@group(0) @binding(4) var<storage, read_write> counter: Counter;

fn project_sphere_tangent_bounds(c: f32, d: f32, r: f32) -> vec2<f32> {
    let l2 = c * c + d * d;
    let t = sqrt(max(l2 - r * r, 0.0));
    let min_s = (c * t - r * d) / (d * t + r * c);
    let max_s = (c * t + r * d) / (d * t - r * c);
    return vec2<f32>(min_s, max_s);
}

@compute @workgroup_size(64, 1, 1)
fn cull_clusters(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= cam.item_count) {
        return;
    }
    let item = items[idx];

    // 1. World-space bounding sphere scaled by max column length.
    let c0 = item.model[0].xyz;
    let c1 = item.model[1].xyz;
    let c2 = item.model[2].xyz;
    let sx = length(c0);
    let sy = length(c1);
    let sz = length(c2);
    let max_scale = max(sx, max(sy, sz));
    let min_scale = min(sx, min(sy, sz));
    let world_center = (item.model * vec4<f32>(item.bound_center, 1.0)).xyz;
    let world_radius = item.bound_radius * max_scale;

    var visible = true;

    // 2. 6-plane frustum test.
    for (var i: u32 = 0u; i < 6u; i = i + 1u) {
        let p = cam.planes[i];
        if (dot(p.xyz, world_center) + p.w < -world_radius) {
            visible = false;
        }
    }

    // 3. Kapoulkine perspective normal-cone culling (uniform positive-det transforms only).
    if (visible && cam.enable_cone != 0u && item.cone_cutoff < 1.0) {
        let det = dot(c0, cross(c1, c2));
        let uniform_scale = abs(max_scale - min_scale) <= 1e-4 * max(max_scale, 1.0);
        if (uniform_scale && det > 0.0) {
            let raw_axis = c0 * item.cone_axis.x + c1 * item.cone_axis.y + c2 * item.cone_axis.z;
            let alen = length(raw_axis);
            if (alen > 1e-6) {
                let world_axis = raw_axis / alen;
                let v = world_center - cam.camera_pos;
                if (dot(v, world_axis) > item.cone_cutoff * length(v) + world_radius) {
                    visible = false;
                }
            }
        }
    }

    // 4. Reverse-Z 4-corner Hi-Z occlusion (skipped for ortho or near-plane overlap).
    if (visible && cam.enable_hiz != 0u && cam.is_ortho == 0u) {
        let vc = (cam.view * vec4<f32>(world_center, 1.0)).xyz;
        let d = -vc.z;
        if (d - world_radius > cam.near_plane) {
            let bx = project_sphere_tangent_bounds(vc.x, d, world_radius);
            let by = project_sphere_tangent_bounds(vc.y, d, world_radius);

            let ndc_x0 = cam.proj_p00 * bx.x - cam.lens_shift.x;
            let ndc_x1 = cam.proj_p00 * bx.y - cam.lens_shift.x;
            let ndc_y0 = cam.proj_p11 * by.x - cam.lens_shift.y;
            let ndc_y1 = cam.proj_p11 * by.y - cam.lens_shift.y;

            let u_min = clamp(ndc_x0 * 0.5 + 0.5, 0.0, 1.0);
            let u_max = clamp(ndc_x1 * 0.5 + 0.5, 0.0, 1.0);
            let v_min = clamp(0.5 - ndc_y1 * 0.5, 0.0, 1.0);
            let v_max = clamp(0.5 - ndc_y0 * 0.5, 0.0, 1.0);

            let extent_px = max(
                (u_max - u_min) * f32(cam.hiz_size.x),
                (v_max - v_min) * f32(cam.hiz_size.y),
            );
            var mip: u32 = 0u;
            if (extent_px > 1.0) {
                mip = min(u32(ceil(log2(extent_px))), cam.hiz_max_mip);
            }

            var mw = max(cam.hiz_size.x >> mip, 1u);
            var mh = max(cam.hiz_size.y >> mip, 1u);
            var x0 = min(u32(floor(u_min * f32(mw))), mw - 1u);
            var x1 = min(u32(floor(u_max * f32(mw))), mw - 1u);
            var y0 = min(u32(floor(v_min * f32(mh))), mh - 1u);
            var y1 = min(u32(floor(v_max * f32(mh))), mh - 1u);
            if ((x1 - x0) > 1u || (y1 - y0) > 1u) {
                mip = min(mip + 1u, cam.hiz_max_mip);
                mw = max(cam.hiz_size.x >> mip, 1u);
                mh = max(cam.hiz_size.y >> mip, 1u);
                x0 = min(u32(floor(u_min * f32(mw))), mw - 1u);
                x1 = min(u32(floor(u_max * f32(mw))), mw - 1u);
                y0 = min(u32(floor(v_min * f32(mh))), mh - 1u);
                y1 = min(u32(floor(v_max * f32(mh))), mh - 1u);
            }

            let d00 = textureLoad(hiz_tex, vec2<i32>(i32(x0), i32(y0)), i32(mip)).r;
            let d10 = textureLoad(hiz_tex, vec2<i32>(i32(x1), i32(y0)), i32(mip)).r;
            let d01 = textureLoad(hiz_tex, vec2<i32>(i32(x0), i32(y1)), i32(mip)).r;
            let d11 = textureLoad(hiz_tex, vec2<i32>(i32(x1), i32(y1)), i32(mip)).r;
            let hiz_min = min(min(d00, d10), min(d01, d11));
            let z_near = cam.near_plane / (d - world_radius);
            if (z_near < hiz_min) {
                visible = false;
            }
        }
    }

    if (cam.mode == 0u) {
        draws[idx] = DrawArgs(
            item.index_count,
            select(0u, 1u, visible),
            item.first_index,
            item.base_vertex,
            item.first_instance,
        );
        if (visible) {
            atomicAdd(&counter.draw_count, 1u);
        }
    } else if (visible) {
        let out_idx = atomicAdd(&counter.draw_count, 1u);
        draws[out_idx] = DrawArgs(
            item.index_count,
            1u,
            item.first_index,
            item.base_vertex,
            item.first_instance,
        );
    }
}
"#;

fn vec3_len(v: [f32; 3]) -> f32 {
    sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
}

fn vec3_dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn vec3_cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn mul_point(m: &[f32; 16], p: [f32; 3]) -> [f32; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

fn project_tangent(c: f32, d: f32, r: f32) -> [f32; 2] {
    let l2 = c * c + d * d;
    let t = sqrt((l2 - r * r).max(0.0));
    [
        (c * t - r * d) / (d * t + r * c),
        (c * t + r * d) / (d * t - r * c),
    ]
}

/// Exact CPU reference oracle mirroring [`CULL_SHADER`] step-for-step.
pub fn cpu_cull_reference(
    cam: &CullCamera,
    items: &[CullItem],
    hiz_mips: &[Vec<f32>],
) -> (Vec<DrawIndexedIndirectArgs>, u32) {
    let mut out = Vec::new();
    let mut visible_count = 0u32;

    for item in items.iter().take(cam.item_count as usize) {
        let c0 = [item.model[0], item.model[1], item.model[2]];
        let c1 = [item.model[4], item.model[5], item.model[6]];
        let c2 = [item.model[8], item.model[9], item.model[10]];
        let sx = vec3_len(c0);
        let sy = vec3_len(c1);
        let sz = vec3_len(c2);
        let max_scale = sx.max(sy).max(sz);
        let min_scale = sx.min(sy).min(sz);
        let world_center = mul_point(&item.model, item.bound_center);
        let world_radius = item.bound_radius * max_scale;

        let mut visible = true;
        for p in &cam.frustum_planes {
            if p[0] * world_center[0] + p[1] * world_center[1] + p[2] * world_center[2] + p[3]
                < -world_radius
            {
                visible = false;
                break;
            }
        }

        if visible && cam.enable_cone && item.cone_cutoff < 1.0 {
            let det = vec3_dot(c0, vec3_cross(c1, c2));
            let uniform_scale = (max_scale - min_scale).abs() <= 1e-4 * max_scale.max(1.0);
            if uniform_scale && det > 0.0 {
                let raw_axis = [
                    c0[0] * item.cone_axis[0]
                        + c1[0] * item.cone_axis[1]
                        + c2[0] * item.cone_axis[2],
                    c0[1] * item.cone_axis[0]
                        + c1[1] * item.cone_axis[1]
                        + c2[1] * item.cone_axis[2],
                    c0[2] * item.cone_axis[0]
                        + c1[2] * item.cone_axis[1]
                        + c2[2] * item.cone_axis[2],
                ];
                let alen = vec3_len(raw_axis);
                if alen > 1e-6 {
                    let world_axis = [raw_axis[0] / alen, raw_axis[1] / alen, raw_axis[2] / alen];
                    let v = [
                        world_center[0] - cam.camera_pos[0],
                        world_center[1] - cam.camera_pos[1],
                        world_center[2] - cam.camera_pos[2],
                    ];
                    if vec3_dot(v, world_axis) > item.cone_cutoff * vec3_len(v) + world_radius {
                        visible = false;
                    }
                }
            }
        }

        if visible && cam.enable_hiz && !cam.is_ortho && !hiz_mips.is_empty() {
            let vc = mul_point(&cam.view, world_center);
            let d = -vc[2];
            if d - world_radius > cam.near_plane {
                let bx = project_tangent(vc[0], d, world_radius);
                let by = project_tangent(vc[1], d, world_radius);
                let ndc_x0 = cam.proj_p00 * bx[0] - cam.lens_shift[0];
                let ndc_x1 = cam.proj_p00 * bx[1] - cam.lens_shift[0];
                let ndc_y0 = cam.proj_p11 * by[0] - cam.lens_shift[1];
                let ndc_y1 = cam.proj_p11 * by[1] - cam.lens_shift[1];

                let u_min = (ndc_x0 * 0.5 + 0.5).clamp(0.0, 1.0);
                let u_max = (ndc_x1 * 0.5 + 0.5).clamp(0.0, 1.0);
                let v_min = (0.5 - ndc_y1 * 0.5).clamp(0.0, 1.0);
                let v_max = (0.5 - ndc_y0 * 0.5).clamp(0.0, 1.0);

                let extent_px = ((u_max - u_min) * cam.hiz_size[0] as f32)
                    .max((v_max - v_min) * cam.hiz_size[1] as f32);
                let mut mip = if extent_px > 1.0 {
                    (ceil(log2(extent_px)) as u32).min(cam.hiz_max_mip)
                } else {
                    0
                };
                let sample_coords = |m: u32| -> (u32, u32, u32, u32, u32) {
                    let [mw, mh] = hiz_mip_size(cam.hiz_size[0], cam.hiz_size[1], m);
                    let x0 = ((u_min * mw as f32) as u32).min(mw - 1);
                    let x1 = ((u_max * mw as f32) as u32).min(mw - 1);
                    let y0 = ((v_min * mh as f32) as u32).min(mh - 1);
                    let y1 = ((v_max * mh as f32) as u32).min(mh - 1);
                    (mw, x0, x1, y0, y1)
                };
                let (mut mw, mut x0, mut x1, mut y0, mut y1) = sample_coords(mip);
                if (x1 - x0) > 1 || (y1 - y0) > 1 {
                    mip = (mip + 1).min(cam.hiz_max_mip);
                    let next = sample_coords(mip);
                    mw = next.0;
                    x0 = next.1;
                    x1 = next.2;
                    y0 = next.3;
                    y1 = next.4;
                }
                let plane = &hiz_mips[mip as usize];
                let d00 = plane[(y0 * mw + x0) as usize];
                let d10 = plane[(y0 * mw + x1) as usize];
                let d01 = plane[(y1 * mw + x0) as usize];
                let d11 = plane[(y1 * mw + x1) as usize];
                let hiz_min = d00.min(d10).min(d01).min(d11);
                let z_near = cam.near_plane / (d - world_radius);
                if z_near < hiz_min {
                    visible = false;
                }
            }
        }

        if visible {
            visible_count += 1;
        }
        match cam.mode {
            CullMode::FixedSlot => out.push(DrawIndexedIndirectArgs {
                index_count: item.index_count,
                instance_count: u32::from(visible),
                first_index: item.first_index,
                base_vertex: item.base_vertex,
                first_instance: item.first_instance,
            }),
            CullMode::Compacted if visible => out.push(DrawIndexedIndirectArgs {
                index_count: item.index_count,
                instance_count: 1,
                first_index: item.first_index,
                base_vertex: item.base_vertex,
                first_instance: item.first_instance,
            }),
            CullMode::Compacted => {}
        }
    }
    (out, visible_count)
}

/// Device handles for initializing [`CullPass`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CullPipelineHandles {
    pub shader: Handle<ShaderModule>,
    pub bind_group_layout: Handle<BindGroupLayout>,
    pub pipeline_layout: Handle<PipelineLayout>,
    pub pipeline: Handle<ComputePipeline>,
    pub camera_buffer: Handle<Buffer>,
}

/// Per-dispatch buffers and Hi-Z view bound by [`CullPass`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CullBindings {
    pub bind_group: Handle<BindGroup>,
    pub items_buffer: Handle<Buffer>,
    pub items_bytes: u64,
    pub hiz_full_view: Handle<TextureView>,
    pub draws_buffer: Handle<Buffer>,
    pub draws_bytes: u64,
    pub counter_buffer: Handle<Buffer>,
}

/// GPU command encoder for the cluster culling compute pass.
pub struct CullPass {
    handles: CullPipelineHandles,
}

impl CullPass {
    pub const fn new(handles: CullPipelineHandles) -> Self {
        Self { handles }
    }

    /// Emits shader, bind-group layout, pipeline layout, compute pipeline, and camera buffer commands.
    pub fn emit_setup(
        handles: CullPipelineHandles,
        shader_source: &str,
        commands: &mut Vec<Command>,
        bytes: &mut Vec<u8>,
    ) {
        let src = push_bytes(bytes, shader_source.as_bytes());
        let entry = push_bytes(bytes, CULL_ENTRY.as_bytes());
        commands.push(Command::CreateShaderModule(
            handles.shader,
            src,
            Capabilities::default(),
        ));
        commands.push(Command::CreateBindGroupLayout(
            handles.bind_group_layout,
            vec![
                BindingLayout {
                    binding: 0,
                    visibility: Stages::Compute,
                    kind: BindingKind::Uniform,
                },
                BindingLayout {
                    binding: 1,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageRead,
                },
                BindingLayout {
                    binding: 2,
                    visibility: Stages::Compute,
                    kind: BindingKind::TextureUnfilterable,
                },
                BindingLayout {
                    binding: 3,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageReadWrite,
                },
                BindingLayout {
                    binding: 4,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageReadWrite,
                },
            ],
        ));
        commands.push(Command::CreatePipelineLayout(
            handles.pipeline_layout,
            vec![handles.bind_group_layout],
        ));
        commands.push(Command::CreateComputePipeline(
            handles.pipeline,
            ComputePipelineDesc {
                layout: handles.pipeline_layout,
                shader: handles.shader,
                entry,
            },
        ));
        commands.push(Command::CreateBuffer(
            handles.camera_buffer,
            BufferDesc {
                size: CullCamera::BYTE_SIZE,
                usage: BufferUsage::UNIFORM | BufferUsage::COPY_DST,
            },
        ));
    }

    /// Emits camera upload, counter zeroing, bind group creation, compute dispatch, and bind group drop.
    pub fn emit_dispatch(
        &self,
        cam: &CullCamera,
        bindings: &CullBindings,
        pass_id: u32,
        commands: &mut Vec<Command>,
        bytes: &mut Vec<u8>,
    ) {
        let cam_range = push_bytes(bytes, &cam.to_bytes());
        let zero_range = push_bytes(bytes, &0u32.to_le_bytes());
        commands.push(Command::WriteBuffer {
            buffer: self.handles.camera_buffer,
            offset: 0,
            bytes: cam_range,
        });
        commands.push(Command::WriteBuffer {
            buffer: bindings.counter_buffer,
            offset: 0,
            bytes: zero_range,
        });
        commands.push(Command::CreateBindGroup(
            bindings.bind_group,
            self.handles.bind_group_layout,
            vec![
                Binding {
                    binding: 0,
                    resource: BindingResource::Buffer(
                        self.handles.camera_buffer,
                        0,
                        CullCamera::BYTE_SIZE,
                    ),
                },
                Binding {
                    binding: 1,
                    resource: BindingResource::Buffer(
                        bindings.items_buffer,
                        0,
                        bindings.items_bytes,
                    ),
                },
                Binding {
                    binding: 2,
                    resource: BindingResource::Texture(bindings.hiz_full_view),
                },
                Binding {
                    binding: 3,
                    resource: BindingResource::Buffer(
                        bindings.draws_buffer,
                        0,
                        bindings.draws_bytes,
                    ),
                },
                Binding {
                    binding: 4,
                    resource: BindingResource::Buffer(bindings.counter_buffer, 0, 4),
                },
            ],
        ));
        let groups = cam.item_count.div_ceil(CULL_WORKGROUP_SIZE).max(1);
        commands.push(Command::BeginComputePass(ComputePassDesc {
            reads: vec![bindings.hiz_full_view],
            writes: vec![],
            pass: pass_id,
        }));
        commands.push(Command::SetComputePipeline(self.handles.pipeline));
        commands.push(Command::SetComputeBindGroup(0, bindings.bind_group));
        commands.push(Command::DispatchWorkgroups(groups, 1, 1));
        commands.push(Command::EndComputePass);
        commands.push(Command::Destroy(
            Kind::BindGroup,
            Handle::new(bindings.bind_group.index, bindings.bind_group.generation),
        ));
    }
}

fn push_bytes(arena: &mut Vec<u8>, data: &[u8]) -> ByteRange {
    let offset = arena.len() as u32;
    arena.extend_from_slice(data);
    ByteRange {
        offset,
        length: data.len() as u32,
    }
}
