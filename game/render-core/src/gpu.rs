//! The device resources of one generation, and the commands that make, grow and
//! fill them. Nothing here calls a GPU library: every effect is a command appended
//! to a frame.

use crate::mirror::{capacity, Mirror};
use crate::poses::{Poses, POSE_BYTES};
use crate::producer::{Blend, Pipeline, Registered, Role, Sampled};
use crate::records::{bytes_of, RECORD_BYTES};
use crate::renderer::{RenderFault, Slot};
use crate::{INPUT_GROUP, PRODUCER_GROUP};
use exact_game_core::data::SortedMap;
use exact_gpu_device::*;

/// The renderer allocates every handle it makes from this index up, in each kind.
/// A host keeps the handles it makes itself (its targets) below it.
pub const HANDLE_BASE: u32 = 1 << 20;

/// The format of a target: a host makes each view's target a single-sample texture
/// of this format and the view's size in pixels, usable as a render attachment.
pub const TARGET_FORMAT: Format = Format::Rgba8Unorm;

/// How many textures of earlier passes one pass may read.
pub const MAX_READS: usize = 4;

/// The bytes of a pass's uniforms: its camera's matrix, its target's size, the
/// phase, the first slot of the pose buffer's second range, and the matrix each
/// texture it reads was drawn through.
pub(crate) const GLOBALS_BYTES: u64 = 80 + 64 * MAX_READS as u64;

/// A frame being written.
#[derive(Default)]
pub(crate) struct Writer {
    pub commands: Vec<Command>,
    pub bytes: Vec<u8>,
    /// Bytes written to buffers and textures.
    pub written: u64,
}

impl Writer {
    fn arena(&mut self, data: &[u8]) -> ByteRange {
        let offset = u32::try_from(self.bytes.len()).expect("a frame's bytes fit 4 GiB");
        self.bytes.extend_from_slice(data);
        let length = data.len() as u32;
        ByteRange { offset, length }
    }

    /// Writes bytes into a buffer at a byte offset.
    pub fn write(&mut self, buffer: Handle<Buffer>, offset: u64, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let bytes = self.arena(data);
        self.written += data.len() as u64;
        self.commands.push(Command::WriteBuffer {
            buffer,
            offset,
            bytes,
        });
    }

    /// Writes the runs of a mirror that were marked, where the mirror's first
    /// element is the buffer's element `base`.
    fn upload(&mut self, buffer: Handle<Buffer>, base: u32, mirror: &mut Mirror) {
        let stride = mirror.stride() as u64;
        for (start, end) in mirror.take() {
            let offset = (base + start) as u64 * stride;
            self.write(buffer, offset, mirror.bytes(start, end));
        }
    }

    fn destroy<K>(&mut self, kind: Kind, handle: Handle<K>) {
        let handle = Handle::new(handle.index, handle.generation);
        self.commands.push(Command::Destroy(kind, handle));
    }
}

/// What the core's group and every producer share.
struct Base {
    layout: Handle<BindGroupLayout>,
    globals: Handle<Buffer>,
    /// The two generations of poses, and the slots each holds of the two ranges.
    pose: Option<[Handle<Buffer>; 2]>,
    capacity: (u32, u32),
}

/// One producer's resources.
struct Made {
    layout: Handle<BindGroupLayout>,
    /// Each pipeline, and the layout of its input group when it samples a pass.
    pipelines: Vec<(Handle<RenderPipeline>, Option<Handle<BindGroupLayout>>)>,
    textures: Vec<(u32, Handle<Texture>, Handle<TextureView>)>,
    samplers: Vec<(u32, Handle<Sampler>)>,
    /// Each geometry's vertex buffer, and its index buffer when it has one, with
    /// their sizes in bytes.
    geometry: Vec<(Sized, Option<Sized>)>,
    /// Records, the draw order and payloads: each buffer, and its capacity in
    /// elements.
    buffers: [Option<(Handle<Buffer>, u32)>; 3],
    /// The core's group with each generation as the tick now, and the producer's.
    groups: Option<([Handle<BindGroup>; 2], Handle<BindGroup>)>,
    /// The input group of each pipeline that has one, and the views it holds.
    /// Bounded by the pipelines registered for this producer.
    inputs: SortedMap<u32, (Handle<BindGroup>, Vec<Handle<TextureView>>)>,
}

