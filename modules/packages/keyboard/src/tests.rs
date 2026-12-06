use super::*;

#[test]
fn keyboard_metrics_coalesce_per_frame_and_destroy_clears_accessories() {
    schema().validate().unwrap();
    let mut kb = KeyboardSession::new(HostClockMode::GraphicalFrame);
    kb.set_accessory_items(vec!["bold".into(), "done".into()]);
    assert_eq!(kb.accessory_items().len(), 2);

    kb.push_metrics(
        10,
        KeyboardMetrics {
            visible: true,
            height_px: 120,
            duration_ms: 250,
            curve: KeyboardCurve::IosKeyboardSpring,
            focused_field_id: Some("composer".into()),
        },
    );
    kb.push_metrics(
        12,
        KeyboardMetrics {
            visible: true,
            height_px: 312,
            duration_ms: 250,
            curve: KeyboardCurve::IosKeyboardSpring,
            focused_field_id: Some("composer".into()),
        },
    );
    let m = kb.drain_on_frame().unwrap();
    assert_eq!(m.height_px, 312);
    assert!(kb.drain_on_frame().is_none());

    kb.destroy();
    assert!(kb.accessory_items().is_empty());
}

#[test]
fn seeded_post_destroy_ignores_metrics_and_accessories() {
    let mut kb = KeyboardSession::new(HostClockMode::GraphicalFrame);
    kb.destroy();
    assert!(!kb.set_accessory_items(vec!["done".into()]));
    assert!(!kb.push_metrics(
        1,
        KeyboardMetrics {
            visible: true,
            height_px: 300,
            duration_ms: 200,
            curve: KeyboardCurve::Linear,
            focused_field_id: None,
        }
    ));
}

#[test]
fn native_keyboard_host_matches_l1_trace_parity_and_isolates_sessions() {
    use crate::native::KeyboardNativeHost;
    use exact_module_door::lease::HostCoordinatorRegistry;
    use exact_module_door::{
        Binding, CallOrigin, DoorError, ModuleDoor, PermissionState, SessionGrants,
    };
    use exact_module_doubles::{compare_door_traces, L0Interpreter, L1SessionHost};
    use std::collections::{BTreeMap, BTreeSet};

    let l0 = L0Interpreter::new(schema());
    assert!(l0.evaluate_operation("dismiss").is_ok());

    let make_door = |session_id: u64, target: Target, binding: Binding| {
        let mut door = ModuleDoor::new(
            session_id,
            1,
            target,
            vec![schema()],
            SessionGrants::default(),
            false,
        )
        .unwrap();
        door.bind_package(
            PACKAGE_ID,
            "default",
            binding,
            BTreeSet::from(["core".into()]),
            true,
            PermissionState::Granted,
        )
        .unwrap();
        door
    };

    // Canonical scenario under Binding::Double (L1SessionHost).
    let mut coords_d = HostCoordinatorRegistry::default();
    let mut door_d = make_door(1, Target::Ios, Binding::Double);
    let mut l1 = L1SessionHost::new(PACKAGE_ID, "default", Binding::Double, KeyboardReducer);
    l1.call(
        &mut door_d,
        &mut coords_d,
        "dismiss",
        BTreeMap::new(),
        1,
        CallOrigin::App,
        false,
        true,
        None,
    )
    .unwrap();
    door_d.destroy(&mut coords_d);

    // Canonical scenario under Binding::Real (KeyboardNativeHost).
    let mut coords_r = HostCoordinatorRegistry::default();
    let mut door_r = make_door(2, Target::Ios, Binding::Real);
    let mut native = KeyboardNativeHost::new_real(HostClockMode::GraphicalFrame);
    native
        .run_canonical_scenario(&mut door_r, &mut coords_r)
        .unwrap();
    assert!(native.is_destroyed());
    assert_eq!(native.emitted_metrics().len(), 2);
    assert_eq!(native.emitted_metrics()[0]["heightPx"], 312);
    assert_eq!(native.emitted_metrics()[1]["visible"], false);

    compare_door_traces(door_d.trace(), door_r.trace()).unwrap();

    // Two concurrent sessions stay strictly isolated.
    let mut coords_a = HostCoordinatorRegistry::default();
    let mut coords_b = HostCoordinatorRegistry::default();
    let mut door_a = make_door(10, Target::Ios, Binding::Real);
    let mut door_b = make_door(11, Target::Android, Binding::Real);
    let mut host_a = KeyboardNativeHost::new_real(HostClockMode::GraphicalFrame);
    let mut host_b = KeyboardNativeHost::new_real(HostClockMode::GraphicalFrame);

    host_a.observe_metrics(
        5,
        KeyboardMetrics {
            visible: true,
            height_px: 280,
            duration_ms: 200,
            curve: KeyboardCurve::IosKeyboardSpring,
            focused_field_id: None,
        },
    );
    host_b.observe_metrics(
        5,
        KeyboardMetrics {
            visible: true,
            height_px: 340,
            duration_ms: 150,
            curve: KeyboardCurve::AndroidImeDecelerate,
            focused_field_id: None,
        },
    );
    assert_eq!(host_a.on_display_frame().unwrap()["heightPx"], 280);
    assert_eq!(host_b.on_display_frame().unwrap()["heightPx"], 340);

    host_a.destroy(&mut door_a, &mut coords_a);
    assert!(matches!(
        host_a.dismiss(&mut door_a, &mut coords_a, 1, true),
        Err(DoorError::SessionDestroyed { session_id: 10 })
    ));
    assert!(host_b.dismiss(&mut door_b, &mut coords_b, 1, true).is_ok());
    host_b.destroy(&mut door_b, &mut coords_b);
}

