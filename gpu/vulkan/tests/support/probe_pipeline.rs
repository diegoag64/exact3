//! What `corpus::probe`'s words `modules` and `layout` do inside the executor's pipeline
//! creation. No product path reaches either.
//!
//! `modules` makes each stage's shader module afresh at its pipeline's creation, on the
//! thread that makes the pipeline, and destroys it after the pipeline is made, in place of
//! the module made once at registration. The executor makes a module on the thread that owns
//! the device and on no other, so the word is refused where a pipeline falls to another
//! thread. `layout` makes a set layout with its binding flags chained, every flag zero, and
//! asks no layout support first.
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
pub(super) fn afresh(
    cx: &Rc<ffi::Context>,
    threads: Option<crate::trace::Threads>,
    jobs: &[Pending],
    compiler: &Arc<ffi::Compiler>,
    dealt: &[ffi::Dealt],
) -> Vec<Compiled> {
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
            desc: p.job.desc.clone(),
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
