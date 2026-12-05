//! End-to-end verification and seeded negative controls for LLP 1183.029 (`game/clusters`).

use exact_game_clusters::{
    build_clustered_mesh, cpu_build_hiz, cpu_cull_reference, decode_excm1, encode_excm1,
    hiz_mip_count, BuildOptions, ClusterDesc, ClusterError, ClusterVertex, CullBindings,
    CullCamera, CullItem, CullMode, CullPass, CullPipelineHandles, DrawIndexedIndirectArgs,
    HizDownsampleHandles, HizPyramidPass, CULL_SHADER, EXCM1_MAGIC, HIZ_COPY_SHADER,
    HIZ_DOWNSAMPLE_SHADER, MAX_CLUSTER_TRIS, MAX_CLUSTER_VERTS,
};
use exact_game_core::math::{sin, sqrt, tan};
use exact_gpu_device::{
    BufferDesc, BufferUsage, ByteRange, Capabilities, Command, Compare, Cull, DepthAttachment,
    DepthLoad, DepthState, Device, Format, Frame, FrontFace, Handle, PassDesc, PipelineDesc,
    ReplyBody, SampleCount, Scalar, Size, Span, StencilState, Store, SubmissionId, TextureDesc,
    TextureUsage, Topology,
};

fn build_subdivided_grid(n: usize, with_uv_seam: bool) -> (Vec<ClusterVertex>, Vec<u32>) {
    let stride = n + 1;
    let mut verts = Vec::with_capacity(stride * stride + if with_uv_seam { stride } else { 0 });
    for y in 0..=n {
        for x in 0..=n {
            let fx = x as f32 / n as f32;
            let fy = y as f32 / n as f32;
            let z = 0.25 * sin(fx * core::f32::consts::PI) * sin(fy * core::f32::consts::PI);
            verts.push(ClusterVertex {
                pos: [fx * 4.0 - 2.0, fy * 4.0 - 2.0, z],
                normal: [0.0, 0.0, 1.0],
                colour: [200, 180, 160, 255],
                uv: [fx, fy],
            });
        }
    }
    let seam_x = n / 2;
    let mut seam_dup = vec![0u32; stride];
    if with_uv_seam {
        for y in 0..=n {
            let mut v = verts[y * stride + seam_x];
            v.uv[0] = 1.0; // UV discontinuity along the center column
            seam_dup[y] = verts.len() as u32;
            verts.push(v);
        }
    }
    let mut indices = Vec::with_capacity(n * n * 6);
    for y in 0..n {
        for x in 0..n {
            let idx = |gx: usize, gy: usize, right_of_seam: bool| -> u32 {
                if with_uv_seam && right_of_seam && gx == seam_x {
                    seam_dup[gy]
                } else {
                    (gy * stride + gx) as u32
                }
            };
            let right = x >= seam_x;
            let i00 = idx(x, y, right);
            let i10 = idx(x + 1, y, right);
            let i01 = idx(x, y + 1, right);
            let i11 = idx(x + 1, y + 1, right);
            indices.extend_from_slice(&[i00, i10, i11, i00, i11, i01]);
        }
    }
    (verts, indices)
}

