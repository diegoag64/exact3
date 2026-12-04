use exact_apple_world::ffi::{
    exact_world_close, exact_world_frame_count, exact_world_mount, exact_world_pointer,
    exact_world_post_message, exact_world_resize, exact_world_set_suspended,
    exact_world_set_visible, exact_world_take_anchors, exact_world_take_haptics,
    exact_world_take_record,
};
use exact_apple_world::{
    WorldAnchor, WorldHaptic, WorldRenderer, WorldSession, WorldSurface, HAPTIC_IMPACT_HEAVY,
    HAPTIC_IMPACT_LIGHT, HAPTIC_IMPACT_MEDIUM, MAX_PENDING_HAPTICS, MAX_RECORD_BYTES,
};
use exact_game_core::{
    components, data, Data, Game, Identity, Input, Player, PointerPhase, Registration, Sim, World,
};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const TEST_IDENTITY: Identity = Identity {
    logic: 1,
    content: 1,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
struct Counter {
    value: u32,
    taps: u32,
}

components! {
    saved: [Counter],
}

struct CounterWorld;

impl Game for CounterWorld {
    type Args = ();

    fn registration() -> Registration {
        Registration::new().list(list())
    }

    fn setup(world: &mut World, _: &()) {
        world.spawn(Counter::default());
    }

    fn tick(world: &mut World, input: &Input, _: &()) {
        let mut inc = 0u32;
        for ev in input.messages() {
            if ev.topic == "world.cmd" {
                if let Ok(text) = data::decode::<String>(&ev.payload) {
                    if text == "inc" {
                        inc += 1;
                    } else if text == "add10" {
                        inc += 10;
                    }
                }
            }
        }
        let taps = input
            .player(Player(0))
            .pointers()
            .filter(|p| p.phase == PointerPhase::Down)
            .count() as u32;
        world.query::<&mut Counter>().for_each(|mut c| {
            c.value += inc;
            c.taps += taps;
        });
    }
}

struct CounterSurface {
    last: Option<(u32, u32)>,
    oversized: bool,
}

impl WorldSurface for CounterSurface {
    fn command_topic(&self) -> &str {
        "world.cmd"
    }

    fn record(&mut self, sim: &Sim) -> Option<String> {
        if self.oversized {
            return Some(format!("{{\"pad\":\"{}\"}}", "x".repeat(MAX_RECORD_BYTES)));
        }
        let read = sim.world();
        let mut cur = (0u32, 0u32);
        read.query::<&Counter>().for_each(|c| {
            cur = (c.value, c.taps);
        });
        if self.last == Some(cur) {
            return None;
        }
        self.last = Some(cur);
        Some(format!("{{\"value\":{},\"taps\":{}}}", cur.0, cur.1))
    }
}

#[test]
fn world_session_delivers_surface_records_pointers_and_fifo_posts() {
    let wakes = Arc::new(AtomicU32::new(0));
    let wakes_cb = wakes.clone();
    let session = WorldSession::start::<CounterWorld, _>(
        "world",
        (),
        1,
        TEST_IDENTITY,
        CounterSurface {
            last: None,
            oversized: false,
        },
        Arc::new(move || {
            wakes_cb.fetch_add(1, Ordering::SeqCst);
        }),
    )
    .expect("world session boots");

    assert_eq!(session.surface_name(), "world");
    let initial = session
        .take_record()
        .expect("initial boot record published");
    assert_eq!(initial, r#"{"value":0,"taps":0}"#);
    assert!(wakes.load(Ordering::SeqCst) >= 1);

    assert!(session.pointer(PointerPhase::Down, [120.0, 240.0], 10.5));
    assert!(session.pointer(PointerPhase::Up, [120.0, 240.0], 10.6));
    session.post_message("inc").unwrap();
    session.post_message("add10").unwrap();
    assert!(session.step(1));

    let mut latest = None;
    for _ in 0..100 {
        if let Some(rec) = session.take_record() {
            latest = Some(rec);
            if latest.as_deref() == Some(r#"{"value":11,"taps":1}"#) {
                break;
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(latest.as_deref(), Some(r#"{"value":11,"taps":1}"#));

    let too_big = "a".repeat(MAX_RECORD_BYTES + 1);
    assert!(session.post_message(too_big).is_err());

    session.close();
}

#[test]
fn oversized_surface_records_are_never_published() {
    let wakes = Arc::new(AtomicU32::new(0));
    let wakes_cb = wakes.clone();
    let session = WorldSession::start::<CounterWorld, _>(
        "world",
        (),
        1,
        TEST_IDENTITY,
        CounterSurface {
            last: None,
            oversized: true,
        },
        Arc::new(move || {
            wakes_cb.fetch_add(1, Ordering::SeqCst);
        }),
    )
    .expect("world session boots");

    assert_eq!(session.take_record(), None);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    session.close();
}

struct AnchorAndHapticSurface {
    last_taps: u32,
    record_emitted: bool,
    emit_burst: bool,
}

impl WorldSurface for AnchorAndHapticSurface {
    fn command_topic(&self) -> &str {
        "world.cmd"
    }

    fn record(&mut self, _sim: &Sim) -> Option<String> {
        if self.record_emitted {
            return None;
        }
        self.record_emitted = true;
        Some(r#"{"ready":true}"#.into())
    }

    fn anchors(&mut self, sim: &Sim, view_points: [f64; 2]) -> Vec<WorldAnchor> {
        vec![WorldAnchor {
            id: 7,
            screen_x: (view_points[0] as f32) * 0.5 + (sim.tick().0 as f32),
            screen_y: (view_points[1] as f32) * 0.5,
            depth: 3.5,
            visible: true,
        }]
    }

    fn take_haptics(&mut self, sim: &Sim) -> Vec<WorldHaptic> {
        let mut taps = 0u32;
        sim.world().query::<&Counter>().for_each(|c| taps = c.taps);
        if self.emit_burst {
            self.emit_burst = false;
            return (0..(MAX_PENDING_HAPTICS + 10))
                .map(|_| WorldHaptic {
                    kind: HAPTIC_IMPACT_HEAVY,
                    intensity: 1.5,
                    sharpness: -0.2,
                })
                .collect();
        }
        if taps > self.last_taps {
            let delta = taps - self.last_taps;
            self.last_taps = taps;
            return (0..delta)
                .map(|_| WorldHaptic {
                    kind: HAPTIC_IMPACT_MEDIUM,
                    intensity: 0.75,
                    sharpness: 0.6,
                })
                .collect();
        }
        Vec::new()
    }
}

type ResizeLog = Arc<Mutex<Vec<([u32; 2], f32)>>>;

struct RecordingRenderer {
    resizes: ResizeLog,
    renders: Arc<AtomicU32>,
}

impl WorldRenderer for RecordingRenderer {
    fn resize(&mut self, pixels: [u32; 2], scale: f32) {
        self.resizes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((pixels, scale));
    }

    fn render(&mut self, _sim: &Sim) -> bool {
        self.renders.fetch_add(1, Ordering::SeqCst);
        true
    }
}

#[test]
fn anchors_update_with_zero_record_commits_and_haptics_clamp_and_bound() {
    let wakes = Arc::new(AtomicU32::new(0));
    let wakes_cb = wakes.clone();
    let resizes = Arc::new(Mutex::new(Vec::new()));
    let renders = Arc::new(AtomicU32::new(0));
    let session = WorldSession::start_with_renderer::<CounterWorld, _, _>(
        "world",
        (),
        1,
        TEST_IDENTITY,
        AnchorAndHapticSurface {
            last_taps: 0,
            record_emitted: false,
            emit_burst: true,
        },
        RecordingRenderer {
            resizes: resizes.clone(),
            renders: renders.clone(),
        },
        Arc::new(move || {
            wakes_cb.fetch_add(1, Ordering::SeqCst);
        }),
    )
    .expect("world session boots with custom renderer");

    assert_eq!(session.frame_count(), 1);
    assert_eq!(renders.load(Ordering::SeqCst), 1);
    assert_eq!(session.take_record().as_deref(), Some(r#"{"ready":true}"#));

    let burst = session.take_haptics();
    assert_eq!(burst.len(), MAX_PENDING_HAPTICS);
    assert_eq!(burst[0].intensity, 1.0);
    assert_eq!(burst[0].sharpness, 0.0);

    let initial_anchors = session.take_anchors().expect("initial anchors published");
    assert_eq!(initial_anchors.len(), 1);
    let x0 = initial_anchors[0].screen_x;

    assert!(session.resize([800, 1600], 2.0));
    assert!(session.step(1));
    let mut next_anchors = None;
    for _ in 0..100 {
        if let Some(a) = session.take_anchors() {
            next_anchors = Some(a);
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let next_anchors = next_anchors.expect("anchors updated after resize/step");
    assert_ne!(next_anchors[0].screen_x, x0);
    assert_eq!(
        session.take_record(),
        None,
        "anchor motion must produce zero exactSurface JSON commits"
    );
    assert!(session.frame_count() >= 2);
    assert!(!resizes.lock().unwrap().is_empty());

    let before_hidden = session.frame_count();
    assert!(session.set_visible(false));
    assert!(session.pointer(PointerPhase::Down, [40.0, 50.0], 20.0));
    assert!(session.step(1));
    let mut tap_haptics = Vec::new();
    for _ in 0..100 {
        let drained = session.take_haptics();
        if !drained.is_empty() {
            tap_haptics = drained;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(tap_haptics.len(), 1);
    assert_eq!(tap_haptics[0].kind, HAPTIC_IMPACT_MEDIUM);
    assert_eq!(
        session.frame_count(),
        before_hidden,
        "hidden view must not present frames"
    );

    session.close();
}

struct Counters {
    signals: AtomicUsize,
    releases: AtomicUsize,
}

extern "C" fn on_signal(ctx: usize) {
    let c = unsafe { &*(ctx as *const Counters) };
    c.signals.fetch_add(1, Ordering::SeqCst);
}

extern "C" fn on_release(ctx: usize) {
    let c = unsafe { &*(ctx as *const Counters) };
    c.releases.fetch_add(1, Ordering::SeqCst);
}

#[test]
fn c_abi_mount_pointer_post_take_anchors_haptics_and_close_lifecycle() {
    let counters = Box::new(Counters {
        signals: AtomicUsize::new(0),
        releases: AtomicUsize::new(0),
    });
    let ctx = (&*counters as *const Counters) as usize;
    let name = b"world";
    let handle = unsafe {
        exact_world_mount(
            name.as_ptr(),
            name.len(),
            std::ptr::null_mut(),
            1170,
            2532,
            3.0,
            ctx,
            Some(on_signal),
            Some(on_release),
        )
    };
    assert!(!handle.is_null());

    let mut buf = vec![0u8; 4096];
    let n = unsafe { exact_world_take_record(handle, buf.as_mut_ptr(), buf.len()) };
    let initial = std::str::from_utf8(&buf[..n]).unwrap().to_string();
    assert!(initial.contains(r#""presented":true"#), "{initial}");
    assert!(initial.contains(r#""width":1170"#), "{initial}");
    assert!(counters.signals.load(Ordering::SeqCst) >= 1);

    let cmd = b"buy 0";
    unsafe {
        exact_world_pointer(handle, 0, 100.0, 200.0, 12.25);
        exact_world_pointer(handle, 2, 100.0, 200.0, 12.30);
        assert!(exact_world_post_message(handle, cmd.as_ptr(), cmd.len()));
        exact_world_resize(handle, 1290, 2796, 3.0);
        exact_world_set_visible(handle, true);
        exact_world_set_suspended(handle, false);
    }

    let mut updated = String::new();
    for _ in 0..100 {
        let n = unsafe { exact_world_take_record(handle, buf.as_mut_ptr(), buf.len()) };
        if n > 0 {
            updated = std::str::from_utf8(&buf[..n]).unwrap().to_string();
            if updated.contains(r#""taps":1"#) && updated.contains(r#""messages":1"#) {
                break;
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        updated.contains(r#""taps":1"#) && updated.contains(r#""messages":1"#),
        "expected updated record, got: {updated}"
    );

    let mut anchors = [WorldAnchor {
        id: 0,
        screen_x: 0.0,
        screen_y: 0.0,
        depth: 0.0,
        visible: false,
    }; 8];
    let anchor_count =
        unsafe { exact_world_take_anchors(handle, anchors.as_mut_ptr(), anchors.len()) };
    assert_eq!(anchor_count, 1);
    assert_eq!(anchors[0].id, 1);
    assert!(anchors[0].visible);

    let mut haptics = [WorldHaptic {
        kind: 0,
        intensity: 0.0,
        sharpness: 0.0,
    }; 8];
    let haptic_count =
        unsafe { exact_world_take_haptics(handle, haptics.as_mut_ptr(), haptics.len()) };
    assert_eq!(haptic_count, 1);
    assert_eq!(haptics[0].kind, HAPTIC_IMPACT_LIGHT);
    assert!(unsafe { exact_world_frame_count(handle) } >= 2);

    unsafe { exact_world_close(handle) };
    assert_eq!(counters.releases.load(Ordering::SeqCst), 1);
}

#[cfg(target_vendor = "apple")]
#[test]
fn metal_host_renderer_presents_real_frames_resizes_and_detaches_cleanly() {
    let wakes = Arc::new(AtomicU32::new(0));
    let wakes_cb = wakes.clone();
    let session = WorldSession::start_with_renderer_factory::<CounterWorld, _, _, _>(
        "metal-world",
        (),
        1,
        TEST_IDENTITY,
        CounterSurface {
            last: None,
            oversized: false,
        },
        || exact_apple_world::metal::MetalHostRenderer::attach_standalone([64, 64]),
        Arc::new(move || {
            wakes_cb.fetch_add(1, Ordering::SeqCst);
        }),
    )
    .expect("MetalHostRenderer boots on dedicated world frame thread");

    assert!(session.frame_count() >= 1);
    assert!(session.resize([128, 96], 2.0));
    assert!(session.step(2));
    for _ in 0..100 {
        if session.frame_count() >= 2 {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        session.frame_count() >= 2,
        "expected MetalHostRenderer to present after resize + step"
    );

    assert!(session.set_visible(false));
    session.close();
}
