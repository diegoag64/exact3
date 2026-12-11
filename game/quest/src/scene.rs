//! Indexed, textured geometry shared by both views of a frame.
//! Positions and normals are in model space. Colours and lighting are linear.
use crate::{xr, Result};
use glam::{Mat4, Quat, Vec3, Vec4};
use glow::{self as gl, HasContext};

const VERTEX: &str = r#"layout(location=0) in vec3 position;
layout(location=1) in vec3 normal;
layout(location=2) in vec4 color;
layout(location=3) in vec2 uv;
uniform mat4 camera, model, sun;
out vec3 shadow_coord;
out vec3 n,world;
out vec4 tint;
out vec2 st;
void main(){
 vec4 p=model*vec4(position,1.);
 world=p.xyz; shadow_coord=(sun*p).xyz*.5+.5;
 gl_Position=camera*p;
 mat3 m=mat3(model);
 n=m*(normal/max(vec3(dot(m[0],m[0]),dot(m[1],m[1]),dot(m[2],m[2])),vec3(1e-9)));
 tint=color; st=uv;
}"#;
const FRAGMENT: &str = r#"uniform sampler2D image;
uniform sampler2DShadow shade;
in vec3 shadow_coord;
uniform vec4 base;
uniform vec4 emission;
uniform vec4 crop;
in vec4 tint;
in vec2 st;
in vec3 n,world;
out vec4 result;
void main(){
 vec4 c=texture(image,crop.xy+st*crop.zw)*base*tint;
 if(c.a<0.04) discard;
 if(emission.w>=0.){
 vec3 N=normalize(n);
 float light=max(dot(N,normalize(vec3(.45,1.,.6))),0.);
 vec3 ambient=mix(vec3(.26,.21,.18),vec3(.53,.57,.61),.5+.5*N.y);
 float vis=1.;
 if(all(lessThan(abs(shadow_coord-.5),vec3(.499)))){
 vec3 coord=shadow_coord-vec3(0.,0.,.0006+.0009*(1.-light));
 vec2 delta=vec2(.00045,.00045);
 vis=.25*(texture(shade,coord+vec3(delta,0.))+texture(shade,coord-vec3(delta,0.))
 +texture(shade,coord+vec3(delta.x,-delta.y,0.))+texture(shade,coord+vec3(-delta.x,delta.y,0.)));
 }
 c.rgb*=ambient+vec3(.52,.47,.43)*light*vis;
 c.rgb=c.rgb/(1.+max(c.rgb-.7,vec3(0.))*.42);
 if(emission.w>0.){
 vec2 grid=abs(fract(world.xz/emission.w+.5)-.5);
 c.rgb*=mix(.68,1.,smoothstep(.0,.012,min(grid.x,grid.y)));
 }
 }
 result=vec4(c.rgb+emission.xyz,c.a);
}"#;

