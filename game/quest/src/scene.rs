//! Indexed, textured geometry shared by both views of a frame.
//! Positions and normals are in model space. Colours and lighting are linear.
use crate::{xr, Result};
use glam::{Mat4, Quat, Vec3, Vec4};
use glow::{self as gl, HasContext};

const VERTEX: &str = r#"layout(location=0) in vec3 position;
layout(location=1) in vec3 normal;
layout(location=2) in vec4 color;
layout(location=3) in vec2 uv;
#ifdef STEREO
layout(num_views=2) in;
uniform mat4 cameras[2];
#define camera cameras[gl_ViewID_OVR]
#define eye origins[gl_ViewID_OVR]
#else
uniform mat4 camera;
#define eye origins[0]
#endif
uniform vec3 origins[2];
out vec3 to_eye;
uniform mat4 model,sun;
out vec3 shadow_coord;
out vec3 n,world;
out mediump vec4 tint;
out vec2 st;
void main(){
 vec4 p=model*vec4(position,1.);
 to_eye=eye-p.xyz; world=p.xyz; shadow_coord=(sun*p).xyz*.5+.5;
 gl_Position=camera*p;
 mat3 m=mat3(model);
 n=m*(normal/max(vec3(dot(m[0],m[0]),dot(m[1],m[1]),dot(m[2],m[2])),vec3(1e-9)));
 tint=color; st=uv;
}"#;
const FRAGMENT: &str = r#"uniform sampler2D image;
uniform sampler2DShadow shade;
in vec3 shadow_coord;
uniform mediump vec4 base;
in vec3 to_eye;
uniform mediump vec3 sunlight;
uniform mediump vec4 surface;
uniform vec4 emission;
uniform vec4 crop;
in mediump vec4 tint;
in vec2 st;
in vec3 n,world;
out vec4 result;
void main(){
#ifdef SOLID
 mediump vec4 c=base*tint;
#else
#ifdef OPAQUE
 if(emission.w == -2.){ result=vec4(0.); return; }
#endif
 mediump vec4 c=texture(image,crop.xy+st*crop.zw)*base*tint;
#endif
#ifndef OPAQUE
 if(c.a<0.04) discard;
#endif
#ifndef SOLID
 if(emission.w>=0.){
#endif
 // Normalize in high precision before narrowing. Scaled normals and world
 // coordinates can overflow the range of a mediump dot product.
 mediump vec3 N=normalize(n);
 mediump float light=max(dot(N,sunlight),0.);
 mediump vec3 ambient=mix(vec3(.23,.20,.18),vec3(.49,.56,.61),.5+.5*N.y);
 mediump float vis=1.;
 if(light>0. && all(lessThan(abs(shadow_coord-.5),vec3(.499)))){
 vec3 coord=shadow_coord-vec3(0.,0.,.0006+.0009*(1.-light));
 vec2 delta=vec2(.00045,.00045);
 vis=.25*(texture(shade,coord+vec3(delta,0.))+texture(shade,coord-vec3(delta,0.))
 +texture(shade,coord+vec3(delta.x,-delta.y,0.))+texture(shade,coord+vec3(-delta.x,delta.y,0.)));
 }
 // Approximate the broad sky reflection as well as a directional highlight.
 mediump vec3 V=normalize(to_eye);
 mediump float metal=surface.y;
 mediump float nh=max(dot(N,normalize(V+sunlight)),0.);
 mediump float gloss=surface.x;
 mediump float lobe=pow(nh,surface.z)*surface.w;
 mediump float rim=1.-max(dot(V,N),0.);
 mediump vec3 spec=mix(vec3(.045),c.rgb,metal);
 mediump vec3 sky=mix(vec3(.17,.13,.09),vec3(.64,.76,.86),smoothstep(-.25,.6,reflect(-V,N).y));
 c.rgb=c.rgb*(1.-metal)*(ambient+vec3(.49,.45,.42)*light*vis)
       +spec*(sky*(.32+.68*metal)+lobe*light*vis)
       +sky*(rim*rim*rim*.09*gloss);
 c.rgb=c.rgb/(1.+max(c.rgb-.7,vec3(0.))*.42);
#ifndef SOLID
 if(emission.w>0.){
 vec2 grid=abs(fract(world.xz/emission.w+.5)-.5);
 c.rgb*=mix(.68,1.,smoothstep(.0,.012,min(grid.x,grid.y)));
 }
 }
#endif
#ifdef OPAQUE
 result=vec4(c.rgb+emission.xyz,1.);
#else
 result=vec4(c.rgb+emission.xyz,c.a);
#endif
}"#;

