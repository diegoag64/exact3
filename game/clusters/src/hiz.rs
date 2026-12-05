//! Reverse-Z full-pass NPOT 3-tap Hi-Z compute pyramid over `exact-gpu-device`
//! (LLP 1183.029, LLP 1187.002).

use crate::codec::ClusterError;
use exact_gpu_device::{
    BindGroup, BindGroupLayout, Binding, BindingKind, BindingLayout, BindingResource, Buffer,
    BufferDesc, BufferUsage, ByteRange, Capabilities, Command, ComputePassDesc, ComputePipeline,
    ComputePipelineDesc, Format, Handle, Kind, PipelineLayout, SampleCount, ShaderModule, Size,
    Stages, Texture, TextureDesc, TextureUsage, TextureView,
};

/// Compute entry point for depth-to-mip-0 copy.
pub const HIZ_COPY_ENTRY: &str = "hiz_copy";

/// Compute entry point for conservative reverse-Z NPOT 3-tap mip downsample.
pub const HIZ_DOWNSAMPLE_ENTRY: &str = "hiz_downsample";

/// 2D workgroup size (`8x8`) for Hi-Z compute passes.
pub const HIZ_WORKGROUP_SIZE: [u32; 2] = [8, 8];

/// WGSL compute shader copying `Depth32Float` into `R32Float` Hi-Z mip 0.
pub const HIZ_COPY_SHADER: &str = r#"
struct CopyParams {
    size: vec2<u32>,
    _pad: vec2<u32>,
};

@group(0) @binding(0) var<uniform> params: CopyParams;
@group(0) @binding(1) var depth_tex: texture_depth_2d;
@group(0) @binding(2) var hiz_mip0: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8, 1)
fn hiz_copy(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.size.x || gid.y >= params.size.y) {
        return;
    }
    let d = textureLoad(depth_tex, vec2<i32>(gid.xy), 0);
    textureStore(hiz_mip0, vec2<i32>(gid.xy), vec4<f32>(d, 0.0, 0.0, 1.0));
}
"#;

/// WGSL compute shader downsampling mip `k` -> `k+1` using conservative reverse-Z
/// `min` with full-pass NPOT 3-tap reduction along every odd dimension.
pub const HIZ_DOWNSAMPLE_SHADER: &str = r#"
struct DownsampleParams {
    src_size: vec2<u32>,
    dst_size: vec2<u32>,
};

@group(0) @binding(0) var<uniform> params: DownsampleParams;
@group(0) @binding(1) var src_mip: texture_2d<f32>;
@group(0) @binding(2) var dst_mip: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8, 1)
fn hiz_downsample(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.dst_size.x || gid.y >= params.dst_size.y) {
        return;
    }
    let sx = i32(gid.x) * 2;
    let sy = i32(gid.y) * 2;
    let max_x = i32(params.src_size.x) - 1;
    let max_y = i32(params.src_size.y) - 1;
    let odd_x = (params.src_size.x & 1u) != 0u && params.src_size.x > 1u;
    let odd_y = (params.src_size.y & 1u) != 0u && params.src_size.y > 1u;
    let nx = select(2, 3, odd_x);
    let ny = select(2, 3, odd_y);

    var d = 1.0;
    for (var dy: i32 = 0; dy < ny; dy = dy + 1) {
        for (var dx: i32 = 0; dx < nx; dx = dx + 1) {
            let c = vec2<i32>(min(sx + dx, max_x), min(sy + dy, max_y));
            d = min(d, textureLoad(src_mip, c, 0).r);
        }
    }
    textureStore(dst_mip, vec2<i32>(gid.xy), vec4<f32>(d, 0.0, 0.0, 1.0));
}
"#;

/// Number of mip levels in a full Hi-Z pyramid for `(width, height)`.
pub fn hiz_mip_count(width: u32, height: u32) -> u32 {
    let m = width.max(height).max(1);
    32 - m.leading_zeros()
}