/// A buffer, and its size in bytes.
type Sized = (Handle<Buffer>, u64);

/// What a frame presents to: a surface keeps its place across the textures it is
/// given; a texture presented without one is known by its index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TargetKey {
    Surface(u32),
    Texture(u32),
}

struct Target {
    texture: Handle<Texture>,
    view: Handle<TextureView>,
    pixels: [u32; 2],
}

/// A texture a schedule named and the renderer made.
struct Named {
    texture: Handle<Texture>,
    view: Handle<TextureView>,
    size: [u32; 2],
    depth: bool,
    attachment: Option<(Handle<Texture>, Handle<TextureView>)>,
}

pub(crate) struct Gpu {
    generation: u32,
    next: u32,
    /// The seeded faults a pipeline is made with.
    pub faults: u64,
    base: Option<Base>,
    made: Vec<Made>,
    /// Bounded by targets in the renderer's declared pass schedule.
    targets: SortedMap<TargetKey, Target>,
    /// Bounded by pixel sizes among the renderer's attached targets.
    depths: SortedMap<[u32; 2], (Handle<Texture>, Handle<TextureView>)>,
    /// Bounded by the closed GPU resource kinds the renderer registers.
    named: SortedMap<&'static str, Named>,
}

fn storage(binding: u32, visibility: Stages) -> BindingLayout {
    BindingLayout {
        binding,
        visibility,
        kind: BindingKind::StorageRead,
    }
}

fn whole(binding: u32, buffer: Handle<Buffer>, bytes: u64) -> Binding {
    Binding {
        binding,
        resource: BindingResource::Buffer(buffer, 0, bytes),
    }
}

fn extent([width, height]: [u32; 2]) -> Size {
    Size { width, height }
}

impl Gpu {
    pub fn new(generation: u32) -> Gpu {
        Gpu {
            generation,
            next: HANDLE_BASE,
            faults: 0,
            base: None,
            made: Vec::new(),
            targets: SortedMap::new(),
            depths: SortedMap::new(),
            named: SortedMap::new(),
        }
    }

    fn fault(&self, fault: RenderFault) -> bool {
        cfg!(debug_assertions) && self.faults & (1 << fault as u32) != 0
    }

    fn handle<K>(&mut self) -> Handle<K> {
        let handle = Handle::new(self.next, self.generation);
        self.next += 1;
        handle
    }

    fn buffer(&mut self, w: &mut Writer, size: u64, usage: BufferUsage) -> Handle<Buffer> {
        let handle = self.handle();
        let usage = usage | BufferUsage::COPY_DST;
        w.commands
            .push(Command::CreateBuffer(handle, BufferDesc { size, usage }));
        handle
    }

    /// The first slot of the pose buffer's second range.
    pub fn instance_base(&self) -> u32 {
        self.base.as_ref().map_or(0, |base| base.capacity.0)
    }