pub struct Geometry {
    center: Vec3,
    half: Vec3,
    vao: gl::VertexArray,
    count: i32,
    index_type: u32,
}
// A box can be rejected only when a complete face plane separates it
// from the view. Stereo takes the union, including objects in just one eye.
fn visible(clip: Mat4, center: Vec3, half: Vec3) -> bool {
    let w = clip.row(3);
    for i in 0..3 {
        for plane in [w + clip.row(i), w - clip.row(i)] {
            if plane.dot(center.extend(1.)) + plane.truncate().abs().dot(half) < 0. {
                return false;
            }
        }
    }
    true
}
#[derive(Clone, Copy)]
pub enum Shadow {
    /// Use the visible mesh.
    Mesh,
    /// A position-only mesh in the same local space.
    Proxy(usize),
    /// No shadow, or included in another draw's proxy.
    None,
}
#[derive(Clone, Copy)]
pub struct Draw<T = gl::Texture> {
    pub shadow: Shadow,
    pub mesh: usize,
    pub model: Mat4,
    pub color: [f32; 4],
    pub emission: [f32; 3],
    pub texture: Option<T>,
    pub crop: [f32; 4],
    pub roughness: f32,
    pub metallic: f32,
    /// Opaque surfaces can use early depth rejection on tile GPUs.
    pub opaque: bool,
    /// Transparent surfaces are sorted and tested without writing depth.
    pub blend: bool,
    /// Write transparent black to the projection where this mesh passes depth.
    pub window: bool,
    pub double_sided: bool,
    /// Negative for unlit geometry. Positive values set the grid spacing in metres.
    pub grid: f32,
}
impl<T> Draw<T> {
    pub fn new(mesh: usize, model: Mat4) -> Self {
        Self {
            mesh,
            shadow: Shadow::Mesh,
            model,
            color: [1.; 4],
            emission: [0.; 3],
            texture: None,
            crop: [0., 0., 1., 1.],
            grid: 0.,
            roughness: 0.8,
            metallic: 0.,
            opaque: false,
            blend: false,
            window: false,
            double_sided: true,
        }
    }
}
pub struct Renderer {
    depth: gl::Program,
    fb: gl::Framebuffer,
    map: gl::Texture,
    sun: Mat4,
    casters: Vec<(usize, Mat4, bool)>,

