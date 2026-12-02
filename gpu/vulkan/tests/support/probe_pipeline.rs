//! What `corpus::probe`'s words `modules`, `layout` and `warm` do inside the executor's
//! pipeline creation. No product path reaches any of it.
//!
//! `modules` makes each stage's shader module afresh at its pipeline's creation, on the
//! thread that makes the pipeline, and destroys it after the pipeline is made, in place of
//! the module made once at registration. The executor makes a module on the thread that owns
//! the device and on no other, so the word is refused where a pipeline falls to another
//! thread. `layout` makes a set layout with its binding flags chained, every flag zero, and
//! asks no layout support first. `warm` has a thread make and destroy one small pipeline
//! that is none of a fixture's before it makes any of the frame's.
use super::*;

/// The words of each stage's module, where the probe's `modules` word is set, and nothing
/// where it is not.
pub(super) fn words(
    stages: &[(vk::ShaderStageFlags, vk::ShaderModule, CString)],
    shader: &Shader,
) -> Vec<Vec<u32>> {
    if !crate::model::matched().modules {
        return vec![];
    }
    let made = |module: &vk::ShaderModule| shader.modules.iter().position(|m| m.raw == *module);
    let words = |(_, module, _): &(_, vk::ShaderModule, _)| {
        shader.artifact.modules[made(module).expect("the stage's registered module")].clone()
    };
    stages.iter().map(words).collect()
}

/// Makes a batch whose stages' modules are made afresh: each pipeline in turn on this
/// thread, its modules just before it and destroyed just after.
pub(super) fn afresh<'d>(
    cx: &Rc<ffi::Context>,
    threads: Option<crate::trace::Threads>,
    jobs: &[Pending<'_>],
    compiler: ffi::Compiler<'d>,
    dealt: &[ffi::Dealt],
) -> Vec<Compiled<'d>> {
    let here = match threads {
        None => jobs.len() == 1,
        Some(threads) => threads.most.is_none(),
    };
    assert!(
        here,
        "the modules word makes a pipeline's modules on the thread that owns the device: have every pipeline made there with `inline`"
    );
    let made = jobs.iter().zip(dealt).map(|(p, dealt)| {
        let module = |words: &Vec<u32>| {
            let info = vk::ShaderModuleCreateInfo::default().code(words);
            cx.shader(&info).expect("a probe's fresh shader module")
        };
        let modules: Vec<_> = p.job.fresh.iter().map(module).collect();
        cx.trace.borrow_mut().fresh_modules += modules.len() as u64;
        let fresh = |((stage, _, name), module): (&(_, _, CString), &ffi::Owned<_>)| {
            (*stage, module.raw, name.clone())
        };
        let job = Prepared {
            desc: p.job.desc,
            stages: p.job.stages.iter().zip(&modules).map(fresh).collect(),
            layout: p.job.layout,
            pass: p.job.pass,
            feedback: p.job.feedback,
            matched: p.job.matched,
            fresh: vec![],
        };
        // The modules outlive the native call and are destroyed as this returns.
        job.compile(compiler, *dealt)
    });
    made.collect()
}

impl GroupLayout {
    /// The layout as the reference makes one: its binding flags chained and all zero, and no
    /// support query. The reference also numbers a layout's bindings densely and its shaders
    /// to match; a baked shader keeps its own numbers, so bindings that are not dense
    /// already are refused.
    pub(super) fn flagged(
        cx: &Rc<ffi::Context>,
        entries: &[BindingLayout],
        slots: &[vk::DescriptorSetLayoutBinding<'_>],
    ) -> Result<Self, ffi::Error> {
        let dense = slots
            .iter()
            .map(|slot| slot.binding)
            .eq(0..slots.len() as u32);
        assert!(dense, "the layout word renumbers no binding: {slots:?}");
        let flags = vec![vk::DescriptorBindingFlags::empty(); slots.len()];
        let mut chained =
            vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&flags);
        let info = vk::DescriptorSetLayoutCreateInfo::default().bindings(slots);
        // The structure is core from Vulkan 1.2; below it the layout is only unqueried.
        let chain = cx.profile.api_version >= vk::API_VERSION_1_2;
        let info = if chain {
            info.push_next(&mut chained)
        } else {
            info
        };
        crate::model::matched().log(|| {
            format!(
                "set layout: flags none, zero binding flags chained {chain}, unqueried, {slots:?}"
            )
        });
        Ok(Self {
            raw: cx.set_layout(&info)?,
            entries: entries.iter().map(|e| (e.binding, e.clone())).collect(),
        })
    }
}

