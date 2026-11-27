//! The size and limit rules, on limits written here.
use super::*;

fn limits() -> vk::PhysicalDeviceLimits {
    vk::PhysicalDeviceLimits {
        max_bound_descriptor_sets: 4,
        max_per_stage_descriptor_uniform_buffers: 12,
        max_per_stage_descriptor_storage_buffers: 8,
        max_per_stage_descriptor_sampled_images: 16,
        max_per_stage_descriptor_samplers: 16,
        max_per_stage_resources: 128,
        max_descriptor_set_uniform_buffers: 72,
        max_descriptor_set_storage_buffers: 24,
        max_descriptor_set_sampled_images: 96,
        max_descriptor_set_samplers: 80,
        min_uniform_buffer_offset_alignment: 16,
        min_storage_buffer_offset_alignment: 16,
        max_uniform_buffer_range: 65536,
        max_storage_buffer_range: 1 << 27,
        ..Default::default()
    }
}

fn uniforms(n: u32, visibility: Stages) -> Vec<BindingLayout> {
    (0..n)
        .map(|binding| BindingLayout {
            binding,
            kind: BindingKind::Uniform,
            visibility,
        })
        .collect()
}

#[test]
fn sets_supported_alone_can_exceed_a_stage_limit_together() {
    let a = uniforms(7, Stages::Fragment);
    let b = uniforms(7, Stages::VertexFragment);
    assert!(layout_totals(&[&a], &limits()).is_ok());
    assert!(layout_totals(&[&b], &limits()).is_ok());
    let err = layout_totals(&[&a, &b], &limits()).unwrap_err();
    assert!(err.contains("descriptor limit"), "{err}");
    let vertex = uniforms(7, Stages::Vertex);
    assert!(layout_totals(&[&a, &vertex], &limits()).is_ok());
    let five = vec![a.as_slice(); 5];
    assert!(
        layout_totals(&five, &limits())
            .unwrap_err()
            .contains("set limit")
    );
}

#[test]
fn binding_offsets_follow_the_interface_alignment_on_a_lenient_device() {
    let limits = limits();
    for kind in [BindingKind::Uniform, BindingKind::StorageRead] {
        assert!(binding(kind, 16, 16, &limits).is_err(), "{kind:?} at 16");
        assert!(binding(kind, 256, 16, &limits).is_ok());
    }
    let strict = vk::PhysicalDeviceLimits {
        min_uniform_buffer_offset_alignment: 512,
        ..limits
    };
    assert!(binding(BindingKind::Uniform, 256, 16, &strict).is_err());
    assert!(binding(BindingKind::Uniform, 0, 65537, &limits).is_err());
}

#[test]
fn a_footprint_that_does_not_fit_the_host_or_a_buffer_is_refused() {
    let size = |width, height| Size { width, height };
    assert_eq!(footprint(size(3, 2), Format::Rgba8Unorm, 1 << 20), Ok(24));
    assert!(footprint(size(1024, 1024), Format::Rgba8Unorm, (4 << 20) - 1).is_err());
    let max = size(u32::MAX, u32::MAX);
    assert!(
        footprint(max, Format::Rgba16Float, u64::MAX).is_err(),
        "the product wraps u64"
    );
    let host = u64::try_from(usize::MAX).unwrap_or(u64::MAX);
    if host < u64::MAX / 2 {
        assert!(footprint(size(1 << 16, 1 << 16), Format::Rgba8Unorm, u64::MAX).is_err());
    }
}