#[test]
fn meshlet_lod_and_excm1_roundtrip() {
    let (verts, indices) = build_subdivided_grid(16, true);
    let opts = BuildOptions {
        max_lods: 4,
        double_sided: false,
        lod_ratio: 0.5,
    };
    let mesh = build_clustered_mesh(&verts, &indices, opts).expect("build clustered mesh");
    let mesh_repeat = build_clustered_mesh(&verts, &indices, opts).expect("deterministic repeat");
    assert_eq!(mesh, mesh_repeat, "builder must be bit-deterministic");

    assert!(mesh.lods.len() >= 2 && mesh.lods.len() <= 4);
    assert_eq!(mesh.lods[0].error, 0.0);
    let mut prev_tris = u32::MAX;
    let mut prev_err = 0.0_f32;
    for (li, lod) in mesh.lods.iter().enumerate() {
        assert!(lod.error >= prev_err, "LOD {li} error must be monotonic");
        prev_err = lod.error;
        let mut lod_tris = 0u32;
        for ci in lod.first_cluster..(lod.first_cluster + lod.cluster_count) {
            let c = &mesh.clusters[ci as usize];
            assert_eq!(c.lod_level, li as u32);
            assert!(c.vertex_count as usize <= MAX_CLUSTER_VERTS);
            assert!((c.index_count as usize / 3) <= MAX_CLUSTER_TRIS);
            lod_tris += c.index_count / 3;
            for &local in
                &mesh.indices[c.first_index as usize..(c.first_index + c.index_count) as usize]
            {
                let p = mesh.vertices[c.base_vertex as usize + local as usize].pos;
                let dx = p[0] - c.bound_center[0];
                let dy = p[1] - c.bound_center[1];
                let dz = p[2] - c.bound_center[2];
                assert!(sqrt(dx * dx + dy * dy + dz * dz) <= c.bound_radius);
            }
        }
        if li > 0 {
            assert!(lod_tris < prev_tris, "LOD {li} must reduce triangle count");
        }
        prev_tris = lod_tris;
    }

    // EXCM1 binary encode/decode exact round-trip.
    let encoded = encode_excm1(&mesh).expect("encode EXCM1");
    let decoded = decode_excm1(&encoded).expect("decode EXCM1");
    assert_eq!(mesh, decoded);

    // Zero-extent flat mesh (z == 0 everywhere) succeeds cleanly with zero NaNs (Morton zero-extent guard).
    let flat_verts: Vec<ClusterVertex> = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ]
    .into_iter()
    .map(|p| ClusterVertex::from_shape_vertex(p, [0.0, 0.0, 1.0], [255, 255, 255, 255]))
    .collect();
    let flat_mesh = build_clustered_mesh(
        &flat_verts,
        &[0, 1, 2, 1, 3, 2],
        BuildOptions {
            max_lods: 2,
            double_sided: false,
            lod_ratio: 0.5,
        },
    )
    .expect("flat zero-extent mesh");
    assert!(flat_mesh.clusters[0].cone_cutoff < 0.01);

    // Double-sided forces cone_cutoff = 1.0.
    let ds_mesh = build_clustered_mesh(
        &flat_verts,
        &[0, 1, 2, 1, 3, 2],
        BuildOptions {
            max_lods: 1,
            double_sided: true,
            lod_ratio: 0.5,
        },
    )
    .expect("double-sided mesh");
    assert_eq!(ds_mesh.clusters[0].cone_cutoff, 1.0);
}

fn identity_mat4() -> [f32; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

fn scale_translate_mat4(s: [f32; 3], t: [f32; 3]) -> [f32; 16] {
    [
        s[0], 0.0, 0.0, 0.0, 0.0, s[1], 0.0, 0.0, 0.0, 0.0, s[2], 0.0, t[0], t[1], t[2], 1.0,
    ]
}

fn perspective_reverse_z(
    fov_y: f32,
    aspect: f32,
    near: f32,
    shift: [f32; 2],
) -> ([f32; 16], f32, f32) {
    let p11 = 1.0 / tan(fov_y * 0.5);
    let p00 = p11 / aspect;
    let m = [
        p00, 0.0, 0.0, 0.0, 0.0, p11, 0.0, 0.0, shift[0], shift[1], 0.0, -1.0, 0.0, 0.0, near, 0.0,
    ];
    (m, p00, p11)
}

fn push_bytes(arena: &mut Vec<u8>, data: &[u8]) -> ByteRange {
    let offset = arena.len() as u32;
    arena.extend_from_slice(data);
    ByteRange {
        offset,
        length: data.len() as u32,
    }
}

// NPOT depth texture (13x9): left/center wall at reverse-Z 0.6 (z = -0.1667 for near = 0.1),
// right column (x >= 11) open sky at 0.0.
const NPOT_DEPTH_SHADER: &str = r#"
@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(pos[idx], 0.5, 1.0);
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @builtin(frag_depth) f32 {
    // Wall covers x < 11 at reverse-Z depth 0.5; rightmost 2 columns (x >= 11) are open (0.0).
    return select(0.0, 0.5, pos.x < 11.0);
}
"#;

fn expected_npot_depth_mip0(w: u32, h: u32) -> Vec<f32> {
    let mut out = vec![0.0_f32; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            out[(y * w + x) as usize] = if x < 11 { 0.5 } else { 0.0 };
        }
    }
    out
}

