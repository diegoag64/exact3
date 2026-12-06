//! Display-link pacing on a layer in no window, with seeds (LLP 1187 D4.2, D7).
use super::*;
use objc2_quartz_core::CAMetalLayer;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PacingSeed {
    #[default]
    None,
    /// Keep the drawable of an update no frame took.
    HoldMissed,
    /// Raise an Objective-C exception inside the update.
    ThrowInUpdate,
    /// Let the pacing thread run on after the link is dropped.
    Unjoined,
    /// Run as on a system with neither CAMetalDisplayLink nor CADisplayLink.
    LinkAbsent,
    /// Run as on a system without CAMetalDisplayLink, so a system with
    /// CADisplayLink (iOS and tvOS 16) paces by it.
    MetalLinkAbsent,
    /// Raise an Objective-C exception while the link is scheduled.
    ThrowOnStart,
    /// Raise an Objective-C exception in the update outside its own boundary.
    ThrowOutsideUpdate,
    /// The same, with the pacing run loop's boundary removed too.
    ThrowUnbounded,
    /// Raise an Objective-C exception from the link's `invalidate`.
    InvalidateThrows,
    /// Panic on the pacing thread before it detaches the link, so the join fails.
    JoinFails,
    /// Raise an Objective-C exception from the link's resume.
    ResumeRefused,
    /// Raise an Objective-C exception from the link's frame-rate setter.
    RateRejected,
    /// Hold the first update's callback, after it has its drawable, until the test opens it.
    HoldUpdate,
    /// Start the link paused, and hold the pacing thread between its first
    /// two runs of the loop until the test opens it.
    HoldBetweenRuns,
    /// Store an update delivered while the executor has paused the source.
    DeliverWhilePaused,
    /// Make the executor's drawable slot when the layer is attached.
    EagerSlot,
    /// Keep the generation at a resume, so a callback begun while paused is taken.
    ResumeKeepsGeneration,
}

/// Where the seed `HoldUpdate` holds a callback: the held update's drawable,
/// and whether the test has let it go. A watched drawable is looked at by
/// each callback, which records whether it was still alive.
#[derive(Default)]
pub(super) struct Hold {
    state: std::sync::Mutex<(Option<usize>, bool)>,
    changed: std::sync::Condvar,
    watch: std::sync::Mutex<(Option<ffi::WatchDrawable>, Option<bool>)>,
}

impl Hold {
    /// On the pacing thread: under the seed, the first callback waits here.
    pub(super) fn wait(&self, seed: PacingSeed, drawable: usize) {
        let mut watch = self.watch.lock().unwrap();
        if let Some(watched) = &watch.0 {
            let alive = watched.alive();
            watch.1.get_or_insert(alive);
        }
        drop(watch);
        if seed != PacingSeed::HoldUpdate {
            return;
        }
        let mut state = self.state.lock().unwrap();
        if state.0.is_some() {
            return;
        }
        state.0 = Some(drawable);
        self.changed.notify_all();
        while !state.1 {
            state = self.changed.wait(state).unwrap();
        }
    }
    /// On the pacing thread, between runs of its loop: under the seed, the
    /// first time waits here.
    pub(super) fn between_runs(&self, seed: PacingSeed) {
        if seed == PacingSeed::HoldBetweenRuns {
            let mut state = self.state.lock().unwrap();
            if state.0.is_none() {
                state.0 = Some(0);
                self.changed.notify_all();
                while !state.1 {
                    state = self.changed.wait(state).unwrap();
                }
            }
        }
    }
    pub(super) fn held(&self) -> usize {
        let mut state = self.state.lock().unwrap();
        while state.0.is_none() {
            state = self.changed.wait(state).unwrap();
        }
        state.0.unwrap()
    }
    pub(super) fn open(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }
}

impl PacingSeed {
    pub(super) fn throws_outside_the_update(self) -> bool {
        matches!(self, Self::ThrowOutsideUpdate | Self::ThrowUnbounded)
    }
}

pub(super) const SURFACE: SurfaceId = SurfaceId(5);

pub(super) fn attached(seed: PacingSeed) -> MetalDevice {
    let mut d = MetalDevice::new(Capabilities::default()).unwrap();
    d.pacing_seed = seed;
    let config = MetalSurfaceConfig {
        width: 32,
        height: 32,
        format: Format::Bgra8Unorm,
        allows_next_drawable_timeout: true,
    };
    d.attach_metal_layer(SURFACE, CAMetalLayer::new(), config)
        .unwrap();
    d
}