#[test]
fn seeded_keyboard_refuses_desktop_targets_and_background_dismiss() {
    use crate::native::KeyboardNativeHost;
    use exact_module_door::lease::HostCoordinatorRegistry;
    use exact_module_door::{Binding, DoorError, ModuleDoor, PermissionState, SessionGrants};
    use std::collections::BTreeSet;

    for desktop in [Target::Macos, Target::Tvos, Target::Linux, Target::Windows] {
        let mut door = ModuleDoor::new(
            30,
            1,
            desktop,
            vec![schema()],
            SessionGrants::default(),
            false,
        )
        .unwrap();
        assert!(matches!(
            door.bind_package(
                PACKAGE_ID,
                "default",
                Binding::Real,
                BTreeSet::from(["core".into()]),
                true,
                PermissionState::Granted,
            ),
            Err(DoorError::ProviderFallbackRefused { .. })
        ));
    }

    let mut coords = HostCoordinatorRegistry::default();
    let mut door = ModuleDoor::new(
        31,
        1,
        Target::Ios,
        vec![schema()],
        SessionGrants::default(),
        false,
    )
    .unwrap();
    door.bind_package(
        PACKAGE_ID,
        "default",
        Binding::Real,
        BTreeSet::from(["core".into()]),
        true,
        PermissionState::Granted,
    )
    .unwrap();
    let mut host = KeyboardNativeHost::new_real(HostClockMode::GraphicalFrame);
    assert!(matches!(
        host.dismiss(&mut door, &mut coords, 1, false),
        Err(DoorError::ForegroundRequired { .. })
    ));
}

fn metrics_at(height_px: u32) -> KeyboardMetrics {
    KeyboardMetrics {
        visible: height_px > 0,
        height_px,
        duration_ms: 250,
        curve: KeyboardCurve::IosKeyboardSpring,
        focused_field_id: None,
    }
}

fn real_door(session_id: u64) -> exact_module_door::ModuleDoor {
    use exact_module_door::{Binding, ModuleDoor, PermissionState, SessionGrants};
    let mut door = ModuleDoor::new(
        session_id,
        1,
        Target::Ios,
        vec![schema()],
        SessionGrants::default(),
        false,
    )
    .unwrap();
    door.bind_package(
        PACKAGE_ID,
        "default",
        Binding::Real,
        std::collections::BTreeSet::from(["core".into()]),
        true,
        PermissionState::Granted,
    )
    .unwrap();
    door
}

#[test]
fn dismiss_declares_no_resources_so_the_door_acquires_it_and_releases_it() {
    use crate::native::{HostReply, KeyboardNativeHost};
    use exact_module_door::lease::HostCoordinatorRegistry;

    let mut coords = HostCoordinatorRegistry::default();
    let mut door = real_door(40);
    let mut host = KeyboardNativeHost::new_real(HostClockMode::GraphicalFrame);
    for _ in 0..3 {
        assert_eq!(
            host.dismiss(&mut door, &mut coords, 1, true).unwrap(),
            HostReply::Done(serde_json::Value::Null)
        );
    }
    assert_eq!(door.pending_call_count(), 0);
    host.destroy(&mut door, &mut coords);
}