    /// Makes what does not exist yet and what a table outgrew, then writes every
    /// run a sync marked.
    pub fn prepare(&mut self, w: &mut Writer, poses: &mut Poses, slots: &mut [Slot]) {
        if self.base.is_none() {
            let (layout, globals) = (self.handle(), self.handle());
            let entries = vec![
                BindingLayout {
                    binding: 0,
                    visibility: Stages::VertexFragment,
                    kind: BindingKind::Uniform,
                },
                storage(1, Stages::Vertex),
                storage(2, Stages::Vertex),
                storage(3, Stages::Vertex),
                storage(4, Stages::Vertex),
            ];
            w.commands
                .push(Command::CreateBindGroupLayout(layout, entries));
            let desc = BufferDesc {
                size: GLOBALS_BYTES,
                usage: BufferUsage::UNIFORM | BufferUsage::COPY_DST,
            };
            w.commands.push(Command::CreateBuffer(globals, desc));
            self.base = Some(Base {
                layout,
                globals,
                pose: None,
                capacity: (0, 0),
            });
        }
        // A record of an entity that has no pose yet reads the identity.
        let named = slots.iter().map(|slot| slot.store.entities());
        poses.cover(named.max().unwrap_or(0));
        let (entities, instances) = poses.lens();
        let base = self.base.as_ref().expect("made above");
        let (layout, globals, old) = (base.layout, base.globals, base.pose);
        // A buffer grows and never shrinks.
        let want = (
            capacity(entities).max(base.capacity.0),
            capacity(instances).max(base.capacity.1),
        );
        let regrown = old.is_none() || base.capacity != want;
        if regrown {
            for buffer in old.into_iter().flatten() {
                w.destroy(Kind::Buffer, buffer);
            }
            let size = (want.0 + want.1) as u64 * POSE_BYTES as u64;
            let pose = [0, 1].map(|_| self.buffer(w, size, BufferUsage::STORAGE));
            let base = self.base.as_mut().expect("made above");
            (base.pose, base.capacity) = (Some(pose), want);
            for generation in 0..2 {
                for mirror in poses.mirrors(generation) {
                    mirror.mark_all();
                }
            }
        }
        let pose = self.base.as_ref().and_then(|base| base.pose);
        let pose = pose.expect("made above");
        let pose_bytes = (want.0 + want.1) as u64 * POSE_BYTES as u64;
        for (i, slot) in slots.iter_mut().enumerate() {
            if self.made.len() == i {
                let made = self.make(w, layout, &mut slot.registered, &slot.shader.text);
                self.made.push(made);
            }
            let store = &mut slot.store;
            let wants = [store.high(), store.ordered(), store.payloads.high()];
            let mirrors = [
                &mut store.records,
                &mut store.order,
                &mut store.payloads.mirror,
            ];
            let strides = mirrors.each_ref().map(|mirror| mirror.stride() as u64);
            debug_assert_eq!(strides[0], RECORD_BYTES as u64);
            let mut grown = false;
            for (b, mirror) in mirrors.into_iter().enumerate() {
                let have = self.made[i].buffers[b];
                let want = capacity(wants[b]).max(have.map_or(0, |have| have.1));
                if have.is_none_or(|have| have.1 != want) {
                    if let Some((old, _)) = have {
                        w.destroy(Kind::Buffer, old);
                    }
                    let size = strides[b] * want as u64;
                    let buffer = self.buffer(w, size, BufferUsage::STORAGE);
                    self.made[i].buffers[b] = Some((buffer, want));
                    mirror.mark_all();
                    grown = true;
                }
                let (buffer, _) = self.made[i].buffers[b].expect("made above");
                if self.fault(RenderFault::FrameWhole) {
                    mirror.mark_all();
                }
                if b == 2 && have.is_some() && self.fault(RenderFault::PayloadNotUploaded) {
                    mirror.take();
                }
                w.upload(buffer, 0, mirror);
            }
            let buffers = self.made[i]
                .buffers
                .map(|buffer| buffer.expect("made above"));
            let sizes = [0, 1, 2].map(|b| strides[b] * buffers[b].1 as u64);
            if grown || regrown {
                if let Some((core, own)) = self.made[i].groups.take() {
                    for group in core.into_iter().chain([own]) {
                        w.destroy(Kind::BindGroup, group);
                    }
                }
                let own = self.group(w, i, buffers[2].0, sizes[2]);
                // Group `g` reads generation `g` as the tick now.
                let core = [0, 1].map(|now: usize| {
                    let group = self.handle();
                    let entries = vec![
                        whole(0, globals, GLOBALS_BYTES),
                        whole(1, pose[now ^ 1], pose_bytes),
                        whole(2, pose[now], pose_bytes),
                        whole(3, buffers[0].0, sizes[0]),
                        whole(4, buffers[1].0, sizes[1]),
                    ];
                    w.commands
                        .push(Command::CreateBindGroup(group, layout, entries));
                    group
                });
                self.made[i].groups = Some((core, own));
            }
            let geometry = slot.registered.geometry.iter_mut();
            for (geometry, (vertices, indices)) in geometry.zip(&self.made[i].geometry) {
                w.upload(vertices.0, 0, &mut geometry.vertices);
                if let (Some(mirror), Some(buffer)) = (&mut geometry.indices, indices) {
                    w.upload(buffer.0, 0, mirror);
                }
            }
        }
        for (generation, buffer) in pose.into_iter().enumerate() {
            let [entities, instances] = poses.mirrors(generation);
            w.upload(buffer, 0, entities);
            w.upload(buffer, want.0, instances);
        }
    }