/// Dimensions of Hi-Z mip level `mip`.
pub fn hiz_mip_size(base_width: u32, base_height: u32, mip: u32) -> [u32; 2] {
    if mip >= 32 {
        return [1, 1];
    }
    [(base_width >> mip).max(1), (base_height >> mip).max(1)]
}

/// Exact CPU oracle for the reverse-Z full-pass NPOT 3-tap Hi-Z pyramid.
pub fn cpu_build_hiz(
    depth_mip0: &[f32],
    width: u32,
    height: u32,
) -> Result<Vec<Vec<f32>>, ClusterError> {
    if width == 0 || height == 0 {
        return Err(ClusterError::InvalidDimensions([width, height]));
    }
    let expected = (width as usize).saturating_mul(height as usize);
    if depth_mip0.len() != expected {
        return Err(ClusterError::LengthMismatch {
            expected: expected as u64,
            actual: depth_mip0.len(),
        });
    }
    let levels = hiz_mip_count(width, height);
    let mut mips = Vec::with_capacity(levels as usize);
    mips.push(depth_mip0.to_vec());

    for k in 0..(levels - 1) {
        let [sw, sh] = hiz_mip_size(width, height, k);
        let [dw, dh] = hiz_mip_size(width, height, k + 1);
        let src = &mips[k as usize];
        let odd_x = (sw & 1) != 0 && sw > 1;
        let odd_y = (sh & 1) != 0 && sh > 1;
        let nx: u32 = if odd_x { 3 } else { 2 };
        let ny: u32 = if odd_y { 3 } else { 2 };
        let mut dst = vec![1.0_f32; (dw * dh) as usize];
        for y in 0..dh {
            for x in 0..dw {
                let mut d = 1.0_f32;
                for dy in 0..ny {
                    for dx in 0..nx {
                        let cx = (x * 2 + dx).min(sw - 1);
                        let cy = (y * 2 + dy).min(sh - 1);
                        let v = src[(cy * sw + cx) as usize];
                        if v < d {
                            d = v;
                        }
                    }
                }
                dst[(y * dw + x) as usize] = d;
            }
        }
        mips.push(dst);
    }
    Ok(mips)
}

/// Pipeline and layout handles for the Hi-Z copy and downsample shaders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HizDownsampleHandles {
    pub copy_shader: Handle<ShaderModule>,
    pub copy_bgl: Handle<BindGroupLayout>,
    pub copy_pl: Handle<PipelineLayout>,
    pub copy_pipeline: Handle<ComputePipeline>,
    pub down_shader: Handle<ShaderModule>,
    pub down_bgl: Handle<BindGroupLayout>,
    pub down_pl: Handle<PipelineLayout>,
    pub down_pipeline: Handle<ComputePipeline>,
    pub params_buffer: Handle<Buffer>,
}

/// Allocated Hi-Z mip texture and per-mip views for one resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HizPyramidResources {
    pub texture: Handle<Texture>,
    pub full_view: Handle<TextureView>,
    pub mip_views: Vec<Handle<TextureView>>,
    pub width: u32,
    pub height: u32,
}

/// GPU command encoder for building a reverse-Z Hi-Z pyramid from a `Depth32Float` view.
pub struct HizPyramidPass {
    handles: HizDownsampleHandles,
}

impl HizPyramidPass {
    pub const fn new(handles: HizDownsampleHandles) -> Self {
        Self { handles }
    }

