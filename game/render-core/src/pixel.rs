//! Optional per-view pixel-art runtime, linked only when a producer registers it.

use crate::frame::ScheduledPass;
use crate::gpu::{whole, Gpu, Writer};
use crate::producer::{PixelView, Role};
use crate::view::ViewMath;
use exact_game_core::{Camera, ViewId};
use exact_gpu_device::{
    BindGroup, BindGroupLayout, Binding, BindingKind, BindingLayout, Buffer, BufferUsage,
    ColorTarget, Command, Compare, Cull, DepthState, Format, FrontFace, PipelineDesc, Rect,
    RenderPipeline, SampleCount, Scalar, ShaderModule, Span, Stages, StencilState, Topology,
    Viewport,
};

pub(crate) type UniformWrite = fn(&ViewMath, &mut [u8]);
pub(crate) type PixelInit = fn(usize, PixelConfig, &mut Option<Box<dyn PixelHook>>);

#[derive(Clone, Copy)]
pub(crate) struct PixelConfig {
    pub allow_integer_scale: bool,
    pub allow_snapping: bool,
    pub uniform: Option<(u32, usize, UniformWrite)>,
}

pub(crate) fn install_pixel(
    producer: usize,
    cfg: PixelConfig,
    slot: &mut Option<Box<dyn PixelHook>>,
) {
    if slot.is_some() {
        crate::refusal::pixel_twice();
    }
    *slot = Some(Box::new(PixelRuntime::new(
        producer,
        cfg.allow_integer_scale,
        cfg.allow_snapping,
        cfg.uniform,
    )));
}

/// The pixel clear's module, outside the producer list.
pub(crate) const CLEAR: &str = r#"struct Clear { colour: vec4f }
@group(0) @binding(0) var<uniform> clear: Clear;
@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return vec4f(p[i], 0.0, 1.0);
}
@fragment fn fragment() -> @location(0) vec4f { return clear.colour; }
"#;

pub(crate) trait PixelHook: 'static {
    fn attach(
        &mut self,
        view: ViewId,
        virtual_size: [u32; 2],
        integer_scale: bool,
        bars: [u8; 4],
        snapping: bool,
    ) -> bool;
    fn forget(&mut self, view: ViewId);
    fn rebuild(&mut self);
    fn make_uniform(
        &mut self,
        gpu: &mut Gpu,
        w: &mut Writer,
        producer: usize,
        entries: &mut Vec<BindingLayout>,
    );
    fn bind_uniform(&self, producer: usize, entries: &mut Vec<Binding>);
    fn view_math(
        &self,
        view: ViewId,
        now: &Camera,
        before: Option<&Camera>,
        pixels: [u32; 2],
        phase: f32,
    ) -> ViewMath;
    fn report_grid(&self, view: ViewId, math: &ViewMath) -> Option<([u32; 2], [u32; 4])>;
    fn prepare_frame(
        &mut self,
        view: ViewId,
        gpu: &mut Gpu,
        w: &mut Writer,
        math: &ViewMath,
        passes: &[ScheduledPass],
    );
    fn adjust_clear(
        &self,
        view: ViewId,
        passes: &[ScheduledPass],
        n: usize,
        clear: &mut Option<[f32; 4]>,
    );
    fn begin_pass(
        &self,
        view: ViewId,
        w: &mut Writer,
        math: &ViewMath,
        pass: &ScheduledPass,
        n: usize,
    );
}

struct PixelClear {
    #[cfg(not(target_arch = "wasm32"))]
    target_format: Format,
    pipelines: Vec<(Format, exact_gpu_device::Handle<RenderPipeline>)>,
    layout: exact_gpu_device::Handle<BindGroupLayout>,
    uniforms: Vec<(
        exact_gpu_device::Handle<Buffer>,
        exact_gpu_device::Handle<BindGroup>,
    )>,
}

impl PixelClear {
    /// The format its pipelines were made for, fixed on the web.
    #[inline(always)]
    fn target_format(&self) -> Format {
        #[cfg(not(target_arch = "wasm32"))]
        return self.target_format;
        #[cfg(target_arch = "wasm32")]
        crate::TARGET_FORMAT
    }
}

fn pixel_scene(pass: &ScheduledPass) -> bool {
    matches!(pass.name, "post.scene" | "post.depth")
        || (pass.post.is_none()
            && pass.role == Role::Color
            && matches!(pass.target, crate::frame::PassTarget::View))
}

fn clear_format(pass: &ScheduledPass, target_format: Format) -> Format {
    if matches!(pass.target, crate::PassTarget::Linear(..)) {
        crate::gpu::LINEAR_FORMAT
    } else {
        target_format
    }
}