fn make_test_items() -> Vec<CullItem> {
    let cluster = |idx: u32, radius: f32, cone_axis: [f32; 3], cone_cutoff: f32| ClusterDesc {
        first_index: idx * 36,
        index_count: 36,
        base_vertex: (idx * 24) as i32,
        vertex_count: 24,
        bound_center: [0.0, 0.0, 0.0],
        bound_radius: radius,
        cone_axis,
        cone_cutoff,
        lod_level: 0,
        lod_error: 0.0,
    };
    vec![
        // 0: Visible in front of occluder wall (z = -0.15, near = 0.1 -> z_near = 0.1 / 0.13 = 0.77 > 0.5).
        CullItem::from_cluster(
            &cluster(0, 0.02, [0.0, 0.0, 1.0], 0.1),
            scale_translate_mat4([1.0, 1.0, 1.0], [0.0, 0.0, -0.15]),
            0,
        ),
        // 1: Occluded behind wall (z = -5.0, r = 0.2 -> z_near = 0.1 / 4.8 = 0.0208 < 0.5).
        CullItem::from_cluster(
            &cluster(1, 0.2, [0.0, 0.0, 1.0], 0.1),
            scale_translate_mat4([1.0, 1.0, 1.0], [-0.5, 0.0, -5.0]),
            1,
        ),
        // 2: Frustum culled far to the left.
        CullItem::from_cluster(
            &cluster(2, 0.2, [0.0, 0.0, 1.0], 0.1),
            scale_translate_mat4([1.0, 1.0, 1.0], [-50.0, 0.0, -5.0]),
            2,
        ),
        // 3: Back-facing normal cone (pointing away along -Z, far enough that dot(v, a) > cutoff*|v| + r).
        CullItem::from_cluster(
            &cluster(3, 0.02, [0.0, 0.0, -1.0], 0.1),
            scale_translate_mat4([1.0, 1.0, 1.0], [0.0, 0.0, -0.15]),
            3,
        ),
        // 4: Perspective cone radius guard: axis points slightly away (-Z) with small cutoff,
        //    but large sphere radius straddles camera view rays so `dot(v, a) <= cutoff*|v| + r` -> MUST STAY VISIBLE!
        //    z = -0.5, r = 0.35 -> d = 0.5, dot(v, a) = 0.5, cutoff = 0.5 -> cutoff*|v| = 0.25 < 0.5,
        //    but cutoff*|v| + r = 0.60 > 0.5! Also z_near = 0.1 / (0.5 - 0.35) = 0.667 > 0.5 (in front of wall).
        CullItem::from_cluster(
            &cluster(4, 0.35, [0.0, 0.0, -1.0], 0.5),
            scale_translate_mat4([1.0, 1.0, 1.0], [0.0, 0.0, -0.5]),
            4,
        ),
        // 5: Near-plane straddling sphere (d = 0.15, r = 0.10 -> d - r = 0.05 <= near 0.1) -> MUST STAY VISIBLE!
        CullItem::from_cluster(
            &cluster(5, 0.10, [0.0, 0.0, 1.0], 0.1),
            scale_translate_mat4([1.0, 1.0, 1.0], [0.0, 0.0, -0.15]),
            5,
        ),
        // 6: Non-uniform scale with backfacing cone -> cone test disabled -> VISIBLE in front of wall!
        CullItem::from_cluster(
            &cluster(6, 0.02, [0.0, 0.0, -1.0], 0.1),
            scale_translate_mat4([2.0, 1.0, 1.0], [0.0, 0.0, -0.15]),
            6,
        ),
        // 7: Negative-determinant mirror transform with backfacing cone -> cone test disabled -> VISIBLE!
        CullItem::from_cluster(
            &cluster(7, 0.02, [0.0, 0.0, -1.0], 0.1),
            scale_translate_mat4([-1.0, 1.0, 1.0], [0.0, 0.0, -0.15]),
            7,
        ),
        // 8: Double-sided (cone_cutoff = 1.0) facing away -> VISIBLE in front of wall!
        CullItem::from_cluster(
            &cluster(8, 0.02, [0.0, 0.0, -1.0], 1.0),
            scale_translate_mat4([1.0, 1.0, 1.0], [0.0, 0.0, -0.15]),
            8,
        ),
        // 9: Cluster straddling the right wall edge (x = 10 wall at 0.5, x = 11..12 open at 0.0):
        //    ndc_x = (9/13) * (6.2/5.0) = 0.858 -> u = 0.929 -> col 12 (with radius 0.5 spanning cols 10..12).
        //    Conservative reverse-Z min Hi-Z gives 0.0 -> VISIBLE; broken max Hi-Z gives 0.5 -> FALSELY POPPED!
        CullItem::from_cluster(
            &cluster(9, 0.5, [0.0, 0.0, 1.0], 0.1),
            scale_translate_mat4([1.0, 1.0, 1.0], [6.2, 0.0, -5.0]),
            9,
        ),
    ]
}