    shadow_view: gl::UniformLocation,
    shadow_model: gl::UniformLocation,
    mono: [Pass; 3],
    stereo: Option<[Pass; 3]>,
    meshes: Vec<Geometry>,
    white: gl::Texture,
}
struct Pass {
    eye: gl::UniformLocation,
    sunlight: gl::UniformLocation,
    surface: gl::UniformLocation,
    light: gl::UniformLocation,
    program: gl::Program,
    camera: gl::UniformLocation,
    model: gl::UniformLocation,
    base: gl::UniformLocation,
    emission: gl::UniformLocation,
    crop: Option<gl::UniformLocation>,
}
/// An asymmetric frustum from the runtime's four signed eye angles.
pub fn camera(view: &xr::View, near: f32, far: f32) -> Mat4 {
    let f = view.fov;
    let [l, r, d, u] = [f.angle_left, f.angle_right, f.angle_down, f.angle_up].map(f32::tan);
    let p = Mat4::from_cols(
        Vec4::X * (2. / (r - l)),
        Vec4::Y * (2. / (u - d)),
        Vec4::new(
            (r + l) / (r - l),
            (u + d) / (u - d),
            -(far + near) / (far - near),
            -1.,
        ),
        Vec4::Z * (-2. * far * near / (far - near)),
    );
    let t = view.pose.position;
    let q = view.pose.orientation;
    p * Mat4::from_rotation_translation(
        Quat::from_xyzw(q.x, q.y, q.z, q.w),
        Vec3::new(t.x, t.y, t.z),
    )
    .inverse()
}
/// Upload top-to-bottom RGBA bytes. The context owns all resources until session teardown.
pub fn texture(gl: &gl::Context, w: u32, h: u32, pixels: &[u8]) -> Result<gl::Texture> {
    if pixels.len() != w as usize * h as usize * 4 {
        return Err("RGBA texture length".into());
    }
    // SAFETY: one complete, tightly packed RGBA image on the current context.
    unsafe {
        let t = gl.create_texture()?;
        gl.bind_texture(gl::TEXTURE_2D, Some(t));
        gl.tex_image_2d(
            gl::TEXTURE_2D,
            0,
            gl::SRGB8_ALPHA8 as i32,
            w as i32,
            h as i32,
            0,
            gl::RGBA,
            gl::UNSIGNED_BYTE,
            gl::PixelUnpackData::Slice(Some(pixels)),
        );
        gl.generate_mipmap(gl::TEXTURE_2D);
        if w > 1
            && h > 1
            && gl
                .supported_extensions()
                .iter()
                .any(|s| s.ends_with("EXT_texture_filter_anisotropic"))
        {
            gl.tex_parameter_f32(gl::TEXTURE_2D, 0x84FE, gl.get_parameter_f32(0x84FF).min(4.));
        }
        for k in [gl::TEXTURE_WRAP_S, gl::TEXTURE_WRAP_T] {
            gl.tex_parameter_i32(gl::TEXTURE_2D, k, gl::CLAMP_TO_EDGE as i32);
        }
        gl.tex_parameter_i32(
            gl::TEXTURE_2D,
            gl::TEXTURE_MIN_FILTER,
            gl::LINEAR_MIPMAP_LINEAR as i32,
        );
        Ok(t)
    }
}
// 0xffff can be interpreted as a restart marker. Keep the original
// u32 stream whenever the mesh needs that index or a larger one.
fn short_indices(indices: &[u32]) -> Option<Vec<u16>> {
    indices
        .iter()
        .all(|&i| i < u32::from(u16::MAX))
        .then(|| indices.iter().map(|&i| i as u16).collect())
}