pub(crate) struct PixelRuntime {
    producer: usize,
    allow_integer_scale: bool,
    allow_snapping: bool,
    views: Vec<(ViewId, PixelView)>,
    uniform: Option<(u32, usize, UniformWrite)>,
    uniform_buffer: Option<exact_gpu_device::Handle<Buffer>>,
    clear: Option<PixelClear>,
}

impl PixelRuntime {
    pub(crate) fn new(
        producer: usize,
        allow_integer_scale: bool,
        allow_snapping: bool,
        uniform: Option<(u32, usize, UniformWrite)>,
    ) -> Self {
        Self {
            producer,
            allow_integer_scale,
            allow_snapping,
            views: Vec::new(),
            uniform,
            uniform_buffer: None,
            clear: None,
        }
    }

    fn find(&self, view: ViewId) -> Option<PixelView> {
        self.views
            .iter()
            .find(|(id, _)| *id == view)
            .map(|(_, pixel)| *pixel)
    }

    fn make_clear(&mut self, gpu: &mut Gpu, w: &mut Writer, format: Format) {
        let layout = if let Some(clear) = &self.clear {
            clear.layout
        } else {
            let layout = gpu.handle();
            w.push(Command::CreateBindGroupLayout(
                layout,
                vec![BindingLayout {
                    binding: 0,
                    visibility: Stages::Fragment,
                    kind: BindingKind::Uniform,
                }],
            ));
            layout
        };
        let pipeline_layout = gpu.handle();
        w.push(Command::CreatePipelineLayout(pipeline_layout, vec![layout]));
        let shader: exact_gpu_device::Handle<ShaderModule> = gpu.handle();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let key = gpu.pixel_key;
            gpu.module(w, shader, CLEAR, key);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let source = w.arena(CLEAR.as_bytes());
            w.push(Command::CreateShaderModule(
                shader,
                source,
                exact_gpu_device::Capabilities::default(),
            ));
        }
        let pipeline = gpu.handle();
        let vertex_entry = w.arena(b"vertex");
        let fragment_entry = w.arena(b"fragment");
        w.push(Command::CreateRenderPipeline(
            pipeline,
            PipelineDesc {
                layout: pipeline_layout,
                shader,
                vertex_entry,
                fragment_entry: Some(fragment_entry),
                vertices: Vec::new(),
                targets: vec![ColorTarget {
                    format,
                    blend: None,
                    write_mask: 15,
                }],
                depth: Some(DepthState {
                    format: Format::Depth32Float,
                    write: false,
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
        ));
        let clear = self.clear.get_or_insert_with(|| PixelClear {
            #[cfg(not(target_arch = "wasm32"))]
            target_format: gpu.target_format,
            pipelines: Vec::new(),
            layout,
            uniforms: Vec::new(),
        });
        clear.pipelines.push((format, pipeline));
    }

    fn prepare_clears(&mut self, gpu: &mut Gpu, w: &mut Writer, passes: &[ScheduledPass]) {
        for pass in passes
            .iter()
            .filter(|p| pixel_scene(p) && p.clear_color.is_some())
        {
            let format = clear_format(pass, gpu.target_format());
            if self
                .clear
                .as_ref()
                .is_none_or(|c| !c.pipelines.iter().any(|p| p.0 == format))
            {
                self.make_clear(gpu, w, format);
            }
        }
        if self.clear.is_none() {
            return;
        }
        let (layout, have) = {
            let clear = self.clear.as_ref().expect("pixel clear prepared");
            (clear.layout, clear.uniforms.len())
        };
        for _ in have..passes.len() {
            let uniform = gpu.buffer(w, 16, BufferUsage::UNIFORM);
            let group = gpu.handle();
            w.push(Command::CreateBindGroup(
                group,
                layout,
                vec![whole(0, uniform, 16)],
            ));
            self.clear
                .as_mut()
                .expect("pixel clear prepared")
                .uniforms
                .push((uniform, group));
        }
    }
}

impl PixelHook for PixelRuntime {
    fn attach(
        &mut self,
        view: ViewId,
        virtual_size: [u32; 2],
        integer_scale: bool,
        bars: [u8; 4],
        snapping: bool,
    ) -> bool {
        if virtual_size.contains(&0) {
            crate::refusal::pixel_virtual(virtual_size[0], virtual_size[1]);
        }
        let pixel = PixelView {
            virtual_size,
            integer_scale: integer_scale && self.allow_integer_scale,
            bars,
            snapping: snapping && self.allow_snapping,
        };
        if let Some((_, slot)) = self.views.iter_mut().find(|(id, _)| *id == view) {
            let changed = *slot != pixel;
            *slot = pixel;
            changed
        } else {
            self.views.push((view, pixel));
            true
        }
    }

    fn forget(&mut self, view: ViewId) {
        self.views.retain(|(id, _)| *id != view);
    }

    fn rebuild(&mut self) {
        self.clear = None;
        self.uniform_buffer = None;
    }

    fn make_uniform(
        &mut self,
        gpu: &mut Gpu,
        w: &mut Writer,
        producer: usize,
        entries: &mut Vec<BindingLayout>,
    ) {
        let Some((binding, bytes, _)) = self.uniform.filter(|_| producer == self.producer) else {
            return;
        };
        entries.push(BindingLayout {
            binding,
            visibility: Stages::Vertex,
            kind: BindingKind::Uniform,
        });
        self.uniform_buffer = Some(gpu.buffer(w, bytes as u64, BufferUsage::UNIFORM));
    }

    fn bind_uniform(&self, producer: usize, entries: &mut Vec<Binding>) {
        let (Some((binding, bytes, _)), Some(buffer)) = (
            self.uniform.filter(|_| producer == self.producer),
            self.uniform_buffer,
        ) else {
            return;
        };
        entries.push(whole(binding, buffer, bytes as u64));
    }

    fn view_math(
        &self,
        view: ViewId,
        now: &Camera,
        before: Option<&Camera>,
        pixels: [u32; 2],
        phase: f32,
    ) -> ViewMath {
        ViewMath::new_pixel::<0>(now, before, pixels, phase, self.find(view))
    }

    fn report_grid(&self, view: ViewId, math: &ViewMath) -> Option<([u32; 2], [u32; 4])> {
        self.find(view)?;
        Some((math.virtual_size(), math.viewport()))
    }

    fn prepare_frame(
        &mut self,
        view: ViewId,
        gpu: &mut Gpu,
        w: &mut Writer,
        math: &ViewMath,
        passes: &[ScheduledPass],
    ) {
        if let (Some((_, size, write)), Some(buffer)) = (self.uniform, self.uniform_buffer) {
            let mut bytes = vec![0u8; size];
            write(math, &mut bytes);
            w.write(buffer, 0, &bytes);
        }
        if !self.find(view).is_some_and(|p| p.integer_scale) {
            return;
        }
        self.prepare_clears(gpu, w, passes);
        let Some(clear) = self.clear.as_ref() else {
            return;
        };
        for (n, pass) in passes.iter().enumerate() {
            if pixel_scene(pass) {
                if let Some(colour) = pass.clear_color {
                    let mut bytes = [0u8; 16];
                    for (at, value) in colour.into_iter().enumerate() {
                        bytes[at * 4..at * 4 + 4].copy_from_slice(&value.to_le_bytes());
                    }
                    w.write(clear.uniforms[n].0, 0, &bytes);
                }
            }
        }
    }

    fn adjust_clear(
        &self,
        view: ViewId,
        passes: &[ScheduledPass],
        n: usize,
        clear: &mut Option<[f32; 4]>,
    ) {
        let pass = &passes[n];
        let Some(pixel) = self.find(view).filter(|p| p.integer_scale) else {
            return;
        };
        if !pixel_scene(pass) {
            return;
        }
        let first_clear = pass.role == Role::Color
            && pass.clear_color.is_some()
            && !passes[..n].iter().any(|earlier| {
                earlier.role == Role::Color && earlier.clear_color.is_some() && pixel_scene(earlier)
            });
        *clear = first_clear.then_some([
            pixel.bars[0] as f32 / 255.0,
            pixel.bars[1] as f32 / 255.0,
            pixel.bars[2] as f32 / 255.0,
            pixel.bars[3] as f32 / 255.0,
        ]);
    }

    fn begin_pass(
        &self,
        view: ViewId,
        w: &mut Writer,
        math: &ViewMath,
        pass: &ScheduledPass,
        n: usize,
    ) {
        if !self.find(view).is_some_and(|p| p.integer_scale) || !pixel_scene(pass) {
            return;
        }
        let [x, y, width, height] = math.viewport();
        w.push(Command::SetViewport(Viewport {
            x: Scalar::new(x as f32),
            y: Scalar::new(y as f32),
            width: Scalar::new(width as f32),
            height: Scalar::new(height as f32),
            min_depth: Scalar::new(0.0),
            max_depth: Scalar::new(1.0),
        }));
        w.push(Command::SetScissor(Rect {
            x,
            y,
            width,
            height,
        }));
        if pass.role == Role::Color && pass.clear_color.is_some() {
            let clear = self.clear.as_ref().expect("pixel clear prepared");
            let pipeline = clear
                .pipelines
                .iter()
                .find(|p| p.0 == clear_format(pass, clear.target_format()))
                .expect("pixel clear target prepared")
                .1;
            w.push(Command::SetPipeline(pipeline));
            w.push(Command::SetBindGroup(0, clear.uniforms[n].1));
            w.push(Command::Draw(
                Span { start: 0, end: 3 },
                Span { start: 0, end: 1 },
            ));
        }
    }
}