    /// Makes a producer's group: its payload buffer, then what it declared.
    fn group(
        &mut self,
        w: &mut Writer,
        i: usize,
        payloads: Handle<Buffer>,
        bytes: u64,
    ) -> Handle<BindGroup> {
        let group = self.handle();
        let made = &self.made[i];
        let mut entries = vec![whole(0, payloads, bytes)];
        entries.extend(made.textures.iter().map(|(binding, _, view)| Binding {
            binding: *binding,
            resource: BindingResource::Texture(*view),
        }));
        entries.extend(made.samplers.iter().map(|(binding, sampler)| Binding {
            binding: *binding,
            resource: BindingResource::Sampler(*sampler),
        }));
        w.commands
            .push(Command::CreateBindGroup(group, made.layout, entries));
        group
    }

    /// Makes what a producer registered and never grows: its shader, textures,
    /// samplers, geometry buffers, layouts and pipelines.
    fn make(
        &mut self,
        w: &mut Writer,
        core: Handle<BindGroupLayout>,
        registered: &mut Registered,
        text: &str,
    ) -> Made {
        let shader = self.handle();
        let source = w.arena(text.as_bytes());
        w.commands.push(Command::CreateShaderModule(
            shader,
            source,
            Capabilities::default(),
        ));
        let mut entries = vec![storage(0, Stages::VertexFragment)];
        let mut textures = Vec::new();
        for (binding, size, rgba) in &registered.textures {
            let (texture, view) = (self.handle(), self.handle());
            let desc = TextureDesc {
                size: extent(*size),
                format: Format::Rgba8Unorm,
                usage: TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_DST,
                samples: SampleCount::One,
            };
            let region = Rect {
                x: 0,
                y: 0,
                width: size[0],
                height: size[1],
            };
            let bytes = w.arena(rgba);
            w.written += rgba.len() as u64;
            w.commands.extend([
                Command::CreateTexture(texture, desc),
                Command::CreateTextureView(view, texture),
                Command::WriteTexture(texture, region, bytes, size[0] * 4),
            ]);
            entries.push(BindingLayout {
                binding: *binding,
                visibility: Stages::Fragment,
                kind: BindingKind::Texture,
            });
            textures.push((*binding, texture, view));
        }
        let mut samplers = Vec::new();
        for (binding, filter) in &registered.samplers {
            let sampler = self.handle();
            let desc = SamplerDesc {
                address: AddressMode::ClampToEdge,
                mag: *filter,
                min: *filter,
                mipmap: Filter::Nearest,
                compare: None,
            };
            w.commands.push(Command::CreateSampler(sampler, desc));
            entries.push(BindingLayout {
                binding: *binding,
                visibility: Stages::Fragment,
                kind: BindingKind::Sampler,
            });
            samplers.push((*binding, sampler));
        }
        let mut geometry = Vec::new();
        for registered in &mut registered.geometry {
            // A buffer made again is written whole.
            let mut buffer = |mirror: &mut Mirror, usage| {
                mirror.mark_all();
                let size = mirror.len() as u64 * mirror.stride() as u64;
                (self.buffer(w, size, usage), size)
            };
            let vertices = buffer(&mut registered.vertices, BufferUsage::VERTEX);
            let indices = registered.indices.as_mut();
            geometry.push((vertices, indices.map(|i| buffer(i, BufferUsage::INDEX))));
        }
        let (layout, plain) = (self.handle(), self.handle());
        w.commands.extend([
            Command::CreateBindGroupLayout(layout, entries),
            Command::CreatePipelineLayout(plain, vec![core, layout]),
        ]);
        let mut pipelines = Vec::new();
        for pipeline in &registered.pipelines {
            let mut groups = (plain, None);
            if !pipeline.samples.is_empty() {
                let (inputs, sampling) = (self.handle(), self.handle());
                let entry = |(binding, _, kind): &(u32, &str, Sampled)| BindingLayout {
                    binding: *binding,
                    visibility: Stages::Fragment,
                    kind: match kind {
                        Sampled::Color => BindingKind::Texture,
                        Sampled::Depth => BindingKind::DepthTexture,
                    },
                };
                let entries = pipeline.samples.iter().map(entry).collect();
                w.commands.extend([
                    Command::CreateBindGroupLayout(inputs, entries),
                    Command::CreatePipelineLayout(sampling, vec![core, layout, inputs]),
                ]);
                groups = (sampling, Some(inputs));
            }
            let handle = self.handle();
            let desc = self.describe(w, pipeline, groups.0, shader);
            w.commands.push(Command::CreateRenderPipeline(handle, desc));
            pipelines.push((handle, groups.1));
        }
        Made {
            layout,
            pipelines,
            textures,
            samplers,
            geometry,
            buffers: [None; 3],
            groups: None,
            inputs: SortedMap::new(),
        }
    }

