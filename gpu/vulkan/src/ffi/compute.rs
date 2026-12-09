//! Vulkan compute pipeline creation and compute dispatch FFI helpers (LLP 1232.002 D4).
use super::*;

impl Context {
    pub(crate) fn compute_pipeline(
        self: &Rc<Self>,
        info: &vk::ComputePipelineCreateInfo<'_>,
    ) -> Result<Owned<vk::Pipeline>> {
        // SAFETY: The shader module, pipeline layout, and pipeline cache belong to this live device.
        let made = unsafe {
            self.raw
                .create_compute_pipelines(self.cache, std::slice::from_ref(info), None)
                .map_err(|(pipelines, err)| {
                    for p in pipelines {
                        if p != vk::Pipeline::null() {
                            self.raw.destroy_pipeline(p, None);
                        }
                    }
                    err
                })
        };
        made.map(|mut pipelines| Owned::new(pipelines.remove(0), self))
    }
}

impl Encoder {
    pub(crate) fn bind_compute_pipeline(&self, pipeline: vk::Pipeline) {
        // SAFETY: Recording is outside any render pass and `pipeline` belongs to this live device.
        unsafe {
            self.cx
                .raw
                .cmd_bind_pipeline(self.cmd, vk::PipelineBindPoint::COMPUTE, pipeline);
        }
    }

    pub(crate) fn bind_compute_group(
        &self,
        layout: vk::PipelineLayout,
        slot: u32,
        set: vk::DescriptorSet,
    ) {
        // SAFETY: Recording is outside any render pass and `layout` and `set` belong to this live device.
        unsafe {
            self.cx.raw.cmd_bind_descriptor_sets(
                self.cmd,
                vk::PipelineBindPoint::COMPUTE,
                layout,
                slot,
                &[set],
                &[],
            );
        }
    }

    pub(crate) fn dispatch(&self, x: u32, y: u32, z: u32) {
        // SAFETY: A compute pipeline and its validated descriptor sets are bound outside any render pass.
        unsafe { self.cx.raw.cmd_dispatch(self.cmd, x, y, z) };
    }

    pub(crate) fn dispatch_indirect(&self, buffer: &Buffer, offset: u64) {
        // SAFETY: Shared validation guarantees `buffer` has INDIRECT usage and 12 bytes at 4-byte aligned `offset`.
        unsafe {
            self.cx
                .raw
                .cmd_dispatch_indirect(self.cmd, buffer.raw(), offset);
        }
    }
}
