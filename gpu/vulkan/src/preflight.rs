//! Native checks, run in command order after each shared check and before any Vulkan call
//! (LLP 1187 D2). The first failing command is the refusal's index.
use crate::{
    convert as cv,
    resources::{Object, Objects, Shader},
    *,
};
use ash::vk;
use exact_gpu_manifest::vertex_layouts_digest;

/// The interface's comparison limit for buffer-binding offsets, which the reference and the
/// Metal preflight apply; a device's own alignment can only make it stricter.
pub(super) const BINDING_ALIGNMENT: u64 = 256;

pub(super) type Formats = BTreeMap<(vk::Format, vk::ImageUsageFlags), vk::ImageFormatProperties>;

/// Reads each format's image limits for every usage the executor asks for, once, so the
/// preflight makes no Vulkan call.
pub(super) fn formats(cx: &ffi::Context) -> Formats {
    use vk::{FormatFeatureFlags as F, ImageUsageFlags as U};
    let usages = [
        (U::TRANSFER_SRC, F::TRANSFER_SRC),
        (U::SAMPLED, F::SAMPLED_IMAGE),
        (U::COLOR_ATTACHMENT, F::COLOR_ATTACHMENT),
        (U::DEPTH_STENCIL_ATTACHMENT, F::DEPTH_STENCIL_ATTACHMENT),
    ];
    let mut formats = Formats::new();
    for format in [
        Format::Rgba8Unorm,
        Format::Rgba8UnormSrgb,
        Format::Bgra8Unorm,
        Format::Bgra8UnormSrgb,
        Format::Depth32Float,
        Format::R8Unorm,
        Format::Rgba16Float,
    ] {
        let format = cv::format(format);
        // Only combinations the format's features allow are queried; others are unsupported.
        let features = cx.format_features(format);
        for subset in 0..1u32 << usages.len() {
            let chosen = (0..usages.len()).filter(|i| subset >> i & 1 == 1);
            let (usage, needs) = chosen.fold((U::TRANSFER_DST, F::TRANSFER_DST), |(u, f), i| {
                (u | usages[i].0, f | usages[i].1)
            });
            if features.contains(needs)
                && let Ok(limits) = cx.image_limits(format, usage)
            {
                formats.insert((format, usage), limits);
            }
        }
    }
    formats
}

#[derive(Default)]
struct Pass {
    size: (u32, u32),
    samples: Option<SampleCount>,
    pipeline: Option<u32>,
    vertices: BTreeMap<u32, u64>,
    index: Option<(IndexFormat, u64)>,
}

pub(super) struct Preflight<'a> {
    cx: &'a ffi::Context,
    formats: &'a Formats,
    live: &'a Objects,
    shaders: &'a BTreeMap<ShaderKey, Rc<Shader>>,
    frame: &'a Frame,
    caps: Capabilities,
    modules: BTreeMap<u32, ShaderKey>,
    samplers: BTreeMap<u32, bool>,
    minimums: BTreeMap<u32, Minimums>,
    pass: Pass,
}

/// Each reflected buffer binding's least size, by (group, binding).
pub(super) type Minimums = BTreeMap<(u32, u32), u64>;

pub(super) fn footprint(size: Size, format: Format, max_buffer: u64) -> Result<usize, String> {
    u64::from(size.width)
        .checked_mul(u64::from(size.height))
        .and_then(|n| n.checked_mul(u64::from(format.bytes_per_pixel())))
        .filter(|&n| n <= max_buffer)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| "Vulkan transfer footprint exceeds the host or a buffer; fix: use a smaller texture or region".into())
}

pub(super) fn binding(
    kind: BindingKind,
    offset: u64,
    size: u64,
    limits: &vk::PhysicalDeviceLimits,
) -> Result<(), String> {
    let (alignment, maximum) = if kind == BindingKind::Uniform {
        (
            limits.min_uniform_buffer_offset_alignment,
            limits.max_uniform_buffer_range,
        )
    } else {
        (
            limits.min_storage_buffer_offset_alignment,
            limits.max_storage_buffer_range,
        )
    };
    if !offset.is_multiple_of(alignment.max(BINDING_ALIGNMENT)) || size > u64::from(maximum) {
        return Err(format!(
            "Vulkan buffer binding limits; fix: align the offset to {} bytes and bind at most {maximum}",
            alignment.max(BINDING_ALIGNMENT)
        ));
    }
    Ok(())
}