    /// The device's description of a producer's pipeline.
    fn describe(
        &self,
        w: &mut Writer,
        pipeline: &Pipeline,
        layout: Handle<PipelineLayout>,
        shader: Handle<ShaderModule>,
    ) -> PipelineDesc {
        let over = BlendComponent {
            src: BlendFactor::SrcAlpha,
            dst: BlendFactor::OneMinusSrcAlpha,
            operation: BlendOp::Add,
        };
        let alpha = BlendComponent {
            src: BlendFactor::One,
            ..over.clone()
        };
        let blend = match pipeline.blend {
            Blend::Alpha if !self.fault(RenderFault::BlendIgnored) => {
                Some(BlendState { color: over, alpha })
            }
            Blend::Add if !self.fault(RenderFault::BlendIgnored) => Some(BlendState {
                color: BlendComponent {
                    src: BlendFactor::SrcAlpha,
                    dst: BlendFactor::One,
                    operation: BlendOp::Add,
                },
                alpha: BlendComponent {
                    src: if self.fault(RenderFault::AddAlphaChanges) {
                        BlendFactor::One
                    } else {
                        BlendFactor::Zero
                    },
                    dst: BlendFactor::One,
                    operation: BlendOp::Add,
                },
            }),
            _ => None,
        };
        let targets = match pipeline.role {
            Role::Color => vec![ColorTarget {
                format: TARGET_FORMAT,
                blend,
                write_mask: 15,
            }],
            Role::DepthOnly => Vec::new(),
        };
        let dry = pipeline.role == Role::DepthOnly && self.fault(RenderFault::DepthOnlyDry);
        // Depth is reversed: a nearer fragment has the greater depth, and a later
        // record wins a tie, so records of one depth draw in their order.
        let depth = DepthState {
            format: Format::Depth32Float,
            write: pipeline.depth_write && !dry,
            compare: match self.fault(RenderFault::DepthUntested) {
                true => Compare::Always,
                false => Compare::GreaterEqual,
            },
            stencil: StencilState::default(),
        };
        let (mut attributes, mut offset) = (Vec::new(), 0);
        for (location, format) in pipeline.layout.iter().enumerate() {
            attributes.push(VertexAttribute {
                format: *format,
                offset,
                location: location as u32,
            });
            offset += bytes_of(*format);
        }
        let vertices = vec![VertexLayout {
            stride: offset,
            step: VertexStep::Vertex,
            attributes,
        }];
        PipelineDesc {
            layout,
            shader,
            vertex_entry: w.arena(pipeline.vertex.as_bytes()),
            fragment_entry: pipeline.fragment.map(|entry| w.arena(entry.as_bytes())),
            vertices,
            targets,
            depth: Some(depth),
            topology: Topology::TriangleList,
            strip_index: None,
            samples: SampleCount::One,
            cull: Cull::None,
            front: FrontFace::Ccw,
        }
    }