fn run_gpu_hiz_and_cull(
    hiz_down_shader: &str,
    cull_shader: &str,
    cam: &CullCamera,
    items: &[CullItem],
) -> (Vec<DrawIndexedIndirectArgs>, u32) {
    let mut gpu = pollster::block_on(exact_gpu_wgpu::WgpuDevice::new(Capabilities::default()))
        .expect("headless wgpu adapter");

    let mut commands = Vec::new();
    let mut bytes = Vec::new();
    let [w, h] = cam.hiz_size;

    // 1. Depth32Float texture rendered with NPOT wall pattern.
    let h_depth = Handle::new(1, 1);
    let h_depth_v = Handle::new(2, 1);
    let d_shader = Handle::new(3, 1);
    let d_pl = Handle::new(4, 1);
    let d_pipe = Handle::new(5, 1);
    let ds = push_bytes(&mut bytes, NPOT_DEPTH_SHADER.as_bytes());
    let vs = push_bytes(&mut bytes, b"vs_main");
    let fs = push_bytes(&mut bytes, b"fs_main");
    commands.extend([
        Command::CreateTexture(
            h_depth,
            TextureDesc {
                size: Size {
                    width: w,
                    height: h,
                },
                format: Format::Depth32Float,
                usage: TextureUsage::TEXTURE_BINDING | TextureUsage::RENDER_ATTACHMENT,
                samples: SampleCount::One,
                layers: 0,
            },
        ),
        Command::CreateTextureView(h_depth_v, h_depth),
        Command::CreateShaderModule(d_shader, ds, Capabilities::default()),
        Command::CreatePipelineLayout(d_pl, vec![]),
        Command::CreateRenderPipeline(
            d_pipe,
            PipelineDesc {
                layout: d_pl,
                shader: d_shader,
                vertex_entry: vs,
                fragment_entry: Some(fs),
                vertices: vec![],
                targets: vec![],
                depth: Some(DepthState {
                    format: Format::Depth32Float,
                    write: true,
                    compare: Compare::Always,
                    stencil: StencilState::default(),
                    bias_constant: 0,
                    bias_slope: Scalar::new(0.0),
                }),
                topology: Topology::TriangleList,
                strip_index: None,
                samples: SampleCount::One,
                cull: Cull::None,
                front: FrontFace::Ccw,
            },
        ),
        Command::BeginRenderPass(PassDesc {
            colors: vec![],
            depth: Some(DepthAttachment {
                view: h_depth_v,
                load: DepthLoad::Clear(Scalar::new(0.0)),
                store: Store::Store,
            }),
            reads: vec![],
            pass: 1,
        }),
        Command::SetPipeline(d_pipe),
        Command::Draw(Span { start: 0, end: 3 }, Span { start: 0, end: 1 }),
        Command::EndRenderPass,
    ]);

    // 2. Hi-Z compute pyramid over exact-gpu-device.
    let hiz_handles = HizDownsampleHandles {
        copy_shader: Handle::new(10, 1),
        copy_bgl: Handle::new(11, 1),
        copy_pl: Handle::new(12, 1),
        copy_pipeline: Handle::new(13, 1),
        down_shader: Handle::new(14, 1),
        down_bgl: Handle::new(15, 1),
        down_pl: Handle::new(16, 1),
        down_pipeline: Handle::new(17, 1),
        params_buffer: Handle::new(18, 1),
    };
    HizPyramidPass::emit_setup(
        hiz_handles,
        HIZ_COPY_SHADER,
        hiz_down_shader,
        &mut commands,
        &mut bytes,
    );
    let pyramid = HizPyramidPass::emit_create_pyramid(
        Handle::new(20, 1),
        Handle::new(21, 1),
        30,
        1,
        w,
        h,
        &mut commands,
    )
    .expect("create Hi-Z pyramid");
    let hiz_pass = HizPyramidPass::new(hiz_handles);
    hiz_pass.emit_build(h_depth_v, &pyramid, (100, 1), 10, &mut commands, &mut bytes);

    // 3. Compute cull pass.
    let cull_handles = CullPipelineHandles {
        shader: Handle::new(40, 1),
        bind_group_layout: Handle::new(41, 1),
        pipeline_layout: Handle::new(42, 1),
        pipeline: Handle::new(43, 1),
        camera_buffer: Handle::new(44, 1),
    };
    CullPass::emit_setup(cull_handles, cull_shader, &mut commands, &mut bytes);

    let items_buf = Handle::new(50, 1);
    let draws_buf = Handle::new(51, 1);
    let count_buf = Handle::new(52, 1);
    let mut item_raw = Vec::with_capacity(items.len() * CullItem::BYTE_SIZE);
    for it in items {
        item_raw.extend_from_slice(&it.to_bytes());
    }
    let items_range = push_bytes(&mut bytes, &item_raw);
    let draws_bytes = (items.len() * DrawIndexedIndirectArgs::BYTE_SIZE) as u64;
    let zero_draws = push_bytes(&mut bytes, &vec![0u8; draws_bytes as usize]);

    commands.extend([
        Command::CreateBuffer(
            items_buf,
            BufferDesc {
                size: item_raw.len() as u64,
                usage: BufferUsage::STORAGE | BufferUsage::COPY_DST,
            },
        ),
        Command::WriteBuffer {
            buffer: items_buf,
            offset: 0,
            bytes: items_range,
        },
        Command::CreateBuffer(
            draws_buf,
            BufferDesc {
                size: draws_bytes,
                usage: BufferUsage::STORAGE
                    | BufferUsage::INDIRECT
                    | BufferUsage::COPY_DST
                    | BufferUsage::COPY_SRC,
            },
        ),
        Command::WriteBuffer {
            buffer: draws_buf,
            offset: 0,
            bytes: zero_draws,
        },
        Command::CreateBuffer(
            count_buf,
            BufferDesc {
                size: 4,
                usage: BufferUsage::STORAGE | BufferUsage::COPY_DST | BufferUsage::COPY_SRC,
            },
        ),
    ]);

    let cull_pass = CullPass::new(cull_handles);
    cull_pass.emit_dispatch(
        cam,
        &CullBindings {
            bind_group: Handle::new(200, 1),
            items_buffer: items_buf,
            items_bytes: item_raw.len() as u64,
            hiz_full_view: pyramid.full_view,
            draws_buffer: draws_buf,
            draws_bytes,
            counter_buffer: count_buf,
        },
        50,
        &mut commands,
        &mut bytes,
    );

    commands.push(Command::ReadBuffer {
        buffer: draws_buf,
        offset: 0,
        size: draws_bytes,
        into: 101,
    });
    commands.push(Command::ReadBuffer {
        buffer: count_buf,
        offset: 0,
        size: 4,
        into: 102,
    });

    let frame = Frame { commands, bytes };
    gpu.submit(SubmissionId(1), &frame);
    let mut got_draws = None;
    let mut got_count = None;
    for _ in 0..10_000 {
        for reply in gpu.poll() {
            match reply.body {
                ReplyBody::BufferReadback { id: 101, bytes } => got_draws = Some(bytes),
                ReplyBody::BufferReadback { id: 102, bytes } => got_count = Some(bytes),
                ReplyBody::Refused(r) => {
                    panic!("GPU refused cmd {}: {}", r.command_index, r.reason)
                }
                ReplyBody::Fault { reason, .. } => panic!("GPU fault: {reason}"),
                _ => {}
            }
        }
        if got_draws.is_some() && got_count.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }

    let count_bytes = got_count.expect("counter readback");
    let draw_count = u32::from_le_bytes([
        count_bytes[0],
        count_bytes[1],
        count_bytes[2],
        count_bytes[3],
    ]);
    let draws_bytes = got_draws.expect("draws readback");
    let all_draws: Vec<DrawIndexedIndirectArgs> = draws_bytes
        .chunks_exact(DrawIndexedIndirectArgs::BYTE_SIZE)
        .map(|c| DrawIndexedIndirectArgs::from_le_bytes(c).unwrap())
        .collect();
    let result_draws = match cam.mode {
        CullMode::FixedSlot => all_draws,
        CullMode::Compacted => all_draws[..draw_count as usize].to_vec(),
    };
    (result_draws, draw_count)
}