pub struct Geometry {
    vao: gl::VertexArray,
    count: i32,
}
#[derive(Clone, Copy)]
pub struct Draw {
    pub mesh: usize,
    pub model: Mat4,
    pub color: [f32; 4],
    pub emission: [f32; 3],
    pub texture: Option<gl::Texture>,
    pub crop: [f32; 4],
    /// Negative for unlit geometry. Positive values set the grid spacing in metres.
    pub grid: f32,
}
impl Draw {
    pub fn new(mesh: usize, model: Mat4) -> Self {
        Self {
            mesh,
            model,
            color: [1.; 4],
            emission: [0.; 3],
            texture: None,
            crop: [0., 0., 1., 1.],
            grid: 0.,
        }
    }
}
pub struct Renderer {
    depth: gl::Program,
    fb: gl::Framebuffer,
    map: gl::Texture,
    sun: Mat4,
    light: gl::UniformLocation,
    shadow_view: gl::UniformLocation,
    shadow_model: gl::UniformLocation,
    program: gl::Program,
    camera: gl::UniformLocation,
    model: gl::UniformLocation,
    base: gl::UniformLocation,
    emission: gl::UniformLocation,
    crop: gl::UniformLocation,
    meshes: Vec<Geometry>,
    white: gl::Texture,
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
impl Renderer {
    pub fn new(gl: &gl::Context) -> Result<Self> {
        // SAFETY: the game creates this renderer on the current GL thread.
        unsafe {
            let link = |vertex: &str, fragment: &str| -> Result<gl::Program> {
                let program = gl.create_program()?;
                for (kind, text) in [(gl::VERTEX_SHADER, vertex), (gl::FRAGMENT_SHADER, fragment)] {
                    let s = gl.create_shader(kind)?;
                    #[cfg(windows)]
                    const HEADER: &str = "#version 430 core\n";
                    #[cfg(target_os = "android")]
                    const HEADER: &str = concat!(
                        "#version 300 es\n",
                        "precision highp float;\n",
                        "precision highp sampler2DShadow;\n"
                    );
                    gl.shader_source(s, &format!("{HEADER}{text}"));
                    gl.compile_shader(s);
                    if !gl.get_shader_compile_status(s) {
                        return Err(gl.get_shader_info_log(s).into());
                    }
                    gl.attach_shader(program, s);
                    gl.delete_shader(s);
                }
                gl.link_program(program);
                if !gl.get_program_link_status(program) {
                    return Err(gl.get_program_info_log(program).into());
                }
                Ok(program)
            };
            let program = link(VERTEX, FRAGMENT)?;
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
            gl.bind_framebuffer(gl::FRAMEBUFFER, before);
            gl.use_program(Some(program));
            gl.uniform_1_i32(gl.get_uniform_location(program, "shade").as_ref(), 1);
            let loc = |name| {
                gl.get_uniform_location(program, name)
                    .ok_or_else(|| format!("missing {name}"))
            };
            Ok(Self {
                depth,
                fb,
                map,
                sun: Mat4::IDENTITY,
                light: loc("sun")?,
                shadow_view: gl.get_uniform_location(depth, "camera").unwrap(),
                shadow_model: gl.get_uniform_location(depth, "model").unwrap(),
                program,
                camera: loc("camera")?,
                model: loc("model")?,
                base: loc("base")?,
                emission: loc("emission")?,
                crop: loc("crop")?,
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
        if indices.iter().any(|i| *i as usize >= vertices.len()) {
            return Err("mesh index out of range".into());
        }
        // SAFETY: the vertex layout and checked index buffer agree with the shader.
        unsafe {
            let vao = gl.create_vertex_array()?;
            gl.bind_vertex_array(Some(vao));
            for (target, bytes) in [
                (gl::ARRAY_BUFFER, bytemuck::cast_slice(vertices)),
                (gl::ELEMENT_ARRAY_BUFFER, bytemuck::cast_slice(indices)),
            ] {
                let buffer = gl.create_buffer()?;
                gl.bind_buffer(target, Some(buffer));
                gl.buffer_data_u8_slice(target, bytes, gl::STATIC_DRAW);
            }
            for (slot, size, offset) in [(0, 3, 0), (1, 3, 12), (2, 4, 24), (3, 2, 40)] {
                gl.enable_vertex_attrib_array(slot);
                gl.vertex_attrib_pointer_f32(slot, size, gl::FLOAT, false, 48, offset);
            }
            self.meshes.push(Geometry {
                vao,
                count: indices.len() as i32,
            });
            Ok(self.meshes.len() - 1)
        }
    }
    /// One directional shadow per frame, shared by both eyes.
    pub fn shadow(&mut self, gl: &gl::Context, sun: Mat4, list: &[Draw]) {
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
            for item in list
                .iter()
                .filter(|item| item.grid >= 0. && item.color[3] > 0.9)
            {
                let geometry = &self.meshes[item.mesh];
                gl.bind_vertex_array(Some(geometry.vao));
                gl.uniform_matrix_4_f32_slice(
                    Some(&self.shadow_model),
                    false,
                    &item.model.to_cols_array(),
                );
                gl.draw_elements(gl::TRIANGLES, geometry.count, gl::UNSIGNED_INT, 0);
            }
            gl.bind_framebuffer(gl::FRAMEBUFFER, before);
            gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
        }
    }
    pub fn draw(&self, gl: &gl::Context, camera: Mat4, list: &[Draw]) {
        // SAFETY: the session keeps this program, its uniforms and geometry alive for both eyes.
        unsafe {
            gl.enable(gl::DEPTH_TEST);
            gl.depth_mask(true);
            gl.clear_color(0.85, 0.76, 0.6, 1.);
            gl.clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            gl.enable(gl::BLEND);
            gl.blend_func(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl.use_program(Some(self.program));
            gl.active_texture(gl::TEXTURE1);
            gl.bind_texture(gl::TEXTURE_2D, Some(self.map));
            gl.active_texture(gl::TEXTURE0);
            gl.uniform_matrix_4_f32_slice(Some(&self.light), false, &self.sun.to_cols_array());
            gl.uniform_matrix_4_f32_slice(Some(&self.camera), false, &camera.to_cols_array());
            for item in list {
                let geometry = &self.meshes[item.mesh];
                gl.bind_vertex_array(Some(geometry.vao));
                gl.bind_texture(gl::TEXTURE_2D, Some(item.texture.unwrap_or(self.white)));
                gl.uniform_matrix_4_f32_slice(
                    Some(&self.model),
                    false,
                    &item.model.to_cols_array(),
                );
                gl.uniform_4_f32_slice(Some(&self.base), &item.color);
                gl.uniform_4_f32_slice(Some(&self.crop), &item.crop);
                let [r, g, b] = item.emission;
                gl.uniform_4_f32(Some(&self.emission), r, g, b, item.grid);
                gl.draw_elements(gl::TRIANGLES, geometry.count, gl::UNSIGNED_INT, 0);
            }
        }
    }
}