    /// Writes a pass's uniforms.
    pub fn globals(&mut self, w: &mut Writer, bytes: &[u8]) {
        let globals = self.base.as_ref().expect("prepared").globals;
        w.write(globals, 0, bytes);
    }

    /// What a target is known by, and its texture.
    pub fn key(target: &PresentTarget) -> (TargetKey, Handle<Texture>) {
        match target {
            PresentTarget::Surface { surface, texture } => {
                (TargetKey::Surface(surface.0), *texture)
            }
            PresentTarget::SharedTexture(texture) => (TargetKey::Texture(texture.index), *texture),
            PresentTarget::CompletedImage(image) => {
                (TargetKey::Texture(image.texture.index), image.texture)
            }
        }
    }

    /// The view a frame for `target` draws colour into, made when the target is
    /// new or its texture is another.
    pub fn target(
        &mut self,
        w: &mut Writer,
        target: &PresentTarget,
        pixels: [u32; 2],
    ) -> Handle<TextureView> {
        let (key, texture) = Gpu::key(target);
        let known = self.targets.get(&key);
        if let Some(target) = known.filter(|t| t.texture == texture && t.pixels == pixels) {
            return target.view;
        }
        if let Some(old) = self.targets.remove(&key) {
            w.destroy(Kind::TextureView, old.view);
        }
        let view = self.handle();
        w.commands.push(Command::CreateTextureView(view, texture));
        let target = Target {
            texture,
            view,
            pixels,
        };
        self.targets.insert(key, target);
        self.sweep(w);
        view
    }

    /// Destroys what was made for a target: its view, and the depth texture of
    /// its size when nothing else is that size.
    pub fn retire(&mut self, w: &mut Writer, target: &PresentTarget) {
        if self.fault(RenderFault::RetireKeeps) {
            return;
        }
        if let Some(old) = self.targets.remove(&Gpu::key(target).0) {
            w.destroy(Kind::TextureView, old.view);
        }
        self.sweep(w);
    }

    /// Destroys view depth textures whose size no view target uses.
    fn sweep(&mut self, w: &mut Writer) {
        let shared = self.fault(RenderFault::SharedDepth);
        let (targets, named) = (&self.targets, &self.named);
        self.depths.retain(|size, (texture, view)| {
            let target = targets.values().any(|target| target.pixels == *size);
            let named = shared
                && named
                    .values()
                    .any(|named| !named.depth && named.size == *size);
            if !target && !named {
                w.destroy(Kind::TextureView, *view);
                w.destroy(Kind::Texture, *texture);
            }
            target || named
        });
    }