#[test]
fn gpu_hiz_and_indirect_cull_parity() {
    let hiz_size = [13u32, 9u32]; // Both dimensions odd: exercises full-pass NPOT 3-tap Hi-Z!
    assert_eq!(hiz_mip_count(13, 9), 4);
    let depth_mip0 = expected_npot_depth_mip0(hiz_size[0], hiz_size[1]);
    let cpu_hiz = cpu_build_hiz(&depth_mip0, hiz_size[0], hiz_size[1]).expect("cpu Hi-Z");
    assert_eq!(cpu_hiz.len(), 4);
    assert_eq!(cpu_hiz[3], vec![0.0]); // Conservative min propagates 0.0 gap to top 1x1 mip!

    let (vp, p00, p11) =
        perspective_reverse_z(core::f32::consts::FRAC_PI_2, 13.0 / 9.0, 0.1, [0.0, 0.0]);
    let items = make_test_items();

    // 1. Primary portable mode: CullMode::FixedSlot.
    let cam_fixed = CullCamera::from_perspective(
        identity_mat4(),
        vp,
        [0.0, 0.0, 0.0],
        [0.1, p00, p11],
        [0.0, 0.0],
        hiz_size,
        (CullMode::FixedSlot, items.len() as u32),
    );
    let (cpu_fixed, cpu_count) = cpu_cull_reference(&cam_fixed, &items, &cpu_hiz);
    let (gpu_fixed, gpu_count) =
        run_gpu_hiz_and_cull(HIZ_DOWNSAMPLE_SHADER, CULL_SHADER, &cam_fixed, &items);
    assert_eq!(gpu_count, cpu_count);
    assert_eq!(
        gpu_fixed, cpu_fixed,
        "FixedSlot GPU draws must match CPU oracle 100%"
    );

    // Verify specific cluster visibility semantics:
    assert_eq!(gpu_fixed[0].instance_count, 1, "in-front cluster visible");
    assert_eq!(
        gpu_fixed[1].instance_count, 0,
        "behind-wall cluster Hi-Z occluded"
    );
    assert_eq!(
        gpu_fixed[2].instance_count, 0,
        "off-left cluster frustum culled"
    );
    assert_eq!(
        gpu_fixed[3].instance_count, 0,
        "backfacing cluster cone culled"
    );
    assert_eq!(
        gpu_fixed[4].instance_count, 1,
        "large-radius perspective cone guard keeps visible"
    );
    assert_eq!(
        gpu_fixed[5].instance_count, 1,
        "near-plane guard keeps visible"
    );
    assert_eq!(
        gpu_fixed[6].instance_count, 1,
        "non-uniform scale skips cone test"
    );
    assert_eq!(
        gpu_fixed[7].instance_count, 1,
        "negative-det skips cone test"
    );
    assert_eq!(
        gpu_fixed[8].instance_count, 1,
        "double-sided skips cone test"
    );
    assert_eq!(gpu_fixed[9].instance_count, 1, "open right gap visible");

    // 2. Opt-in compacted mode: CullMode::Compacted (sorted comparison for atomic order).
    let cam_compacted = CullCamera {
        mode: CullMode::Compacted,
        ..cam_fixed
    };
    let (mut cpu_comp, cpu_comp_count) = cpu_cull_reference(&cam_compacted, &items, &cpu_hiz);
    let (mut gpu_comp, gpu_comp_count) =
        run_gpu_hiz_and_cull(HIZ_DOWNSAMPLE_SHADER, CULL_SHADER, &cam_compacted, &items);
    assert_eq!(gpu_comp_count, cpu_comp_count);
    let key = |d: &DrawIndexedIndirectArgs| (d.first_instance, d.first_index, d.base_vertex);
    cpu_comp.sort_by_key(key);
    gpu_comp.sort_by_key(key);
    assert_eq!(
        gpu_comp, cpu_comp,
        "Compacted GPU draws must match CPU oracle 100%"
    );

    // 3. Orthographic bypass skips Hi-Z (behind-wall item 1 becomes visible).
    let cam_ortho = CullCamera {
        is_ortho: true,
        ..cam_fixed
    };
    let (cpu_ortho, _) = cpu_cull_reference(&cam_ortho, &items, &cpu_hiz);
    let (gpu_ortho, _) =
        run_gpu_hiz_and_cull(HIZ_DOWNSAMPLE_SHADER, CULL_SHADER, &cam_ortho, &items);
    assert_eq!(gpu_ortho, cpu_ortho);
    assert_eq!(gpu_ortho[1].instance_count, 1, "ortho mode bypasses Hi-Z");
}