    /// Emits shader, layout, compute pipeline, and uniform buffer creation commands.
    pub fn emit_setup(
        handles: HizDownsampleHandles,
        copy_source: &str,
        downsample_source: &str,
        commands: &mut Vec<Command>,
        bytes: &mut Vec<u8>,
    ) {
        let copy_src = push_bytes(bytes, copy_source.as_bytes());
        let copy_entry = push_bytes(bytes, HIZ_COPY_ENTRY.as_bytes());
        let down_src = push_bytes(bytes, downsample_source.as_bytes());
        let down_entry = push_bytes(bytes, HIZ_DOWNSAMPLE_ENTRY.as_bytes());

        commands.push(Command::CreateShaderModule(
            handles.copy_shader,
            copy_src,
            Capabilities::default(),
        ));
        commands.push(Command::CreateBindGroupLayout(
            handles.copy_bgl,
            vec![
                BindingLayout {
                    binding: 0,
                    visibility: Stages::Compute,
                    kind: BindingKind::Uniform,
                },
                BindingLayout {
                    binding: 1,
                    visibility: Stages::Compute,
                    kind: BindingKind::DepthTexture,
                },
                BindingLayout {
                    binding: 2,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageTextureWriteR32Float,
                },
            ],
        ));
        commands.push(Command::CreatePipelineLayout(
            handles.copy_pl,
            vec![handles.copy_bgl],
        ));
        commands.push(Command::CreateComputePipeline(
            handles.copy_pipeline,
            ComputePipelineDesc {
                layout: handles.copy_pl,
                shader: handles.copy_shader,
                entry: copy_entry,
            },
        ));

        commands.push(Command::CreateShaderModule(
            handles.down_shader,
            down_src,
            Capabilities::default(),
        ));
        commands.push(Command::CreateBindGroupLayout(
            handles.down_bgl,
            vec![
                BindingLayout {
                    binding: 0,
                    visibility: Stages::Compute,
                    kind: BindingKind::Uniform,
                },
                BindingLayout {
                    binding: 1,
                    visibility: Stages::Compute,
                    kind: BindingKind::TextureUnfilterable,
                },
                BindingLayout {
                    binding: 2,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageTextureWriteR32Float,
                },
            ],
        ));
        commands.push(Command::CreatePipelineLayout(
            handles.down_pl,
            vec![handles.down_bgl],
        ));
        commands.push(Command::CreateComputePipeline(
            handles.down_pipeline,
            ComputePipelineDesc {
                layout: handles.down_pl,
                shader: handles.down_shader,
                entry: down_entry,
            },
        ));
        commands.push(Command::CreateBuffer(
            handles.params_buffer,
            BufferDesc {
                size: 16,
                usage: BufferUsage::UNIFORM | BufferUsage::COPY_DST,
            },
        ));
    }

    /// Emits `CreateMipTexture`, full-pyramid `CreateTextureView`, and per-mip `CreateTextureViewMip`.
    pub fn emit_create_pyramid(
        texture: Handle<Texture>,
        full_view: Handle<TextureView>,
        mip_view_base_index: u32,
        generation: u32,
        width: u32,
        height: u32,
        commands: &mut Vec<Command>,
    ) -> Result<HizPyramidResources, ClusterError> {
        if width == 0 || height == 0 {
            return Err(ClusterError::InvalidDimensions([width, height]));
        }
        let levels = hiz_mip_count(width, height);
        commands.push(Command::CreateMipTexture(
            texture,
            TextureDesc {
                size: Size { width, height },
                format: Format::R32Float,
                usage: TextureUsage::TEXTURE_BINDING
                    | TextureUsage::STORAGE_BINDING
                    | TextureUsage::COPY_SRC,
                samples: SampleCount::One,
                layers: 0,
            },
            levels,
        ));
        commands.push(Command::CreateTextureView(full_view, texture));
        let mut mip_views = Vec::with_capacity(levels as usize);
        for mip in 0..levels {
            let mv = Handle::new(mip_view_base_index + mip, generation);
            commands.push(Command::CreateTextureViewMip {
                handle: mv,
                texture,
                base_mip: mip,
                mip_count: 1,
            });
            mip_views.push(mv);
        }
        Ok(HizPyramidResources {
            texture,
            full_view,
            mip_views,
            width,
            height,
        })
    }

