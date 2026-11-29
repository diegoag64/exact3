//! The oldest admitted system runs an ordinary baked pipeline: its libraries
//! are compiled and stamped for that system, and it draws there with the
//! layer paced by `nextDrawable` (LLP 1187 Summary, D3, D4.2).
use super::*;
use pacing_tests::{PacingSeed, SURFACE, attached, presents_through_next_drawable};
use tests::modes;

/// The admitted minimum system of this build's library target.
fn admitted() -> (u16, u8) {
    match target() {
        MetalTarget::MacOs => (13, 0),
        MetalTarget::VisionOs | MetalTarget::VisionOsSimulator => (1, 0),
        _ => (16, 0),
    }
}

/// The system a metallib was compiled for, from its header: the major
/// version at bytes 12 and 13, the minor at byte 14.
fn library_system(library: &[u8]) -> (u16, u8) {
    assert_eq!(&library[..4], b"MTLB", "not a Metal library");
    (u16::from_le_bytes([library[12], library[13]]), library[14])
}

#[test]
fn an_ordinary_baked_pipeline_built_for_the_oldest_system_draws() {
    let rec = exact_gpu_bake::rewrite_frames(
        &[modes::frame(SampleCount::One, false, false)],
        target(),
        MetalMathMode::DefaultFast,
    )
    .unwrap();
    let (major, minor) = admitted();
    for variant in &rec.metal_variants {
        assert_eq!(variant.abi.min_os, format!("{major}.{minor}"), "the stamp");
        for library in &variant.libraries {
            assert_eq!(library_system(library), (major, minor), "the library");
        }
    }
    let mut d = attached(PacingSeed::LinkAbsent);
    assert_eq!(
        d.pace_metal_layer(SURFACE, None).unwrap(),
        Pacing::NextDrawable(pacing::LINK_ABSENT)
    );
    d.register_shaders(rec.metal_variants).unwrap();
    d.submit(SubmissionId(1), &rec.frames[0]);
    assert!(d.event.waitUntilSignaledValue_timeoutMS(d.serial, 5000));
    let replies = d.poll();
    assert!(
        replies.iter().any(|r| r.body == ReplyBody::Committed),
        "{replies:?}"
    );
    presents_through_next_drawable(&mut d);
}
