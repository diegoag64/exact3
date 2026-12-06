//! The oldest admitted system runs an ordinary baked pipeline: its libraries
//! are compiled and stamped for that system, and it draws there, paced by
//! `CADisplayLink` where `CAMetalDisplayLink` is absent and by the layer's
//! `nextDrawable` where both are (LLP 1187 Summary, D3, D4.2; LLP 1187.000 A2).
use super::*;
use pacing_tests::{
    PacingSeed, SURFACE, attached, frame_presenting, presents_through_next_drawable,
    submit_and_wait,
};
use std::time::Duration;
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

/// Without `CAMetalDisplayLink`, a system with `CADisplayLink` (iOS and tvOS 16)
/// paces the executor by it: an update is a display update with the target the
/// link gives, and the frame that takes it presents through the layer's own
/// drawable. A system with neither leaves the layer on `nextDrawable`.
#[test]
fn without_the_metal_link_the_executor_paces_by_cadisplaylink() {
    let mut d = attached(PacingSeed::MetalLinkAbsent);
    let mut exec = MetalFrameExecutor::new(SURFACE);
    let pacing = exec.attach_and_pace(&mut d, SURFACE).unwrap();
    // Every admitted phone system has the class, so the check runs its path there.
    assert_eq!(
        ffi::ca_display_link_class_available(),
        cfg!(any(target_os = "ios", target_os = "tvos"))
    );
    if !ffi::ca_display_link_class_available() {
        assert_eq!(pacing, Pacing::NextDrawable(pacing::LINK_ABSENT));
        presents_through_next_drawable(&mut d);
        return;
    }
    assert_eq!(pacing, Pacing::DisplayLink);
    let (delivered, paused) = d.display_link_updates(SURFACE).unwrap();
    assert_eq!(
        (delivered, paused),
        (0, true),
        "disabled updates start it paused"
    );
    exec.updates(true).unwrap();
    let wake = NoticeWake::default();
    wake.bind();
    let before = ffi::host_time_ns();
    let wait = exec
        .wait(&wake.arm(), Some(before + 2_000_000_000), 1_000_000_000)
        .unwrap();
    let Wait::Update {
        target,
        period,
        kind,
        binding,
    } = wait
    else {
        panic!("expected a CADisplayLink update, got {wait:?}");
    };
    let after = ffi::host_time_ns();
    assert_eq!(kind, TargetKind::Display);
    assert!(
        (1_000_000..=250_000_000).contains(&period),
        "period {period} ns"
    );
    assert!(
        target + period >= before && target <= after + 2 * period,
        "target {target} outside [{before}, {after}] by more than a period"
    );
    d.reset_counters();
    let replies = submit_and_wait(&mut d, &frame_presenting());
    drop(binding);
    assert!(
        !replies
            .iter()
            .any(|r| matches!(r.body, ReplyBody::PresentSkipped { .. })),
        "{replies:?}"
    );
    assert_eq!(
        d.counters().presents,
        1,
        "presented through the layer's drawable"
    );
    exec.updates(false).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let (stopped, _) = d.display_link_updates(SURFACE).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(d.display_link_updates(SURFACE).unwrap(), (stopped, true));
}

/// Where both links are absent the seed standing for that system leaves the
/// layer on `nextDrawable`, on every system, the phone simulator included.
#[test]
fn without_either_link_the_layer_presents_through_next_drawable() {
    let mut d = attached(PacingSeed::LinkAbsent);
    let mut exec = MetalFrameExecutor::new(SURFACE);
    assert_eq!(
        exec.attach_and_pace(&mut d, SURFACE).unwrap(),
        Pacing::NextDrawable(pacing::LINK_ABSENT)
    );
    presents_through_next_drawable(&mut d);
}
