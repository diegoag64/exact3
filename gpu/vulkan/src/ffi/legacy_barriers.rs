use super::*;
use crate::hazards::{Access, Stage};
use std::collections::BTreeMap;

fn stages(scope: Stage, empty: vk::PipelineStageFlags) -> vk::PipelineStageFlags {
    if scope.is_empty() {
        return empty;
    }
    let input = Stage::INDEX_INPUT | Stage::VERTEX_ATTRIBUTE_INPUT;
    let low = u32::try_from((scope & !input).as_raw()).expect("unlowered Vulkan stage");
    let mut result = vk::PipelineStageFlags::from_raw(low);
    if scope.intersects(input) {
        result |= vk::PipelineStageFlags::VERTEX_INPUT;
    }
    result
}

fn access(scope: Access) -> vk::AccessFlags {
    let shader_read = Access::SHADER_SAMPLED_READ | Access::SHADER_STORAGE_READ;
    let shader_write = Access::SHADER_STORAGE_WRITE;
    let low = u32::try_from((scope & !(shader_read | shader_write)).as_raw())
        .expect("unlowered Vulkan access");
    let mut result = vk::AccessFlags::from_raw(low);
    if scope.intersects(shader_read) {
        result |= vk::AccessFlags::SHADER_READ;
    }
    if scope.intersects(shader_write) {
        result |= vk::AccessFlags::SHADER_WRITE;
    }
    result
}

#[derive(Default)]
struct Batch {
    buffers: Vec<vk::BufferMemoryBarrier<'static>>,
    images: Vec<vk::ImageMemoryBarrier<'static>>,
}

impl Encoder {
    pub(super) fn legacy_barriers(
        &self,
        buffers: &[vk::BufferMemoryBarrier2<'_>],
        images: &[vk::ImageMemoryBarrier2<'_>],
    ) -> u64 {
        // The old call takes stages per call. Equal pairs share a call without widening a scope.
        let mut batches = BTreeMap::<_, Batch>::new();
        let pair = |src, dst| {
            (
                stages(src, vk::PipelineStageFlags::TOP_OF_PIPE).as_raw(),
                stages(dst, vk::PipelineStageFlags::BOTTOM_OF_PIPE).as_raw(),
            )
        };
        for b in buffers {
            batches
                .entry(pair(b.src_stage_mask, b.dst_stage_mask))
                .or_default()
                .buffers
                .push(
                    vk::BufferMemoryBarrier::default()
                        .src_access_mask(access(b.src_access_mask))
                        .dst_access_mask(access(b.dst_access_mask))
                        .src_queue_family_index(b.src_queue_family_index)
                        .dst_queue_family_index(b.dst_queue_family_index)
                        .buffer(b.buffer)
                        .offset(b.offset)
                        .size(b.size),
                );
        }
        for b in images {
            batches
                .entry(pair(b.src_stage_mask, b.dst_stage_mask))
                .or_default()
                .images
                .push(
                    vk::ImageMemoryBarrier::default()
                        .src_access_mask(access(b.src_access_mask))
                        .dst_access_mask(access(b.dst_access_mask))
                        .old_layout(b.old_layout)
                        .new_layout(b.new_layout)
                        .src_queue_family_index(b.src_queue_family_index)
                        .dst_queue_family_index(b.dst_queue_family_index)
                        .image(b.image)
                        .subresource_range(b.subresource_range),
                );
        }
        let count = batches.len() as u64;
        for ((src, dst), batch) in batches {
            #[cfg(test)]
            let mut batch = batch;
            #[cfg(test)]
            self.cx
                .trace
                .borrow_mut()
                .lowered(src, dst, &mut batch.buffers, &mut batch.images);
            native!(self.cx, Barrier);
            // SAFETY: Recording is outside the pass. Lowering preserves each tracked scope and subresource.
            unsafe {
                self.cx.raw.cmd_pipeline_barrier(
                    self.cmd,
                    vk::PipelineStageFlags::from_raw(src),
                    vk::PipelineStageFlags::from_raw(dst),
                    vk::DependencyFlags::empty(),
                    &[],
                    &batch.buffers,
                    &batch.images,
                );
            }
        }
        count
    }
}
