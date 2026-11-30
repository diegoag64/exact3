use super::*;

#[test]
fn ancestor_accent_color_across_tint_role_invalidates_canvas_draw_records() {
    let source = r##"component App
  state tint = "#a92d21"
  action recolor
    tint = "#0055ff"
  view
    column accent-color=tint
      button press=recolor testId="recolor"
        text "Recolor"
      column accent-color="AccentColor"
        canvas surface=rectangle(2) color="AccentColor" width=20 height=10
      canvas surface=rectangle(2) accent-color="AccentColor" color="AccentColor" width=20 height=10
"##;
    let mut engine = engine_source(source, DrawSession::new(7).advance());
    first(&mut engine, &mut Snapshot::default());
    let initial = engine.take_draws().unwrap();
    assert_eq!(initial.len(), 2);
    #[cfg(debug_assertions)]
    let before = engine.draw_counts();

    press(&mut engine, "recolor", Verdict::Accepted);
    let updated = engine.take_draws().unwrap();
    #[cfg(debug_assertions)]
    assert_eq!(
        engine.draw_counts()[2] - before[2],
        2,
        "both canvases must be re-evaluated when ancestor accent-color changes across a tint role"
    );
    #[cfg(target_os = "ios")]
    {
        assert_eq!(updated.len(), 2);
        assert!(updated
            .iter()
            .all(|draw| draw.environment.current_color == Some([0x00, 0x55, 0xff, 0xff])));
    }
    #[cfg(not(target_os = "ios"))]
    let _ = updated;
}