#[test]
fn seeded_max_hiz_and_missing_guards_diverge_from_oracle() {
    let hiz_size = [13u32, 9u32];
    let (vp, p00, p11) =
        perspective_reverse_z(core::f32::consts::FRAC_PI_2, 13.0 / 9.0, 0.1, [0.0, 0.0]);
    let items = make_test_items();
    let cam = CullCamera::from_perspective(
        identity_mat4(),
        vp,
        [0.0, 0.0, 0.0],
        [0.1, p00, p11],
        [0.0, 0.0],
        hiz_size,
        (CullMode::FixedSlot, items.len() as u32),
    );

    // Seeded fault 1: max Hi-Z reduction (instead of conservative reverse-Z min) pops item 9 in the open gap!
    let bad_max_hiz = HIZ_DOWNSAMPLE_SHADER
        .replace("var d = 1.0;", "var d = 0.0;")
        .replace("d = min(d,", "d = max(d,");
    assert_ne!(bad_max_hiz, HIZ_DOWNSAMPLE_SHADER);
    let (gpu_max_hiz, _) = run_gpu_hiz_and_cull(&bad_max_hiz, CULL_SHADER, &cam, &items);
    assert_eq!(
        gpu_max_hiz[9].instance_count, 0,
        "seeded max-Hi-Z must falsely pop open-gap cluster 9"
    );

    // Seeded fault 2: dropping near-plane guard culls near-plane overlapping cluster 5!
    let bad_no_near =
        CULL_SHADER.replace("if (d - world_radius > cam.near_plane) {", "if (true) {");
    assert_ne!(bad_no_near, CULL_SHADER);
    // For item 5 (d = 0.15, r = 0.10 -> d - r = 0.05 > 0 -> z_near = 2.0 > 0.5), make a cluster with d < r
    // so d - r < 0 -> negative z_near < hiz_min!
    let mut near_items = items.clone();
    near_items[5].bound_radius = 0.25; // d = 0.15, r = 0.25 -> d - r = -0.10 < 0 -> z_near = -1.0 < hiz_min!
    let (gpu_good_near, _) =
        run_gpu_hiz_and_cull(HIZ_DOWNSAMPLE_SHADER, CULL_SHADER, &cam, &near_items);
    let (gpu_bad_near, _) =
        run_gpu_hiz_and_cull(HIZ_DOWNSAMPLE_SHADER, &bad_no_near, &cam, &near_items);
    assert_eq!(
        gpu_good_near[5].instance_count, 1,
        "near-plane guard keeps straddling sphere visible"
    );
    assert_eq!(
        gpu_bad_near[5].instance_count, 0,
        "seeded missing near-plane guard falsely culls straddling sphere"
    );

    // Seeded fault 3: dropping `+ world_radius` from Kapoulkine perspective cone pops item 4!
    let bad_no_radius = CULL_SHADER.replace(
        "item.cone_cutoff * length(v) + world_radius",
        "item.cone_cutoff * length(v)",
    );
    assert_ne!(bad_no_radius, CULL_SHADER);
    let (gpu_bad_cone, _) =
        run_gpu_hiz_and_cull(HIZ_DOWNSAMPLE_SHADER, &bad_no_radius, &cam, &items);
    assert_eq!(
        gpu_bad_cone[4].instance_count, 0,
        "seeded cone missing +world_radius must falsely pop cluster 4"
    );
}