    /// The depth view colour of a size is drawn against, made when there is none.
    pub fn depth(&mut self, w: &mut Writer, pixels: [u32; 2]) -> Handle<TextureView> {
        if let Some((_, view)) = self.depths.get(&pixels) {
            return *view;
        }
        let (texture, view) = (self.handle(), self.handle());
        let desc = TextureDesc {
            size: extent(pixels),
            format: Format::Depth32Float,
            usage: TextureUsage::RENDER_ATTACHMENT,
            samples: SampleCount::One,
        };
        w.commands.extend([
            Command::CreateTexture(texture, desc),
            Command::CreateTextureView(view, texture),
        ]);
        self.depths.insert(pixels, (texture, view));
        view
    }

    /// The view of the texture a schedule names, made when there is none of that
    /// name, size and kind. A group that held the one before goes with it.
    pub fn named(
        &mut self,
        w: &mut Writer,
        name: &'static str,
        size: [u32; 2],
        depth: bool,
    ) -> (Handle<TextureView>, Handle<TextureView>) {
        let shared = self.fault(RenderFault::SharedDepth);
        let same = |named: &&Named| named.size == size && named.depth == depth;
        if let Some(named) = self.named.get(&name).filter(same) {
            return (
                named.view,
                named.attachment.map_or(named.view, |pair| pair.1),
            );
        }
        if let Some(old) = self.named.remove(&name) {
            for made in &mut self.made {
                made.inputs.retain(|_, (group, views)| {
                    let held = views.contains(&old.view);
                    if held {
                        w.destroy(Kind::BindGroup, *group);
                    }
                    !held
                });
            }
            w.destroy(Kind::TextureView, old.view);
            w.destroy(Kind::Texture, old.texture);
            if let Some((texture, view)) = old.attachment {
                if !shared {
                    w.destroy(Kind::TextureView, view);
                    w.destroy(Kind::Texture, texture);
                }
            }
        }
        let (texture, view) = (self.handle(), self.handle());
        let desc = TextureDesc {
            size: extent(size),
            format: match depth {
                true => Format::Depth32Float,
                false => TARGET_FORMAT,
            },
            usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::TEXTURE_BINDING,
            samples: SampleCount::One,
        };
        w.commands.extend([
            Command::CreateTexture(texture, desc),
            Command::CreateTextureView(view, texture),
        ]);
        let attachment = if depth {
            None
        } else if shared {
            let view = self.depth(w, size);
            Some((
                self.depths.get(&size).expect("the shared depth exists").0,
                view,
            ))
        } else {
            let (texture, view) = (self.handle(), self.handle());
            w.commands.extend([
                Command::CreateTexture(
                    texture,
                    TextureDesc {
                        size: extent(size),
                        format: Format::Depth32Float,
                        usage: TextureUsage::RENDER_ATTACHMENT,
                        samples: SampleCount::One,
                    },
                ),
                Command::CreateTextureView(view, texture),
            ]);
            Some((texture, view))
        };
        let named = Named {
            texture,
            view,
            size,
            depth,
            attachment,
        };
        self.named.insert(name, named);
        self.sweep(w);
        (view, attachment.map_or(view, |pair| pair.1))
    }

    /// The texture a schedule named, if a pass has drawn into one of that name.
    pub fn texture(&self, name: &str) -> Option<Handle<Texture>> {
        self.named.get(&name).map(|named| named.texture)
    }