#[test]
fn l1_metrics_stimulus_emits_the_items_the_real_host_emits_per_frame() {
    use crate::native::KeyboardNativeHost;
    use exact_module_door::lease::HostCoordinatorRegistry;
    use exact_module_door::{Binding, ModuleDoor, PermissionState, SessionGrants};
    use exact_module_doubles::{L1SessionHost, ReducerInput};
    use std::collections::BTreeSet;

    let mut native = KeyboardNativeHost::new_real(HostClockMode::GraphicalFrame);
    for (t, h) in [(1, 120), (2, 312), (40, 0)] {
        native.observe_metrics(t, metrics_at(h));
        if t != 1 {
            native.on_display_frame();
        }
    }
    assert_eq!(native.emitted_metrics().len(), 2);

    let mut coords = HostCoordinatorRegistry::default();
    let mut door = ModuleDoor::new(
        41,
        1,
        Target::Ios,
        vec![schema()],
        SessionGrants::default(),
        false,
    )
    .unwrap();
    door.bind_package(
        PACKAGE_ID,
        "default",
        Binding::Double,
        BTreeSet::from(["core".into()]),
        true,
        PermissionState::Granted,
    )
    .unwrap();
    let mut l1 = L1SessionHost::new(PACKAGE_ID, "default", Binding::Double, KeyboardReducer);
    for item in native.emitted_metrics() {
        l1.apply_input(
            &mut door,
            &mut coords,
            ReducerInput::Stimulus {
                kind: "keyboard-metrics".into(),
                payload: item.clone(),
            },
        )
        .unwrap();
    }
    assert_eq!(
        l1.emitted_stream_items["metrics"],
        native.emitted_metrics().to_vec()
    );
}

/// A metrics edge that keeps every observation and hands out one per frame: the
/// excess-work implementation the cost law refuses.
struct UncoalescedEdge {
    queue: std::collections::VecDeque<KeyboardMetrics>,
    accessories: Vec<String>,
    destroyed: bool,
}

impl crate::native::KeyboardEdge for UncoalescedEdge {
    fn dismiss_keyboard(&mut self, _now_ms: u64) -> Result<(), String> {
        Ok(())
    }
    fn push_metrics(&mut self, _now_ms: u64, metrics: KeyboardMetrics) -> bool {
        self.queue.push_back(metrics);
        true
    }
    fn drain_on_frame(&mut self) -> Option<KeyboardMetrics> {
        self.queue.pop_front()
    }
    fn set_accessory_items(&mut self, items: Vec<String>) -> bool {
        self.accessories = items;
        true
    }
    fn accessory_items(&self) -> &[String] {
        &self.accessories
    }
    fn destroy(&mut self) {
        self.destroyed = true;
    }
    fn is_destroyed(&self) -> bool {
        self.destroyed
    }
}

struct LawReading {
    pushes: u64,
    frames: u64,
    emissions: usize,
    idle_emissions: usize,
    elapsed: std::time::Duration,
}

/// `per_frame` observations in each of `frames` frames, then `frames` frames with none.
fn law_reading<E: crate::native::KeyboardEdge>(edge: E, per_frame: u64, frames: u64) -> LawReading {
    use crate::native::KeyboardNativeHost;
    let mut host = KeyboardNativeHost::new(edge);
    let started = std::time::Instant::now();
    for f in 0..frames {
        for p in 0..per_frame {
            host.observe_metrics(f * 16 + p, metrics_at(100 + ((f + p) % 200) as u32));
        }
        host.on_display_frame();
    }
    let emissions = host.emitted_metrics().len();
    for _ in 0..frames {
        host.on_display_frame();
    }
    LawReading {
        pushes: per_frame * frames,
        frames,
        emissions,
        idle_emissions: host.emitted_metrics().len() - emissions,
        elapsed: started.elapsed(),
    }
}

/// Cost law of the metrics stream: P observations over F frames are P constant-time
/// writes of one pending slot; the stream emits exactly one item per frame that had an
/// observation and none in frames without one, so retained state never outlives a frame.
fn check_metrics_law<E: crate::native::KeyboardEdge>(make: impl Fn() -> E) -> Result<(), String> {
    for (per_frame, frames) in [(4, 8), (32, 64)] {
        let r = law_reading(make(), per_frame, frames);
        println!(
            "keyboard metrics law: pushes={} frames={} emissions={} idle={} elapsed={:?}",
            r.pushes, r.frames, r.emissions, r.idle_emissions, r.elapsed
        );
        if r.emissions as u64 != r.frames || r.idle_emissions != 0 {
            return Err(format!(
                "{} pushes over {} frames emitted {} items and {} in idle frames",
                r.pushes, r.frames, r.emissions, r.idle_emissions
            ));
        }
    }
    Ok(())
}

#[test]
fn metrics_stream_cost_law_holds_at_two_sizes_eight_times_apart() {
    check_metrics_law(|| crate::native::RealKeyboardEdge::new(HostClockMode::GraphicalFrame))
        .unwrap();
}

#[test]
fn seeded_uncoalesced_metrics_edge_breaks_the_cost_law() {
    let err = check_metrics_law(|| UncoalescedEdge {
        queue: Default::default(),
        accessories: vec![],
        destroyed: false,
    })
    .unwrap_err();
    assert!(err.contains("in idle frames"), "{err}");
}