/// Refuses a pipeline layout whose descriptors, summed over its sets, exceed a per-stage or a
/// per-layout limit, though each set alone may be supported.
pub(super) fn layout_totals(
    sets: &[&[BindingLayout]],
    limits: &vk::PhysicalDeviceLimits,
) -> Result<(), String> {
    if sets.len() > limits.max_bound_descriptor_sets as usize {
        return Err("Vulkan pipeline set limit; fix: reduce the number of bind groups".into());
    }
    // Uniform buffers, storage buffers, sampled images, samplers.
    let mut stages = [[0u32; 4]; 2];
    let mut layout = [0u32; 4];
    for entry in sets.iter().flat_map(|s| s.iter()) {
        let class = match entry.kind {
            BindingKind::Uniform => 0,
            BindingKind::StorageRead => 1,
            BindingKind::Texture | BindingKind::DepthTexture | BindingKind::TextureArray => 2,
            BindingKind::Sampler | BindingKind::ComparisonSampler => 3,
        };
        layout[class] += 1;
        for (stage, counts) in [Stages::Vertex, Stages::Fragment]
            .into_iter()
            .zip(&mut stages)
        {
            if entry.visibility == stage || entry.visibility == Stages::VertexFragment {
                counts[class] += 1;
            }
        }
    }
    let per_stage = [
        limits.max_per_stage_descriptor_uniform_buffers,
        limits.max_per_stage_descriptor_storage_buffers,
        limits.max_per_stage_descriptor_sampled_images,
        limits.max_per_stage_descriptor_samplers,
    ];
    let per_layout = [
        limits.max_descriptor_set_uniform_buffers,
        limits.max_descriptor_set_storage_buffers,
        limits.max_descriptor_set_sampled_images,
        limits.max_descriptor_set_samplers,
    ];
    let over_stage = stages.iter().any(|counts| {
        counts.iter().zip(per_stage).any(|(n, max)| *n > max)
            || counts.iter().sum::<u32>() > limits.max_per_stage_resources
    });
    if over_stage || layout.iter().zip(per_layout).any(|(n, max)| *n > max) {
        return Err("Vulkan pipeline layout descriptor limit; fix: spread bindings over fewer stages or use fewer".into());
    }
    Ok(())
}

pub(super) fn minimums(entries: &[&ShaderEntryReflection]) -> Minimums {
    let mut minimums = Minimums::new();
    for b in entries.iter().flat_map(|e| &e.bindings) {
        if b.min_binding_size != 0 {
            let size = minimums.entry((b.group, b.binding)).or_default();
            *size = (*size).max(b.min_binding_size);
        }
    }
    minimums
}

pub(super) fn vertex_width(format: VertexFormat) -> u64 {
    match format {
        VertexFormat::Float32 | VertexFormat::Uint32 | VertexFormat::Unorm8x4 => 4,
        VertexFormat::Float32x2 => 8,
        VertexFormat::Float32x3 => 12,
        VertexFormat::Float32x4 => 16,
    }
}

impl<'a> Preflight<'a> {
    pub fn new(device: &'a VulkanDevice, frame: &'a Frame) -> Self {
        Self {
            cx: &device.cx,
            formats: &device.formats,
            live: &device.objects,
            shaders: &device.shaders,
            frame,
            caps: device.capabilities(),
            modules: BTreeMap::new(),
            samplers: BTreeMap::new(),
            minimums: BTreeMap::new(),
            pass: Pass::default(),
        }
    }

