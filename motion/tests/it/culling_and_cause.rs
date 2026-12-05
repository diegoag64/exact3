use crate::keyframed;
use exact_motion::{
    Change, Engine, EngineLinks, LayoutCause, Property, SpringConfig, TimingFunction, Transition,
    TransitionProperty, Transitions, Value,
};
use std::fs;
use std::path::Path;

const NODE: u64 = 1;

fn layout_change(node: u64, x: f64, y: f64, w: f64, h: f64) -> Change {
    Change {
        node,
        property: Property::Layout,
        value: Value {
            x,
            y,
            z: w,
            w: h,
            oklab: false,
        },
        velocity: None,
    }
}

fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-6,
        "expected {expected}, got {actual}"
    );
}

fn walk_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).expect("read motion/src") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            walk_rs_files(&path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

#[test]
fn seeded_no_thread_local_still_and_engine_isolation() {
    let mut files = Vec::new();
    walk_rs_files(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src").as_path(),
        &mut files,
    );
    assert!(!files.is_empty());
    for path in files {
        let text = fs::read_to_string(&path).expect("read source");
        assert!(
            !text.contains("thread_local!"),
            "{} must not declare thread_local! (P12)",
            path.display()
        );
        assert!(
            !text.contains("static mut "),
            "{} must not declare static mut (P12)",
            path.display()
        );
    }

    // Two engines interleaved on the same thread: stillness on A must never leak into B.
    let mut a = Engine::new();
    let mut b = Engine::new();
    let linear = Transitions::parse("1s linear").unwrap();
    a.set_layout_transition(NODE, &linear).unwrap();
    b.set_layout_transition(NODE, &linear).unwrap();
    a.observe(layout_change(NODE, 0.0, 100.0, 50.0, 50.0))
        .unwrap();
    b.observe(layout_change(NODE, 0.0, 100.0, 50.0, 50.0))
        .unwrap();

    a.set_still(true);
    assert!(a.is_still());
    assert!(!b.is_still());
    a.observe(layout_change(NODE, 0.0, 0.0, 50.0, 50.0))
        .unwrap();
    b.observe(layout_change(NODE, 0.0, 0.0, 50.0, 50.0))
        .unwrap();

    assert!(a.quiescent(), "still engine A snapped immediately");
    assert!(
        !b.quiescent(),
        "engine B must still animate despite A being still"
    );
    b.advance(0.25).unwrap();
    close(b.sampled_value(NODE, Property::Layout).unwrap().y, 75.0);
}

#[test]
fn seeded_environment_layout_shifts_easing_and_spring_without_losing_velocity() {
    // 1. Easing curve: idle Environment snaps without starting a transition; running
    //    Application layout transition shifts by environment delta while preserving offset.
    let mut engine = Engine::new();
    engine
        .set_layout_transition(NODE, &Transitions::parse("1s linear").unwrap())
        .unwrap();
    engine
        .observe_with_cause(
            layout_change(NODE, 0.0, 100.0, 80.0, 40.0),
            LayoutCause::Environment,
        )
        .unwrap();
    let _ = engine.frame();
    // Idle environment resize snaps immediately without animating.
    engine
        .observe_with_cause(
            layout_change(NODE, 0.0, 120.0, 90.0, 40.0),
            LayoutCause::Environment,
        )
        .unwrap();
    assert!(engine.quiescent());
    close(
        engine.sampled_value(NODE, Property::Layout).unwrap().y,
        120.0,
    );
    // Equal-target environment change is a zero-work no-op.
    let _ = engine.frame();
    engine
        .observe_with_cause(
            layout_change(NODE, 0.0, 120.0, 90.0, 40.0),
            LayoutCause::Environment,
        )
        .unwrap();
    assert!(engine.frame().is_empty());

    // Start Application transition y: 120 -> 20 over 1s.
    engine
        .observe_with_cause(
            layout_change(NODE, 0.0, 20.0, 90.0, 40.0),
            LayoutCause::Application,
        )
        .unwrap();
    engine.advance(0.25).unwrap();
    close(
        engine.sampled_value(NODE, Property::Layout).unwrap().y,
        95.0,
    );

    // Environment shift (+200 on y: target 20 -> 220). Residual offset (+75) must stay intact:
    // presented immediately jumps to 295, and finishes smoothly at 220 at t=1.0.
    engine
        .observe_with_cause(
            layout_change(NODE, 0.0, 220.0, 90.0, 40.0),
            LayoutCause::Environment,
        )
        .unwrap();
    assert!(!engine.quiescent());
    close(
        engine.sampled_value(NODE, Property::Layout).unwrap().y,
        295.0,
    );
    engine.advance(0.5).unwrap();
    close(
        engine.sampled_value(NODE, Property::Layout).unwrap().y,
        270.0,
    );
    engine.advance(1.0).unwrap();
    close(
        engine.sampled_value(NODE, Property::Layout).unwrap().y,
        220.0,
    );
    assert!(engine.quiescent());

    // 2. Spring curve: shifting endpoints preserves exact displacement & spring velocity.
    let mut spring_e = Engine::new();
    let mut ref_e = Engine::new();
    let spring = Transitions(vec![Transition::new(
        TransitionProperty::All,
        0.0,
        TimingFunction::Spring(SpringConfig {
            stiffness: 180.0,
            damping: 18.0,
            mass: 1.0,
        }),
    )]);
    spring_e.set_layout_transition(NODE, &spring).unwrap();
    ref_e.set_layout_transition(NODE, &spring).unwrap();
    spring_e
        .observe(layout_change(NODE, 0.0, 100.0, 50.0, 50.0))
        .unwrap();
    ref_e
        .observe(layout_change(NODE, 0.0, 300.0, 50.0, 50.0))
        .unwrap();
    spring_e
        .observe(layout_change(NODE, 0.0, 0.0, 50.0, 50.0))
        .unwrap();
    ref_e
        .observe(layout_change(NODE, 0.0, 200.0, 50.0, 50.0))
        .unwrap();
    spring_e.advance(0.1).unwrap();
    ref_e.advance(0.1).unwrap();
    spring_e
        .observe_with_cause(
            layout_change(NODE, 0.0, 200.0, 50.0, 50.0),
            LayoutCause::Environment,
        )
        .unwrap();
    // Both must match bit-for-bit across subsequent samples!
    for t in [0.1, 0.2, 0.4, 0.8] {
        spring_e.advance(t).unwrap();
        ref_e.advance(t).unwrap();
        close(
            spring_e.sampled_value(NODE, Property::Layout).unwrap().y,
            ref_e.sampled_value(NODE, Property::Layout).unwrap().y,
        );
    }

    // 3. Scrub stillness takes precedence over Environment shift.
    let mut still_e = Engine::new();
    still_e
        .set_layout_transition(NODE, &Transitions::parse("1s linear").unwrap())
        .unwrap();
    still_e
        .observe(layout_change(NODE, 0.0, 100.0, 50.0, 50.0))
        .unwrap();
    still_e
        .observe(layout_change(NODE, 0.0, 0.0, 50.0, 50.0))
        .unwrap();
    still_e.advance(0.25).unwrap();
    still_e.set_still(true);
    still_e
        .observe_with_cause(
            layout_change(NODE, 0.0, 200.0, 50.0, 50.0),
            LayoutCause::Environment,
        )
        .unwrap();
    assert!(still_e.quiescent());
    close(
        still_e.sampled_value(NODE, Property::Layout).unwrap().y,
        200.0,
    );

    // 4. Non-finite shifted endpoint snaps safely to target instead of storing inf.
    let mut ovf_e = Engine::new();
    ovf_e
        .set_layout_transition(NODE, &Transitions::parse("1s linear").unwrap())
        .unwrap();
    ovf_e
        .observe(layout_change(NODE, 0.0, f64::MAX * 0.75, 50.0, 50.0))
        .unwrap();
    ovf_e
        .observe(layout_change(NODE, 0.0, 0.0, 50.0, 50.0))
        .unwrap();
    ovf_e.advance(0.25).unwrap();
    ovf_e
        .observe_with_cause(
            layout_change(NODE, 0.0, f64::MAX * 0.75, 50.0, 50.0),
            LayoutCause::Environment,
        )
        .unwrap();
    assert!(ovf_e.quiescent());
    assert!(ovf_e
        .sampled_value(NODE, Property::Layout)
        .unwrap()
        .y
        .is_finite());
}

#[test]
fn seeded_culled_infinite_animation_zero_wake_mixed_finite_and_takeover() {
    let spin_css = "spin 1s linear infinite @keyframes spin { from { translate: 0px 0px; } to { translate: 100px 0px; } }";
    let spin = keyframed(spin_css).unwrap();

    // 1. Culled infinite animation yields next_change == None, quiescent == true, spatial == false,
    //    zero frame() writes across advance, and resumes bit-identically with unculled reference.
    let mut culled = Engine::new();
    let mut reference = Engine::new();
    culled.set_animations(NODE, &spin).unwrap();
    reference.set_animations(NODE, &spin).unwrap();
    let _ = culled.frame();
    let _ = reference.frame();
    assert!(!culled.quiescent());
    assert!(culled.spatial());

    culled.set_visible(NODE, false);
    assert!(!culled.is_visible(NODE));
    assert_eq!(culled.next_change(), None);
    assert!(culled.quiescent());
    assert!(!culled.spatial());

    for t in [0.25, 0.5, 1.25] {
        culled.advance(t).unwrap();
        reference.advance(t).unwrap();
        assert!(
            culled.frame().is_empty(),
            "culled infinite must emit zero presentations at t={t}"
        );
        assert_eq!(culled.next_change(), None);
    }

    culled.set_visible(NODE, true);
    assert!(culled.is_visible(NODE));
    assert_eq!(culled.next_change(), Some(1.25));
    assert!(!culled.quiescent());
    assert!(culled.spatial());
    let resumed = culled.frame();
    assert_eq!(resumed.len(), 1);
    let ref_val = reference.sampled_value(NODE, Property::Translate).unwrap();
    assert_eq!(resumed[0].value.x.to_bits(), ref_val.x.to_bits());
    // Calling set_visible(NODE, true) when already visible is a no-op.
    culled.set_visible(NODE, true);
    assert!(culled.frame().is_empty());

    // 2. Mixed finite + infinite on one culled node: finite completes, then node goes quiescent.
    let mixed_css = "fade 200ms linear 1 forwards, spin 1s linear infinite \
        @keyframes fade { from { opacity: 0; } to { opacity: 1; } } \
        @keyframes spin { from { translate: 0px 0px; } to { translate: 100px 0px; } }";
    let mixed = keyframed(mixed_css).unwrap();
    let mut mix_e = Engine::new();
    mix_e.set_visible(NODE, false);
    mix_e.set_animations(NODE, &mixed).unwrap();
    let _ = mix_e.frame();
    assert!(
        !mix_e.quiescent(),
        "finite animation must remain active while culled"
    );
    assert!(
        !mix_e.spatial(),
        "culled infinite translate must not keep 120Hz spatial flag"
    );
    mix_e.advance(0.1).unwrap();
    let f1 = mix_e.frame();
    assert_eq!(f1.len(), 1);
    assert_eq!(f1[0].property, Property::Opacity);
    mix_e.advance(0.3).unwrap();
    let f2 = mix_e.frame();
    assert_eq!(f2.len(), 1);
    assert_eq!(f2[0].property, Property::Opacity);
    close(f2[0].value.x, 1.0);
    assert!(
        mix_e.quiescent(),
        "once finite finishes, culled node must retire from animating"
    );
    assert_eq!(mix_e.next_change(), None);

    // 3. start_on_frame + agent clock takeover does not freeze a culled pending infinite animation.
    let mut pending_e = Engine::new();
    pending_e.set_start_on_frame(true, 0.0).unwrap();
    pending_e.set_visible(NODE, false);
    pending_e.set_animations(NODE, &spin).unwrap();
    assert_eq!(pending_e.next_change(), None);
    pending_e.set_start_on_frame(false, 1.0).unwrap();
    pending_e.advance(1.25).unwrap();
    pending_e.set_visible(NODE, true);
    let after_takeover = pending_e.frame();
    assert_eq!(after_takeover.len(), 1);
    close(after_takeover[0].value.x, 25.0);

    // 4. EngineLinks::SETTLE stays curve-free with observe_with_cause & set_visible (P9).
    let mut settle = Engine::linked(&EngineLinks::SETTLE);
    settle.set_visible(NODE, false);
    settle
        .observe_with_cause(
            layout_change(NODE, 0.0, 50.0, 20.0, 20.0),
            LayoutCause::Environment,
        )
        .unwrap();
    assert!(settle.quiescent());
    close(settle.value(NODE, Property::Layout).unwrap().y, 50.0);
}