    /// Makes the input group of a producer's pipeline, when it has none or a
    /// texture it held was made again.
    ///
    /// # Panics
    /// When a texture it samples is not of the kind the pipeline declared.
    pub fn inputs(
        &mut self,
        w: &mut Writer,
        i: usize,
        p: u32,
        pipeline: &Pipeline,
        name: &'static str,
    ) {
        let view = |(_, texture, kind): &(u32, &'static str, Sampled)| {
            let named = self.named.get(texture);
            let named = named.filter(|named| named.depth == (*kind == Sampled::Depth));
            let Some(named) = named else {
                crate::refusal::gpu_missing_sample(
                    name,
                    texture,
                    crate::refusal::sampled_name(*kind),
                );
            };
            named.view
        };
        let views: Vec<_> = pipeline.samples.iter().map(view).collect();
        if (self.made[i].inputs.get(&p)).is_some_and(|(_, held)| *held == views) {
            return;
        }
        if let Some((old, _)) = self.made[i].inputs.remove(&p) {
            w.destroy(Kind::BindGroup, old);
        }
        let group = self.handle();
        let layout = self.made[i].pipelines[p as usize]
            .1
            .expect("a sampling pipeline");
        let bindings = pipeline.samples.iter().zip(&views);
        let entries = bindings.map(|((binding, _, _), view)| Binding {
            binding: *binding,
            resource: BindingResource::Texture(*view),
        });
        let entries = entries.collect();
        w.commands
            .push(Command::CreateBindGroup(group, layout, entries));
        self.made[i].inputs.insert(p, (group, views));
    }

    /// The textures a producer's own group holds, which a pass it draws in
    /// declares it reads.
    pub fn reads(&self, i: usize) -> impl Iterator<Item = Handle<Texture>> + '_ {
        self.made[i].textures.iter().map(|(_, texture, _)| *texture)
    }

    /// What writes one producer's draws of one pass, with generation `now` as the
    /// tick now.
    pub fn emit<'a>(&'a self, commands: &'a mut Vec<Command>, i: usize, now: usize) -> Emit<'a> {
        Emit {
            commands,
            made: &self.made[i],
            now,
            bound: (false, None, None),
        }
    }
}

/// One producer's draws of one pass, as device commands. It sets a pipeline, a
/// group or a geometry's buffers when the batch before did not.
pub(crate) struct Emit<'a> {
    commands: &'a mut Vec<Command>,
    made: &'a Made,
    now: usize,
    /// Whether the groups are set, and the pipeline and the geometry that are.
    bound: (bool, Option<u32>, Option<u32>),
}

impl Emit<'_> {
    /// Draws `range` of a geometry (a first element, a count and a base vertex)
    /// through a pipeline, once for each span of instances. The batch was checked.
    pub fn batch(
        &mut self,
        pipeline: u32,
        geometry: u32,
        indexed: bool,
        (first, count, base): (u32, u32, i32),
        spans: &[(u32, u32)],
    ) {
        if spans.is_empty() {
            return;
        }
        let (core, own) = self.made.groups.expect("prepared");
        if !self.bound.0 {
            self.commands.extend([
                Command::SetBindGroup(0, core[self.now]),
                Command::SetBindGroup(PRODUCER_GROUP, own),
            ]);
        }
        if self.bound.1 != Some(pipeline) {
            let (handle, _) = self.made.pipelines[pipeline as usize];
            self.commands.push(Command::SetPipeline(handle));
            if let Some((inputs, _)) = self.made.inputs.get(&pipeline) {
                self.commands
                    .push(Command::SetBindGroup(INPUT_GROUP, *inputs));
            }
        }
        if self.bound.2 != Some(geometry) {
            let ((vertices, size), indices) = self.made.geometry[geometry as usize];
            self.commands
                .push(Command::SetVertexBuffer(0, vertices, 0, size));
            if let Some((indices, size)) = indices {
                let format = IndexFormat::Uint32;
                self.commands
                    .push(Command::SetIndexBuffer(indices, format, 0, size));
            }
        }
        self.bound = (true, Some(pipeline), Some(geometry));
        for (start, end) in spans {
            let instances = Span {
                start: *start,
                end: *end,
            };
            let (start, end) = (first, first + count);
            self.commands.push(match indexed {
                true => Command::DrawIndexed(Span { start, end }, base, instances),
                false => {
                    let from = |vertex: u32| (vertex as i64 + base as i64) as u32;
                    let (start, end) = (from(start), from(end));
                    Command::Draw(Span { start, end }, instances)
                }
            });
        }
    }
}