/// A device pacing the layer by `CAMetalDisplayLink`, or `None` where that
/// class is absent (or a seed stands for its absence): then the layer is shown
/// to be paced by `CADisplayLink` where the system has it, or to present
/// through `nextDrawable`.
pub(super) fn paced(seed: PacingSeed) -> Option<MetalDevice> {
    let mut d = attached(seed);
    let pacing = d.pace_metal_layer(SURFACE, Some(60.0)).unwrap();
    let absent = matches!(seed, PacingSeed::LinkAbsent | PacingSeed::MetalLinkAbsent);
    if pacing::link_class_available() && !absent {
        assert_eq!(pacing, Pacing::DisplayLink);
        return Some(d);
    }
    if seed != PacingSeed::LinkAbsent && ffi::ca_display_link_class_available() {
        assert_eq!(pacing, Pacing::DisplayLink);
        return None;
    }
    assert_eq!(pacing, Pacing::NextDrawable(pacing::LINK_ABSENT));
    presents_through_next_drawable(&mut d);
    None
}

/// The pacing checks hold where the class is absent: they assert the fallback.
#[test]
fn the_pacing_checks_assert_the_fallback_where_the_class_is_absent() {
    assert!(paced(PacingSeed::LinkAbsent).is_none());
}

/// A frame that creates a texture of the layer's extent, presents it and
/// destroys it; each call's texture has an index of its own.
pub(super) fn frame_presenting() -> Frame {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(100);
    let index = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let texture = Handle::new(index, 1);
    Frame {
        commands: vec![
            Command::CreateTexture(
                texture,
                TextureDesc {
                    size: Size {
                        width: 32,
                        height: 32,
                    },
                    samples: SampleCount::One,
                    usage: TextureUsage::RENDER_ATTACHMENT,
                    format: Format::Bgra8Unorm,
                    layers: 0,
                },
            ),
            Command::Present {
                target: PresentTarget::Surface {
                    surface: SURFACE,
                    texture,
                },
            },
            Command::Destroy(Kind::Texture, Handle::new(index, 1)),
        ],
        bytes: vec![],
    }
}

/// Submits `frame` and polls until it commits or faults.
pub(super) fn submit_and_wait(d: &mut MetalDevice, frame: &Frame) -> Vec<Reply> {
    let id = SubmissionId(d.serial + 1);
    d.submit(id, frame);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut replies = vec![];
    while !replies.iter().any(|r: &Reply| {
        r.submission == id && matches!(r.body, ReplyBody::Committed | ReplyBody::Fault { .. })
    }) {
        assert!(Instant::now() < deadline, "{replies:?}");
        replies.extend(d.poll());
    }
    replies
}