impl Renderer {
    pub fn new(gl: &gl::Context) -> Result<Self> {
        // SAFETY: the game creates this renderer on the current GL thread.
        unsafe {
            let link = |vertex: &str, fragment: &str| -> Result<gl::Program> {
                let program = gl.create_program()?;
                for (kind, text) in [(gl::VERTEX_SHADER, vertex), (gl::FRAGMENT_SHADER, fragment)] {
                    let s = gl.create_shader(kind)?;
                    #[cfg(windows)]
                    let header = if text.starts_with("#define STEREO") {
                        "#version 430 core\n#extension GL_OVR_multiview2 : require\n"
                    } else {
                        "#version 430 core\n"
                    };
                    #[cfg(target_os = "android")]
                    let header = {
                        let extension = if text.starts_with("#define STEREO") {
                            "#extension GL_OVR_multiview2 : require\n"
                        } else {
                            ""
                        };
                        format!("#version 300 es\n{extension}precision highp float;\nprecision highp sampler2DShadow;\n")
                    };
                    gl.shader_source(s, &format!("{header}{text}"));
                    gl.compile_shader(s);
                    if !gl.get_shader_compile_status(s) {
                        let error = gl.get_shader_info_log(s);
                        gl.delete_shader(s);
                        gl.delete_program(program);
                        return Err(error.into());
                    }
                    gl.attach_shader(program, s);
                    gl.delete_shader(s);
                }
                gl.link_program(program);
                if !gl.get_program_link_status(program) {
                    let error = gl.get_program_info_log(program);
                    gl.delete_program(program);
                    return Err(error.into());
                }
                Ok(program)
            };
            let pass = |stereo: bool, opaque: bool, solid: bool| -> Result<Pass> {
                let vertex = if stereo {
                    format!("#define STEREO\n{VERTEX}")
                } else {
                    VERTEX.to_owned()
                };
                let fragment = if solid {
                    format!("#define OPAQUE\n#define SOLID\n{FRAGMENT}")
                } else if opaque {
                    format!("#define OPAQUE\n{FRAGMENT}")
                } else {
                    FRAGMENT.to_owned()
                };
                let program = link(&vertex, &fragment)?;
                gl.use_program(Some(program));
                gl.uniform_1_i32(gl.get_uniform_location(program, "shade").as_ref(), 1);
                let loc = |name| {
                    gl.get_uniform_location(program, name)
                        .ok_or_else(|| format!("missing {name}"))
                };
                Ok(Pass {
                    program,
                    light: loc("sun")?,
                    eye: loc("origins[0]")?,
                    sunlight: loc("sunlight")?,
                    surface: loc("surface")?,
                    camera: loc(if stereo { "cameras[0]" } else { "camera" })?,
                    model: loc("model")?,
                    base: loc("base")?,
                    emission: loc("emission")?,
                    crop: if solid { None } else { Some(loc("crop")?) },
                })
            };
            let passes = |stereo| -> Result<_> {
                Ok([
                    pass(stereo, true, true)?,
                    pass(stereo, true, false)?,
                    pass(stereo, false, false)?,
                ])
            };
            let mono = passes(false)?;
            let stereo = if gl.supported_extensions().contains("GL_OVR_multiview2") {
                passes(true)
                    .map_err(|e| crate::log(true, &format!("stereo shader: {e}")))
                    .ok()
            } else {
                None
            };
            let depth = link(
                "layout(location=0) in vec3 position; uniform mat4 model,camera; void main(){gl_Position=camera*model*vec4(position,1.);}",
                "void main(){}",
            )?;
            let map = gl.create_texture()?;
            gl.bind_texture(gl::TEXTURE_2D, Some(map));
            gl.tex_storage_2d(gl::TEXTURE_2D, 1, gl::DEPTH_COMPONENT24, 1024, 1024);
            for (k, v) in [
                (gl::TEXTURE_COMPARE_MODE, gl::COMPARE_REF_TO_TEXTURE),
                (gl::TEXTURE_MIN_FILTER, gl::LINEAR),
                (gl::TEXTURE_MAG_FILTER, gl::LINEAR),
            ] {
                gl.tex_parameter_i32(gl::TEXTURE_2D, k, v as i32);
            }
            let fb = gl.create_framebuffer()?;
            let before = gl.get_parameter_framebuffer(gl::FRAMEBUFFER_BINDING);
            gl.bind_framebuffer(gl::FRAMEBUFFER, Some(fb));
            gl.framebuffer_texture_2d(
                gl::FRAMEBUFFER,
                gl::DEPTH_ATTACHMENT,
                gl::TEXTURE_2D,
                Some(map),
                0,
            );
            gl.draw_buffers(&[gl::NONE]);
            gl.read_buffer(gl::NONE);
            if gl.check_framebuffer_status(gl::FRAMEBUFFER) != gl::FRAMEBUFFER_COMPLETE {
                return Err("shadow framebuffer incomplete".into());
            }
            gl.disable(gl::CULL_FACE);
            gl.bind_framebuffer(gl::FRAMEBUFFER, before);
            Ok(Self {
                depth,
                fb,
                map,
                sun: Mat4::IDENTITY,
                casters: vec![],
                mono,
                stereo,
                shadow_view: gl.get_uniform_location(depth, "camera").unwrap(),
                shadow_model: gl.get_uniform_location(depth, "model").unwrap(),
                meshes: Vec::new(),
                white: texture(gl, 1, 1, &[255; 4])?,
            })
        }
    }
    /// Vertices are XYZ, normal, RGBA, UV. Indices address whole vertices.
    pub fn upload(
        &mut self,
        gl: &gl::Context,
        vertices: &[[f32; 12]],
        indices: &[u32],
    ) -> Result<usize> {
        self.upload_mesh(gl, vertices, indices)
    }
    /// Upload positions for a depth-only pass. Use the result as Shadow::Proxy.
    pub fn upload_shadow(
        &mut self,
        gl: &gl::Context,
        positions: &[[f32; 3]],
        indices: &[u32],
    ) -> Result<usize> {
        self.upload_mesh(gl, positions, indices)
    }
    fn upload_mesh<const N: usize>(
        &mut self,
        gl: &gl::Context,
        vertices: &[[f32; N]],
        indices: &[u32],
    ) -> Result<usize> {
        if indices.iter().any(|i| *i as usize >= vertices.len()) {
            return Err("mesh index out of range".into());
        }
        // SAFETY: the vertex layout and checked index buffer agree with the shader.
        unsafe {
            let vao = gl.create_vertex_array()?;
            gl.bind_vertex_array(Some(vao));
            let compact = short_indices(indices);
            let (index_type, index_bytes): (u32, &[u8]) = match &compact {
                Some(short) => (gl::UNSIGNED_SHORT, bytemuck::cast_slice(short)),
                None => (gl::UNSIGNED_INT, bytemuck::cast_slice(indices)),
            };
            for (target, bytes) in [
                (
                    gl::ARRAY_BUFFER,
                    bytemuck::cast_slice(vertices.as_flattened()),
                ),
                (gl::ELEMENT_ARRAY_BUFFER, index_bytes),
            ] {
                let buffer = gl.create_buffer()?;
                gl.bind_buffer(target, Some(buffer));
                gl.buffer_data_u8_slice(target, bytes, gl::STATIC_DRAW);
            }
            for (slot, size, offset) in [(0, 3, 0), (1, 3, 12), (2, 4, 24), (3, 2, 40)] {
                if offset >= (N * 4) as i32 {
                    break;
                }
                gl.enable_vertex_attrib_array(slot);
                gl.vertex_attrib_pointer_f32(slot, size, gl::FLOAT, false, (N * 4) as i32, offset);
            }
            let mut lo = Vec3::splat(f32::INFINITY);
            let mut hi = Vec3::splat(f32::NEG_INFINITY);
            for v in vertices {
                let p = Vec3::new(v[0], v[1], v[2]);
                lo = lo.min(p);
                hi = hi.max(p);
            }
            self.meshes.push(Geometry {
                center: (lo + hi) * 0.5,
                half: (hi - lo) * 0.5,
                vao,
                count: indices.len() as i32,
                index_type,
            });
            Ok(self.meshes.len() - 1)
        }
    }
    /// One directional shadow per frame, shared by both eyes.
    pub fn shadow(&mut self, gl: &gl::Context, sun: Mat4, list: &[Draw]) {
        let casters = list
            .iter()
            .filter(|item| item.grid >= 0. && item.color[3] > 0.9 && !item.blend)
            .filter_map(|d| {
                let mesh = match d.shadow {
                    Shadow::Mesh => d.mesh,
                    Shadow::Proxy(mesh) => mesh,
                    Shadow::None => return None,
                };
                Some((mesh, d.model, d.double_sided))
            });
        if self.sun == sun
            && !self.casters.is_empty()
            && self.casters.iter().copied().eq(casters.clone())
        {
            return;
        }
        self.casters.clear();
        self.casters.extend(casters);
        self.sun = sun;
        // SAFETY: this framebuffer has a complete depth attachment. Restore the eye target.
        unsafe {
            let before = gl.get_parameter_framebuffer(gl::FRAMEBUFFER_BINDING);
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(gl::VIEWPORT, &mut viewport);
            gl.bind_framebuffer(gl::FRAMEBUFFER, Some(self.fb));
            gl.viewport(0, 0, 1024, 1024);
            gl.enable(gl::DEPTH_TEST);
            gl.depth_mask(true);
            gl.clear(gl::DEPTH_BUFFER_BIT);
            gl.use_program(Some(self.depth));
            gl.uniform_matrix_4_f32_slice(Some(&self.shadow_view), false, &sun.to_cols_array());
            gl.cull_face(gl::BACK);
            let mut last = None;
            for &(mesh, model, double_sided) in &self.casters {
                let geometry = &self.meshes[mesh];
                if !visible(sun * model, geometry.center, geometry.half) {
                    continue;
                }
                if last != Some((mesh, double_sided)) {
                    if double_sided {
                        gl.disable(gl::CULL_FACE);
                    } else {
                        gl.enable(gl::CULL_FACE);
                    }
                    gl.bind_vertex_array(Some(geometry.vao));
                    last = Some((mesh, double_sided));
                }
                gl.uniform_matrix_4_f32_slice(
                    Some(&self.shadow_model),
                    false,
                    &model.to_cols_array(),
                );
                gl.draw_elements(gl::TRIANGLES, geometry.count, geometry.index_type, 0);
            }
            gl.bind_framebuffer(gl::FRAMEBUFFER, before);
            gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
        }
    }
    pub fn draw(&self, gl: &gl::Context, camera: Mat4, list: &[Draw]) {
        self.render(gl, &self.mono, &[camera], list);
    }
    pub fn supports_multiview(&self) -> bool {
        self.stereo.is_some()
    }
    pub fn draw_stereo(&self, gl: &gl::Context, cameras: [Mat4; 2], list: &[Draw]) -> Result<()> {
        self.render(
            gl,
            self.stereo.as_ref().ok_or("no stereo program")?,
            &cameras,
            list,
        );
        Ok(())
    }
    fn render(&self, gl: &gl::Context, passes: &[Pass; 3], cameras: &[Mat4], list: &[Draw]) {
        // SAFETY: the session keeps this program, its uniforms and geometry alive for both eyes.
        unsafe {
            gl.enable(gl::DEPTH_TEST);
            gl.depth_mask(true);
            gl.clear_color(0.85, 0.76, 0.6, 1.);
            gl.clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            let sun = -self.sun.row(2).truncate().normalize_or_zero();
            let mut origins = [[0.; 3]; 2];
            let mut matrices = [[0.; 16]; 2];
            for (i, camera) in cameras.iter().enumerate() {
                // A perspective camera's centre projects to (0,0,z,0).
                let point = camera.inverse() * Vec4::Z;
                if point.w.abs() > 1e-6 {
                    origins[i] = (point.truncate() / point.w).to_array();
                }
                matrices[i] = camera.to_cols_array();
            }
            gl.cull_face(gl::BACK);
            // Solid, general opaque, cutout and blended. The last two share a shader,
            // but only blended draws are sorted by depth and disable depth writes.
            let mut buckets: [Vec<&Draw>; 4] = Default::default();
            for item in list {
                let geometry = &self.meshes[item.mesh];
                if cameras
                    .iter()
                    .any(|eye| visible(*eye * item.model, geometry.center, geometry.half))
                {
                    let bucket = if item.window {
                        1
                    } else if item.blend || item.color[3] < 1. {
                        3
                    } else if !item.opaque {
                        2
                    } else if item.texture.is_none() && item.grid == 0. {
                        0
                    } else {
                        1
                    };
                    buckets[bucket].push(item);
                }
            }
            buckets[0].sort_unstable_by_key(|d| (d.double_sided, d.mesh));
            buckets[1].sort_unstable_by_key(|d| (d.double_sided, d.texture.map(|t| t.0), d.mesh));
            let depth =
                |d: &&Draw| (cameras[0] * d.model * self.meshes[d.mesh].center.extend(1.)).w;
            buckets[3].sort_by(|a, b| depth(b).total_cmp(&depth(a)));
            for (index, items) in buckets.iter().enumerate() {
                if items.is_empty() {
                    continue;
                }
                let pass = &passes[index.min(2)];
                gl.depth_mask(index != 3);
                let opaque = index < 2;
                if opaque {
                    gl.disable(gl::BLEND);
                } else {
                    gl.enable(gl::BLEND);
                }
                gl.blend_func_separate(
                    gl::SRC_ALPHA,
                    gl::ONE_MINUS_SRC_ALPHA,
                    gl::ONE,
                    gl::ONE_MINUS_SRC_ALPHA,
                );
                gl.use_program(Some(pass.program));
                gl.uniform_3_f32_slice(Some(&pass.eye), origins[..cameras.len()].as_flattened());
                gl.uniform_3_f32_slice(Some(&pass.sunlight), &sun.to_array());
                gl.active_texture(gl::TEXTURE1);
                gl.bind_texture(gl::TEXTURE_2D, Some(self.map));
                gl.active_texture(gl::TEXTURE0);
                gl.uniform_matrix_4_f32_slice(Some(&pass.light), false, &self.sun.to_cols_array());
                gl.uniform_matrix_4_f32_slice(
                    Some(&pass.camera),
                    false,
                    matrices[..cameras.len()].as_flattened(),
                );
                let mut vao = None;
                let mut two_sided = None;
                let mut texture = None;
                for item in items {
                    let geometry = &self.meshes[item.mesh];
                    if vao != Some(geometry.vao) {
                        vao = Some(geometry.vao);
                        gl.bind_vertex_array(vao);
                    }
                    if two_sided != Some(item.double_sided) {
                        two_sided = Some(item.double_sided);
                        if item.double_sided {
                            gl.disable(gl::CULL_FACE);
                        } else {
                            gl.enable(gl::CULL_FACE);
                        }
                    }
                    let gloss = 1. - item.roughness.clamp(0.18, 1.);
                    gl.uniform_4_f32(
                        Some(&pass.surface),
                        gloss,
                        item.metallic,
                        8. + gloss * gloss * 120.,
                        0.12 + gloss * gloss * 3.,
                    );
                    let next = Some(item.texture.unwrap_or(self.white));
                    if pass.crop.is_some() && texture != next {
                        gl.bind_texture(gl::TEXTURE_2D, next);
                        texture = next;
                    }
                    gl.uniform_matrix_4_f32_slice(
                        Some(&pass.model),
                        false,
                        &item.model.to_cols_array(),
                    );
                    gl.uniform_4_f32_slice(
                        Some(&pass.base),
                        if item.window { &[0.; 4] } else { &item.color },
                    );
                    if let Some(crop) = &pass.crop {
                        gl.uniform_4_f32_slice(Some(crop), &item.crop);
                    }
                    let [r, g, b] = if item.window { [0.; 3] } else { item.emission };
                    gl.uniform_4_f32(
                        Some(&pass.emission),
                        r,
                        g,
                        b,
                        if item.window { -2. } else { item.grid.max(-1.) },
                    );
                    gl.draw_elements(gl::TRIANGLES, geometry.count, geometry.index_type, 0);
                }
            }
            gl.depth_mask(true);
            gl.disable(gl::CULL_FACE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn index_width_preserves_restart_and_large_indices() {
        assert_eq!(short_indices(&[1, 0, 65534]), Some(vec![1, 0, 65534]));
        assert_eq!(short_indices(&[65535]), None);
        assert_eq!(short_indices(&[65536]), None);
    }
    #[test]
    fn bounded_mesh_culling_preserves_partial_and_single_eye_visibility() {
        let box_at = |x| Mat4::from_translation(Vec3::new(x, 0., 0.));
        let half = Vec3::splat(0.1);
        assert!(visible(box_at(1.09), Vec3::ZERO, half));
        assert!(!visible(box_at(1.11), Vec3::ZERO, half));
        let left = box_at(-0.032);
        let right = box_at(0.032);
        let model = box_at(-1.11);
        assert!(!visible(left * model, Vec3::ZERO, half));
        assert!(visible(right * model, Vec3::ZERO, half));
    }
}