    fn live(&self, kind: Kind, index: u32) -> Option<&'a Object> {
        self.live.get(&(kind as u32, index))
    }

    fn shader(&self, index: u32) -> Option<&'a Shader> {
        match (
            self.modules.get(&index),
            self.live(Kind::ShaderModule, index),
        ) {
            (Some(key), _) => self.shaders.get(key).map(Rc::as_ref),
            (None, Some(Object::ShaderModule(s))) => Some(s),
            _ => None,
        }
    }

    fn compare_sampler(&self, index: u32) -> bool {
        self.samplers.get(&index).copied().unwrap_or_else(
            || matches!(self.live(Kind::Sampler, index), Some(Object::Sampler(s)) if s.compare),
        )
    }

    fn pipeline_minimums(&self, index: u32) -> Option<&Minimums> {
        match (
            self.minimums.get(&index),
            self.live(Kind::RenderPipeline, index),
        ) {
            (Some(m), _) => Some(m),
            (None, Some(Object::RenderPipeline(p))) => Some(&p.minimums),
            _ => None,
        }
    }

    pub fn command(&mut self, c: &Command, view: ValidationView<'_, '_>) -> Result<(), String> {
        use Command::*;
        let limits = self.cx.properties.limits;
        match c {
            CreateShaderModule(..) => {
                return Err("Vulkan source shader refused; fix: run the Vulkan shader bake".into());
            }
            Present {
                target: PresentTarget::Surface { .. } | PresentTarget::CompletedImage(_),
            } => {
                return Err(
                    "Vulkan external presentation unavailable; fix: use an offscreen texture"
                        .into(),
                );
            }
            CreateBakedShaderModule(h, key, _) => {
                if !self.shaders.contains_key(key) {
                    return Err("unknown Vulkan shader key; fix: register the baked shader before creating its module".into());
                }
                self.modules.insert(h.index, *key);
            }
            CreateBuffer(_, d) => {
                d.size
                    .checked_next_multiple_of(4)
                    .filter(|&s| s <= self.cx.max_buffer_size)
                    .ok_or("Vulkan buffer limit; fix: reduce buffer size")?;
            }
            CreateTexture(_, d) => self.texture(d, 1)?,
            CreateMipTexture(_, d, levels) => self.texture(d, *levels)?,
            CreateSampler(h, d) => {
                self.samplers.insert(h.index, d.compare.is_some());
            }
            CreateBindGroup(_, layout, entries) => {
                let layout = view.bindings(layout)?;
                for entry in entries {
                    let kind = layout
                        .iter()
                        .find(|l| l.binding == entry.binding)
                        .ok_or("validated binding")?
                        .kind;
                    match entry.resource {
                        BindingResource::Buffer(_, offset, size) => {
                            binding(kind, offset, size, &limits)?
                        }
                        BindingResource::Texture(v) => {
                            let desc = view.attachment(&v)?;
                            if desc.samples != SampleCount::One
                                || (desc.format == Format::Depth32Float)
                                    != (kind == BindingKind::DepthTexture)
                            {
                                return Err("Vulkan sampled image kind mismatch; fix: use a single-sample view of the declared kind".into());
                            }
                        }
                        BindingResource::Sampler(s) => {
                            if self.compare_sampler(s.index)
                                != (kind == BindingKind::ComparisonSampler)
                            {
                                return Err("Vulkan sampler kind mismatch; fix: match sampler comparison to the layout".into());
                            }
                        }
                    }
                }
            }
            CreatePipelineLayout(_, groups) => {
                let sets = groups
                    .iter()
                    .map(|g| view.bindings(g))
                    .collect::<Result<Vec<_>, _>>()?;
                layout_totals(&sets, &limits)?
            }
            CreateRenderPipeline(h, d) => {
                let minimums = self.pipeline(d, &view)?;
                self.minimums.insert(h.index, minimums);
            }
            BeginRenderPass(desc) => {
                let first = desc
                    .colors
                    .first()
                    .map(|a| a.view)
                    .or_else(|| desc.depth.as_ref().map(|a| a.view))
                    .ok_or("empty render pass; fix: attach color or depth")?;
                let attachment = view.attachment(&first)?;
                let size = attachment.size;
                if desc.colors.len() > limits.max_color_attachments as usize
                    || size.width > limits.max_framebuffer_width
                    || size.height > limits.max_framebuffer_height
                {
                    return Err(
                        "Vulkan render pass limit; fix: reduce the attachment count or dimensions"
                            .into(),
                    );
                }
                self.pass = Pass {
                    size: (size.width, size.height),
                    samples: Some(attachment.samples),
                    ..Pass::default()
                };
            }
            SetPipeline(h) => self.pass.pipeline = Some(h.index),
            SetBindGroup(slot, _) if *slot >= limits.max_bound_descriptor_sets => {
                return Err(
                    "Vulkan bind group slot limit; fix: use a slot inside the device limit".into(),
                );
            }
            SetVertexBuffer(slot, _, _, size) => {
                if *slot >= limits.max_vertex_input_bindings {
                    return Err(
                        "Vulkan vertex buffer slot limit; fix: use a slot inside the device limit"
                            .into(),
                    );
                }
                self.pass.vertices.insert(*slot, *size);
            }
            SetIndexBuffer(_, format, _, size) => self.pass.index = Some((*format, *size)),
            SetScissor(s) => {
                let (width, height) = self.pass.size;
                if s.x.checked_add(s.width).is_none_or(|x| x > width)
                    || s.y.checked_add(s.height).is_none_or(|y| y > height)
                {
                    return Err(
                        "Vulkan scissor exceeds attachments; fix: clip to render area".into(),
                    );
                }
            }
            SetViewport(v) => {
                let (x, y, w, h) = (v.x.value(), v.y.value(), v.width.value(), v.height.value());
                let [lower, upper] = limits.viewport_bounds_range;
                if w > limits.max_viewport_dimensions[0] as f32
                    || h > limits.max_viewport_dimensions[1] as f32
                    || x < lower
                    || y < lower
                    || x + w > upper
                    || y + h > upper
                {
                    return Err("Vulkan viewport limit; fix: reduce viewport bounds".into());
                }
            }
            Draw(..) | DrawIndexed(..) | DrawIndirect(..) | DrawIndexedIndirect(..) => {
                self.draw(c, &view)?
            }
            WriteTexture(h, area, ..) | WriteTextureMip(h, area, ..) => {
                let format = view.texture(h)?.format;
                let size = Size {
                    width: area.width,
                    height: area.height,
                };
                footprint(size, format, self.cx.max_buffer_size)?;
            }
            ReadTexture { texture, .. } => {
                let d = view.texture(texture)?;
                footprint(d.size, d.format, self.cx.max_buffer_size)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn texture(&self, d: &TextureDesc, levels: u32) -> Result<(), String> {
        let usage = cv::texture_usage(d);
        let limits = self.formats.get(&(cv::format(d.format), usage)).ok_or(
            "Vulkan image format and usage unsupported; fix: choose another format or usage",
        )?;
        if d.size.width > limits.max_extent.width
            || d.size.height > limits.max_extent.height
            || levels > limits.max_mip_levels
            || d.layers.max(1) > limits.max_array_layers
            || !limits.sample_counts.contains(cv::samples(d.samples))
        {
            return Err(
                "Vulkan image limit exceeded; fix: lower dimensions, layers, mips or samples"
                    .into(),
            );
        }
        if d.samples != SampleCount::One && !d.usage.contains(TextureUsage::RENDER_ATTACHMENT) {
            return Err("multisampled image needs attachment usage; fix: use one sample or declare RENDER_ATTACHMENT".into());
        }
        Ok(())
    }

    fn pipeline(
        &self,
        desc: &PipelineDesc,
        view: &ValidationView<'_, '_>,
    ) -> Result<Minimums, String> {
        let limits = self.cx.properties.limits;
        let shader = self
            .shader(desc.shader.index)
            .ok_or("unknown Vulkan shader module; fix: create it from a registered shader")?;
        if shader
            .artifact
            .vertex_layouts
            .binary_search(&vertex_layouts_digest(&desc.vertices))
            .is_err()
        {
            return Err(
                "missing Vulkan vertex layout; fix: bake this shader with its vertex layout".into(),
            );
        }
        if desc.targets.len() > limits.max_color_attachments as usize
            || desc.vertices.len() > limits.max_vertex_input_bindings as usize
        {
            return Err("Vulkan pipeline attachment or vertex binding count exceeded".into());
        }
        if !self.cx.independent_blend
            && desc
                .targets
                .windows(2)
                .any(|w| w[0].blend != w[1].blend || w[0].write_mask != w[1].write_mask)
        {
            return Err("Vulkan independent blending unavailable; fix: use the same blend and mask for every target".into());
        }
        let groups = view.layout(&desc.layout)?;
        let mut entries = Vec::new();
        for (stage, range) in [
            (Stages::Vertex, Some(desc.vertex_entry)),
            (Stages::Fragment, desc.fragment_entry),
        ] {
            let Some(range) = range else { continue };
            let name = arena(self.frame, range)?;
            if name.contains(&0) {
                return Err("Vulkan entry contains a null byte".into());
            }
            let entry = shader
                .artifact
                .reflection
                .entries
                .iter()
                .find(|e| e.stage == stage && e.name.as_bytes() == name)
                .ok_or(
                    "Vulkan shader entry mismatch; fix: name a baked entry of the correct stage",
                )?;
            for b in &entry.bindings {
                let found = match groups.get(b.group as usize) {
                    Some(g) => view.bindings(g)?.iter().find(|e| e.binding == b.binding),
                    None => None,
                };
                if !found.is_some_and(|e| {
                    e.kind == b.kind
                        && (e.visibility == stage || e.visibility == Stages::VertexFragment)
                }) {
                    return Err("Vulkan shader binding mismatch; fix: match the reflected slot, type and stage".into());
                }
            }
            entries.push(entry);
        }
        let mut locations = std::collections::BTreeSet::new();
        for vertex in &desc.vertices {
            if vertex.stride > u64::from(limits.max_vertex_input_binding_stride) {
                return Err("Vulkan vertex stride limit; fix: reduce stride".into());
            }
            for a in &vertex.attributes {
                if a.offset > u64::from(limits.max_vertex_input_attribute_offset)
                    || a.location >= limits.max_vertex_input_attributes
                    || !locations.insert(a.location)
                {
                    return Err("Vulkan vertex attribute limit or duplicate location; fix: use distinct supported locations and offsets".into());
                }
            }
        }
        if entries[0]
            .vertex_inputs
            .iter()
            .any(|location| !locations.contains(location))
        {
            return Err(
                "missing Vulkan vertex attribute; fix: supply every reflected location".into(),
            );
        }
        Ok(minimums(&entries))
    }

    fn draw(&self, c: &Command, view: &ValidationView<'_, '_>) -> Result<(), String> {
        use Command::*;
        let (_, pipeline) = view.drawing();
        if self.pass.samples != Some(pipeline.samples) {
            return Err(
                "Vulkan pass sample count mismatch; fix: match samples to the pipeline".into(),
            );
        }
        let index = self.pass.pipeline.ok_or("validated pipeline")?;
        for (&(group, slot), &minimum) in self.pipeline_minimums(index).into_iter().flatten() {
            let size = view.group(group)?.iter().find_map(|b| match b.resource {
                BindingResource::Buffer(_, _, size) if b.binding == slot => Some(size),
                _ => None,
            });
            if size.is_none_or(|size| size < minimum) {
                return Err(
                    "Vulkan shader buffer binding too small; fix: bind the reflected minimum bytes"
                        .into(),
                );
            }
        }
        let (span, instances, indexed) = match c {
            Draw(s, i) => (s, i, false),
            DrawIndexed(s, _, i) => (s, i, true),
            DrawIndexedIndirect(..) if !self.cx.robust_indices => {
                return Err("Vulkan indexed indirect requires sized robust index fetch; fix: use DrawIndexed".into());
            }
            _ => return Ok(()),
        };
        if instances.start != 0 && !self.caps.contains(Capabilities::BASE_INSTANCE) {
            return Err("ungranted BaseInstance; fix: use first instance zero".into());
        }
        if indexed {
            let (format, size) = self.pass.index.ok_or("validated index buffer")?;
            let width = match format {
                IndexFormat::Uint16 => 2,
                IndexFormat::Uint32 => 4,
            };
            if u64::from(span.end) * width > size {
                return Err(
                    "Vulkan index count exceeds the bound slice; fix: use a smaller span".into(),
                );
            }
        }
        if span.start < span.end && instances.start < instances.end {
            for (slot, vertex) in pipeline.vertices.iter().enumerate() {
                let end = match vertex.step {
                    VertexStep::Instance => instances.end,
                    VertexStep::Vertex if indexed => continue,
                    VertexStep::Vertex => span.end,
                };
                let size = self.pass.vertices.get(&(slot as u32)).copied().unwrap_or(0);
                for attr in &vertex.attributes {
                    let used = u64::from(end - 1)
                        .checked_mul(vertex.stride)
                        .and_then(|n| n.checked_add(attr.offset + vertex_width(attr.format)));
                    if used.is_none_or(|used| used > size) {
                        return Err(
                            "Vulkan draw exceeds a bound vertex slice; fix: use a smaller span"
                                .into(),
                        );
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/support/preflight_tests.rs"]
mod tests;