#[test]
fn seeded_corrupt_excm1_and_invalid_meshes_refused() {
    let (verts, indices) = build_subdivided_grid(4, false);
    let mesh = build_clustered_mesh(&verts, &indices, BuildOptions::default()).unwrap();
    let valid_bytes = encode_excm1(&mesh).unwrap();

    // Bad magic.
    let mut bad_magic = valid_bytes.clone();
    bad_magic[0] = b'X';
    assert_eq!(decode_excm1(&bad_magic), Err(ClusterError::BadMagic));

    // Bad version.
    let mut bad_ver = valid_bytes.clone();
    bad_ver[8..12].copy_from_slice(&2u32.to_le_bytes());
    assert_eq!(
        decode_excm1(&bad_ver),
        Err(ClusterError::UnsupportedVersion(2))
    );

    // Non-zero reserved.
    let mut bad_res = valid_bytes.clone();
    bad_res[12..16].copy_from_slice(&1u32.to_le_bytes());
    assert_eq!(
        decode_excm1(&bad_res),
        Err(ClusterError::NonZeroReserved(1))
    );

    // Header bomb (>128 MiB) refused via checked u64 math BEFORE allocation!
    let mut bomb = vec![0u8; 32];
    bomb[0..8].copy_from_slice(&EXCM1_MAGIC);
    bomb[8..12].copy_from_slice(&1u32.to_le_bytes());
    bomb[16..20].copy_from_slice(&u32::MAX.to_le_bytes()); // huge vertex_count
    bomb[28..32].copy_from_slice(&1u32.to_le_bytes()); // lod_count = 1
    assert!(matches!(
        decode_excm1(&bomb),
        Err(ClusterError::PayloadTooLarge(_))
    ));

    // Truncated payload refused.
    assert!(matches!(
        decode_excm1(&valid_bytes[..valid_bytes.len() - 4]),
        Err(ClusterError::LengthMismatch { .. })
    ));

    // Non-monotonic LOD error refused.
    let mut bad_lod = mesh.clone();
    bad_lod.lods[0].error = 0.25;
    assert!(matches!(
        encode_excm1(&bad_lod),
        Err(ClusterError::NonMonotonicLodError { .. })
    ));

    // Violated sphere enclosure refused.
    let mut bad_sphere = mesh.clone();
    bad_sphere.clusters[0].bound_radius = 0.0;
    assert!(matches!(
        encode_excm1(&bad_sphere),
        Err(ClusterError::SphereEnclosureViolated { .. })
    ));

    // Invalid builder inputs refused.
    assert_eq!(
        build_clustered_mesh(&[], &[], BuildOptions::default()),
        Err(ClusterError::EmptyMesh)
    );
    assert!(matches!(
        build_clustered_mesh(&verts, &[0, 1], BuildOptions::default()),
        Err(ClusterError::InvalidIndexCount(2))
    ));
    assert!(matches!(
        build_clustered_mesh(&verts, &[0, 1, 9999], BuildOptions::default()),
        Err(ClusterError::IndexOutOfBounds { .. })
    ));
    let mut nan_verts = verts.clone();
    nan_verts[0].pos[0] = f32::NAN;
    assert!(matches!(
        build_clustered_mesh(&nan_verts, &indices, BuildOptions::default()),
        Err(ClusterError::NonFiniteData(_))
    ));
    assert!(matches!(
        build_clustered_mesh(
            &verts,
            &indices,
            BuildOptions {
                max_lods: 5,
                ..BuildOptions::default()
            }
        ),
        Err(ClusterError::InvalidLodCount(5))
    ));
}