/// A module of the warming pipeline: an entry `main` that writes zeros to its one output,
/// the position of a vertex or the first colour of a fragment.
fn warming_words(fragment: bool) -> Vec<u32> {
    let (model, decoration, value) = if fragment { (4, 30, 0) } else { (0, 11, 0) };
    let main = [0x6e69_616d, 0];
    let mut words = vec![0x0723_0203, 0x0001_0000, 0, 11, 0];
    // Capability Shader; memory model Logical GLSL450; the entry point and its interface.
    words.extend([0x0002_0011, 1, 0x0003_000e, 0, 1]);
    words.extend([0x0006_000f, model, 9, main[0], main[1], 6]);
    if fragment {
        // Execution mode OriginUpperLeft.
        words.extend([0x0003_0010, 9, 7]);
    }
    // Decorate the output: BuiltIn Position, or Location 0.
    words.extend([0x0004_0047, 6, decoration, value]);
    // void, its function type, float, vec4, an output pointer to it and the output.
    words.extend([0x0002_0013, 1, 0x0003_0021, 2, 1, 0x0003_0016, 3, 32]);
    words.extend([
        0x0004_0017,
        4,
        3,
        4,
        0x0004_0020,
        5,
        3,
        4,
        0x0004_003b,
        5,
        6,
        3,
    ]);
    // Zero, a vec4 of it, and a function that stores it.
    words.extend([0x0004_002b, 3, 7, 0, 0x0007_002c, 4, 8, 7, 7, 7, 7]);
    words.extend([0x0005_0036, 1, 9, 0, 2, 0x0002_00f8, 10]);
    words.extend([0x0003_003e, 6, 8, 0x0001_00fd, 0x0001_0038]);
    words
}

/// What a warming pipeline is made from, none of it a fixture's: two modules of its own, a
/// layout with no set, and one colour target.
pub(crate) struct Kit {
    modules: [ffi::Owned<vk::ShaderModule>; 2],
    layout: ffi::Owned<vk::PipelineLayout>,
    pass: Option<ffi::Owned<vk::RenderPass>>,
    desc: PipelineDesc,
}

impl Kit {
    pub fn new(cx: &Rc<ffi::Context>) -> Self {
        let module = |fragment| {
            let words = warming_words(fragment);
            let info = vk::ShaderModuleCreateInfo::default().code(&words);
            cx.shader(&info).expect("the warming pipeline's module")
        };
        let desc = PipelineDesc {
            layout: Handle::new(0, 1),
            shader: Handle::new(0, 1),
            vertex_entry: ByteRange {
                offset: 0,
                length: 0,
            },
            fragment_entry: None,
            vertices: vec![],
            targets: vec![ColorTarget {
                format: Format::Rgba8Unorm,
                blend: None,
                write_mask: 15,
            }],
            depth: None,
            topology: Topology::TriangleList,
            strip_index: None,
            samples: SampleCount::One,
            cull: Cull::None,
            front: FrontFace::Ccw,
        };
        let pass = (cx.profile.rendering == Path::Legacy).then(|| {
            let key = crate::legacy::PassKey::pipeline(&desc);
            key.alone(cx).expect("the warming pipeline's pass")
        });
        let layout = cx.pipeline_layout(&vk::PipelineLayoutCreateInfo::default());
        Self {
            modules: [module(false), module(true)],
            layout: layout.expect("the warming pipeline's layout"),
            pass,
            desc,
        }
    }

    /// The warming pipeline's record, which any thread makes it from.
    pub(super) fn job(&self) -> Prepared<'_> {
        let stage = |stage, module: &ffi::Owned<vk::ShaderModule>| {
            (stage, module.raw, CString::new("main").unwrap())
        };
        Prepared {
            desc: &self.desc,
            stages: vec![
                stage(vk::ShaderStageFlags::VERTEX, &self.modules[0]),
                stage(vk::ShaderStageFlags::FRAGMENT, &self.modules[1]),
            ],
            layout: self.layout.raw,
            pass: self.pass.as_ref().map(|pass| pass.raw),
            feedback: false,
            matched: Default::default(),
            fresh: vec![],
        }
    }

    /// Makes the warming pipeline on the calling thread, which owns the device, and
    /// destroys it.
    pub fn warm(&self, cx: &Rc<ffi::Context>) {
        self.job().warm(cx.compiler());
    }
}

impl Prepared<'_> {
    /// Makes this warming pipeline on the calling thread and destroys it. The call is
    /// counted as a warming call, apart from the frame's, and is given no pipeline cache.
    pub(super) fn warm(&self, compiler: ffi::Compiler<'_>) {
        let (made, _) = self.with_record(|info, _| compiler.warming().create(info));
        drop(made.expect("a probe's warming pipeline"));
    }
}