/// With no frame taking them, the link delivers until it pauses, and every
/// drawable it delivered is released: none is held across a missed frame.
fn missed_updates_release_their_drawables(seed: PacingSeed) -> Result<(), String> {
    let Some(d) = paced(seed) else {
        return Ok(());
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let (delivered, paused) = d.display_link_updates(SURFACE)?;
        if paused {
            if delivered != u64::from(pacing::IDLE_UPDATES) + 1 {
                return Err(format!("paused after {delivered} updates"));
            }
            break;
        }
        if Instant::now() > deadline {
            return Err(format!("{delivered} updates and the link never paused"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    // A paused link delivers nothing more.
    std::thread::sleep(Duration::from_millis(100));
    let (after, _) = d.display_link_updates(SURFACE)?;
    if after != u64::from(pacing::IDLE_UPDATES) + 1 {
        return Err(format!("{after} updates while paused"));
    }
    Ok(())
}

#[test]
fn missed_updates_release_drawables_and_the_idle_link_pauses() {
    missed_updates_release_their_drawables(PacingSeed::None).unwrap();
}

/// The seed fails only where the link paces.
fn link_paces() -> bool {
    pacing::link_class_available()
}

#[test]
fn seeded_drawable_held_across_missed_updates_is_refused() {
    if !link_paces() {
        return;
    }
    let refused = missed_updates_release_their_drawables(PacingSeed::HoldMissed).unwrap_err();
    assert!(refused.contains("never paused"), "{refused}");
}

#[test]
fn taking_an_update_resumes_a_paused_link() {
    let Some(mut d) = paced(PacingSeed::None) else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    while !d.display_link_updates(SURFACE).unwrap().1 {
        assert!(Instant::now() < deadline, "link never paused");
        std::thread::sleep(Duration::from_millis(5));
    }
    let update = d
        .next_display_update(SURFACE, Duration::from_secs(1))
        .unwrap()
        .expect("a resumed link delivers");
    assert_eq!(update.serial, u64::from(pacing::IDLE_UPDATES) + 2);
    assert!(update.target_presentation >= update.target);
}

/// Stopping joins the pacing thread: nothing it owned outlives the detach.
fn stop_releases_everything(seed: PacingSeed) -> usize {
    let Some(mut d) = paced(seed) else {
        return 0;
    };
    d.next_display_update(SURFACE, Duration::from_secs(1))
        .unwrap()
        .expect("an update");
    let probe = d.pacing_probe(SURFACE).unwrap();
    d.detach_surface(SURFACE);
    probe.alive()
}

#[test]
fn stopping_joins_the_pacing_thread() {
    for _ in 0..20 {
        assert_eq!(stop_releases_everything(PacingSeed::None), 0);
    }
}

#[test]
fn seeded_unjoined_pacing_thread_is_refused() {
    assert!(!link_paces() || stop_releases_everything(PacingSeed::Unjoined) > 0);
}

#[test]
fn an_exception_in_the_update_is_a_fault_and_stops_the_link() {
    let Some(mut d) = paced(PacingSeed::ThrowInUpdate) else {
        return;
    };
    let probe = d.pacing_probe(SURFACE).unwrap();
    let fault = d
        .next_display_update(SURFACE, Duration::from_secs(1))
        .unwrap_err();
    assert!(fault.contains("Objective-C exception"), "{fault}");
    assert_eq!(
        d.metal_pacing(SURFACE),
        Some(Pacing::NextDrawable("CAMetalDisplayLink faulted"))
    );
    assert_eq!(probe.alive(), 0);
}

/// Where the class is absent the layer keeps `nextDrawable`, and a frame presents through it.
#[test]
fn without_the_link_class_the_layer_presents_through_next_drawable() {
    let mut d = attached(PacingSeed::LinkAbsent);
    let pacing = d.pace_metal_layer(SURFACE, None).unwrap();
    assert_eq!(pacing, Pacing::NextDrawable(pacing::LINK_ABSENT));
    assert_eq!(d.metal_pacing(SURFACE), Some(pacing));
    assert!(d.next_display_update(SURFACE, Duration::ZERO).is_err());
    presents_through_next_drawable(&mut d);
}

pub(super) fn presents_through_next_drawable(d: &mut MetalDevice) {
    d.reset_counters();
    let replies = submit_and_wait(d, &frame_presenting());
    assert!(
        !replies
            .iter()
            .any(|r| matches!(r.body, ReplyBody::PresentSkipped { .. })),
        "{replies:?}"
    );
    assert_eq!(d.counters().presents, 1);
}

/// An exception that leaves the update is caught by the pacing run loop's boundary.
#[test]
fn an_exception_leaving_the_update_is_caught_by_the_run_loop_boundary() {
    let Some(mut d) = paced(PacingSeed::ThrowOutsideUpdate) else {
        return;
    };
    let probe = d.pacing_probe(SURFACE).unwrap();
    let fault = d
        .next_display_update(SURFACE, Duration::from_secs(1))
        .unwrap_err();
    assert!(fault.contains("run loop raised an exception"), "{fault}");
    // The system frames the exception unwound keep what they retained: at
    // most the pacing state, which the delegate they retain holds. The
    // update's own boundary is the one that leaves nothing behind.
    let alive = probe.alive();
    eprintln!("left alive after an exception escaped the update: {alive}");
    assert!(
        alive <= 1,
        "{alive} pacing objects outlived the escaped exception"
    );
}

/// With neither boundary, the exception reaches Rust and the process aborts;
/// the check runs that seed in a child process of this test.
#[cfg(target_os = "macos")]
#[test]
fn seeded_exception_outside_the_boundary_aborts_the_process() {
    const NAME: &str = "pacing_tests::seeded_exception_outside_the_boundary_aborts_the_process";
    if std::env::var_os("EXACT_PACING_SEED_CHILD").is_some() {
        let Some(mut d) = paced(PacingSeed::ThrowUnbounded) else {
            panic!("no link to throw from: foreign exception not raised");
        };
        let _ = d.next_display_update(SURFACE, Duration::from_secs(1));
        return;
    }
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([NAME, "--exact", "--nocapture", "--test-threads=1"])
        .env("EXACT_PACING_SEED_CHILD", "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert!(
        !child.status.success(),
        "the seeded child survived: {stderr}"
    );
    assert!(stderr.contains("foreign exception"), "{stderr}");
}

/// A link that fails to start leaves the layer on `nextDrawable`, presenting.
#[test]
fn a_link_that_fails_to_start_leaves_the_layer_on_next_drawable() {
    if !pacing::link_class_available() {
        return;
    }
    let mut d = attached(PacingSeed::ThrowOnStart);
    let refused = d.pace_metal_layer(SURFACE, None).unwrap_err();
    assert!(refused.contains("Objective-C exception"), "{refused}");
    assert_eq!(
        d.metal_pacing(SURFACE),
        Some(Pacing::NextDrawable("CAMetalDisplayLink did not start"))
    );
    presents_through_next_drawable(&mut d);
}

/// A callback that began before a resize away and back publishes nothing,
/// though its drawable has the layer's extent again.
#[test]
fn a_callback_begun_before_a_resize_away_and_back_is_retired() {
    let Some(mut d) = paced(PacingSeed::HoldUpdate) else {
        return;
    };
    let shared = d.pacer(SURFACE).unwrap().shared.clone();
    let held = shared.hold.held();
    d.resize_metal_layer(SURFACE, 16, 16).unwrap();
    d.resize_metal_layer(SURFACE, 32, 32).unwrap();
    shared.hold.open();
    let update = d
        .next_display_update(SURFACE, Duration::from_secs(1))
        .unwrap()
        .expect("an update after the resize");
    assert_ne!(
        update.drawable_id, held,
        "the held callback's drawable was handed on"
    );
}

/// An update handed to a frame the host abandons is released before the next
/// wait begins, not when it ends.
#[test]
fn an_abandoned_handoff_is_released_before_the_next_wait() {
    let Some(mut d) = paced(PacingSeed::None) else {
        return;
    };
    d.next_display_update(SURFACE, Duration::from_secs(1))
        .unwrap()
        .expect("an update");
    let handed = match &d.layers[&SURFACE].source {
        surface::NextDrawable::Paced(pending) => ffi::WatchDrawable::new(
            &pending
                .drawable
                .as_ref()
                .expect("CAMetalDisplayLink drawable")
                .0,
        ),
        _ => panic!("no drawable handed"),
    };
    let shared = d.pacer(SURFACE).unwrap().shared.clone();
    *shared.hold.watch.lock().unwrap() = (Some(handed), None);
    // The next update's callback, which runs while the GPU thread waits,
    // looks at whether the abandoned drawable is still alive.
    d.next_display_update(SURFACE, Duration::from_secs(1))
        .unwrap()
        .expect("an update");
    let alive = shared.hold.watch.lock().unwrap().1;
    assert_eq!(
        alive,
        Some(false),
        "the abandoned handoff was held across the wait"
    );
}

/// The weak import finds the class exactly where the system has it, so no
/// check above passes by taking the fallback on a system with the link. The
/// version lookup that judges it runs on the Mac only.
#[cfg(target_os = "macos")]
#[test]
fn the_weak_import_finds_the_class_where_the_system_has_it() {
    assert_eq!(
        pacing::link_class_available(),
        objc2::available!(macos = 14.0)
    );
}

/// A job sent while the pacing thread is between runs of its loop is taken
/// at once, though no source of the run loop fires: here the link is paused,
/// so a lost stop would leave the loop asleep for a minute.
#[test]
fn a_job_sent_between_runs_of_the_pacing_loop_is_taken_at_once() {
    let Some(mut d) = paced(PacingSeed::HoldBetweenRuns) else {
        return;
    };
    let shared = d.pacer(SURFACE).unwrap().shared.clone();
    shared.hold.held();
    d.pacer(SURFACE).unwrap().link.resume().unwrap();
    shared.hold.open();
    let begun = Instant::now();
    let update = d
        .next_display_update(SURFACE, Duration::from_secs(2))
        .unwrap();
    assert!(
        update.is_some(),
        "the resume was not taken within {:?}",
        begun.elapsed()
    );
}
