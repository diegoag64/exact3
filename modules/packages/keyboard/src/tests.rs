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
