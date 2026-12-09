//! Vulkan compute pass encoding and per-dispatch hazard barriers (LLP 1232.002 D4).
use crate::{ffi, hazards::*, resources::Resources, *};
use ash::vk;

/// Encodes the compute pass whose commands begin `rest`, and returns how many precede `EndComputePass`.
pub(super) fn pass(
    encoder: &ffi::Encoder,
    access: &mut Accesses<'_>,
    r: &Resources<'_>,
    desc: &ComputePassDesc,
    rest: &[Command],
    count: &mut Counters,
) -> Result<usize, ffi::Error> {
    lap!(encoder.cx, Record);
    for view_handle in &desc.reads {
        let view = r.view(view_handle.index);
        let image = r.texture(view.texture_index);
        let range = image.range(view.base_mip, view.mip_count, 0, image.desc.layers.max(1));
        access.define(encoder, count, view.texture_index, image, range);
        access.image(
            view.texture_index,
            image,
            range,
            Layout::SHADER_READ_ONLY_OPTIMAL,
            COMPUTE_SAMPLED,
            false,
        );
    }
    for view_handle in &desc.writes {
        let view = r.view(view_handle.index);
        let image = r.texture(view.texture_index);
        let range = image.range(view.base_mip, view.mip_count, 0, image.desc.layers.max(1));
        access.define(encoder, count, view.texture_index, image, range);
        access.image(
            view.texture_index,
            image,
            range,
            Layout::GENERAL,
            COMPUTE_STORAGE_WRITE,
            true,
        );
    }
    access.flush(encoder, count);

    let mut pipeline: Option<(u32, &resources::ComputeState)> = None;
    let mut groups = BTreeMap::<u32, u32>::new();
    let mut bound = BTreeMap::<u32, (vk::PipelineLayout, vk::DescriptorSet)>::new();
    let mut dispatched = 0usize;

    for (i, c) in rest.iter().enumerate() {
        match c {
            Command::EndComputePass => {
                count.passes(1);
                return Ok(i);
            }
            Command::SetComputePipeline(h) => {
                if pipeline.is_none_or(|(id, _)| id != h.index) {
                    let p = r.compute_pipeline(h.index);
                    encoder.bind_compute_pipeline(p.raw.raw);
                    count.pipeline_binds(1);
                    pipeline = Some((h.index, p));
                }
            }
            Command::SetComputeBindGroup(slot, h) => {
                groups.insert(*slot, h.index);
                count.group_lookups(1);
            }
            Command::DispatchWorkgroups(..) | Command::DispatchWorkgroupsIndirect(..) => {
                let (_, p) = pipeline.expect("validated compute pipeline");
                for slot in 0..p.groups() as u32 {
                    let group = r.group(groups[&slot]);
                    for (buf_id, scope, write) in &group.buffers {
                        access.buffer(*buf_id, r.buffer(*buf_id), *scope, *write);
                    }
                    if dispatched > 0 {
                        for img in &group.images {
                            if img.storage {
                                let image = r.texture(img.texture);
                                let range = image.range(
                                    img.base_mip,
                                    img.mip_count,
                                    0,
                                    image.desc.layers.max(1),
                                );
                                access.image(
                                    img.texture,
                                    image,
                                    range,
                                    Layout::GENERAL,
                                    COMPUTE_STORAGE_WRITE,
                                    true,
                                );
                            }
                        }
                    }
                }
                if let Command::DispatchWorkgroupsIndirect(buf, _) = c {
                    access.buffer(
                        buf.index,
                        r.buffer(buf.index),
                        Scope(Stage::DRAW_INDIRECT, Access::INDIRECT_COMMAND_READ),
                        false,
                    );
                }
                access.flush(encoder, count);
                for slot in 0..p.groups() as u32 {
                    let group = r.group(groups[&slot]);
                    let key = (p.layout.raw.raw, group.set);
                    if bound.get(&slot) != Some(&key) {
                        encoder.bind_compute_group(p.layout.raw.raw, slot, group.set);
                        bound.insert(slot, key);
                        count.descriptor_binds(1);
                    }
                }
                match c {
                    Command::DispatchWorkgroups(x, y, z) => encoder.dispatch(*x, *y, *z),
                    Command::DispatchWorkgroupsIndirect(buf, offset) => {
                        encoder.dispatch_indirect(r.buffer(buf.index), *offset);
                    }
                    _ => unreachable!(),
                }
                dispatched += 1;
                count.draws(1);
            }
            _ => unreachable!("validated compute pass"),
        }
    }
    unreachable!("validated closed compute pass")
}