    /// Emits one compute pass for `Depth32Float -> mip 0` and one compute pass per `k -> k+1` step.
    pub fn emit_build(
        &self,
        depth_view: Handle<TextureView>,
        pyramid: &HizPyramidResources,
        bind_group_base: (u32, u32),
        pass_id_base: u32,
        commands: &mut Vec<Command>,
        bytes: &mut Vec<u8>,
    ) {
        let (bind_group_base_index, generation) = bind_group_base;
        let mut copy_params = [0u8; 16];
        copy_params[0..4].copy_from_slice(&pyramid.width.to_le_bytes());
        copy_params[4..8].copy_from_slice(&pyramid.height.to_le_bytes());
        let p0 = push_bytes(bytes, &copy_params);
        let bg0: Handle<BindGroup> = Handle::new(bind_group_base_index, generation);
        commands.push(Command::WriteBuffer {
            buffer: self.handles.params_buffer,
            offset: 0,
            bytes: p0,
        });
        commands.push(Command::CreateBindGroup(
            bg0,
            self.handles.copy_bgl,
            vec![
                Binding {
                    binding: 0,
                    resource: BindingResource::Buffer(self.handles.params_buffer, 0, 16),
                },
                Binding {
                    binding: 1,
                    resource: BindingResource::Texture(depth_view),
                },
                Binding {
                    binding: 2,
                    resource: BindingResource::Texture(pyramid.mip_views[0]),
                },
            ],
        ));
        commands.push(Command::BeginComputePass(ComputePassDesc {
            reads: vec![depth_view],
            writes: vec![pyramid.mip_views[0]],
            pass: pass_id_base,
        }));
        commands.push(Command::SetComputePipeline(self.handles.copy_pipeline));
        commands.push(Command::SetComputeBindGroup(0, bg0));
        commands.push(Command::DispatchWorkgroups(
            pyramid.width.div_ceil(HIZ_WORKGROUP_SIZE[0]),
            pyramid.height.div_ceil(HIZ_WORKGROUP_SIZE[1]),
            1,
        ));
        commands.push(Command::EndComputePass);
        commands.push(Command::Destroy(
            Kind::BindGroup,
            Handle::new(bg0.index, bg0.generation),
        ));

        for k in 0..(pyramid.mip_views.len() - 1) {
            let [sw, sh] = hiz_mip_size(pyramid.width, pyramid.height, k as u32);
            let [dw, dh] = hiz_mip_size(pyramid.width, pyramid.height, (k + 1) as u32);
            let mut down_params = [0u8; 16];
            down_params[0..4].copy_from_slice(&sw.to_le_bytes());
            down_params[4..8].copy_from_slice(&sh.to_le_bytes());
            down_params[8..12].copy_from_slice(&dw.to_le_bytes());
            down_params[12..16].copy_from_slice(&dh.to_le_bytes());
            let pk = push_bytes(bytes, &down_params);
            let bg: Handle<BindGroup> =
                Handle::new(bind_group_base_index + 1 + k as u32, generation);
            commands.push(Command::WriteBuffer {
                buffer: self.handles.params_buffer,
                offset: 0,
                bytes: pk,
            });
            commands.push(Command::CreateBindGroup(
                bg,
                self.handles.down_bgl,
                vec![
                    Binding {
                        binding: 0,
                        resource: BindingResource::Buffer(self.handles.params_buffer, 0, 16),
                    },
                    Binding {
                        binding: 1,
                        resource: BindingResource::Texture(pyramid.mip_views[k]),
                    },
                    Binding {
                        binding: 2,
                        resource: BindingResource::Texture(pyramid.mip_views[k + 1]),
                    },
                ],
            ));
            commands.push(Command::BeginComputePass(ComputePassDesc {
                reads: vec![pyramid.mip_views[k]],
                writes: vec![pyramid.mip_views[k + 1]],
                pass: pass_id_base + 1 + k as u32,
            }));
            commands.push(Command::SetComputePipeline(self.handles.down_pipeline));
            commands.push(Command::SetComputeBindGroup(0, bg));
            commands.push(Command::DispatchWorkgroups(
                dw.div_ceil(HIZ_WORKGROUP_SIZE[0]),
                dh.div_ceil(HIZ_WORKGROUP_SIZE[1]),
                1,
            ));
            commands.push(Command::EndComputePass);
            commands.push(Command::Destroy(
                Kind::BindGroup,
                Handle::new(bg.index, bg.generation),
            ));
        }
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
