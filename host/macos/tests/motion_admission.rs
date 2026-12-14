use std::fs;

#[test]
fn macos_refuses_press_feedback_and_keyframes_even_with_opacity_and_box_shadow() {
    let press_src = r#"component App:
  view:
    column opacity=0.9 box-shadow="0 2px 6px rgba(0, 0, 0, 0.12)":
      button -exact-press-opacity=0.72:
        text "Tap"
"#;
    let anim_src = r#"keyframes fadeIn:
  from opacity=0
  to opacity=1

component App:
  view:
    column opacity=0.9 box-shadow="0 2px 6px rgba(0, 0, 0, 0.12)":
      box animation="fadeIn 200ms linear forwards":
        text "Fade"
"#;
    let inert_src = r#"component App:
  view:
    column opacity=0.9 box-shadow="0 2px 6px rgba(0, 0, 0, 0.12)":
      box animation="none":
        button -exact-press-opacity=1:
          text "Inert"
"#;

    let tmp =
        std::env::temp_dir().join(format!("exact-macos-motion-refuse-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let inert_plan = contract::compile(inert_src).unwrap();
    exact_macos::admit::admit_plan(&inert_plan, &tmp, false)
        .expect("static animation=none and -exact-press-opacity=1 must stay admitted on macOS");

    for (slug, src, key, needle) in [
        (
            "press",
            press_src,
            "host.macos.press-feedback",
            "Table::PressFeedback",
        ),
        (
            "anim",
            anim_src,
            "host.macos.keyframe-animations",
            "Table::KeyframeAnim",
        ),
    ] {
        let dir = tmp.join(slug);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("app.contract"), src).unwrap();
        let plan = contract::compile(src).unwrap();
        let refusals = exact_macos::admit::admit_plan(&plan, &dir, false).unwrap_err();
        assert!(
            refusals.iter().any(|r| r.key.as_deref() == Some(key)
                && r.message.contains(needle)
                && r.guidance
                    .as_deref()
                    .is_some_and(|g| g.ends_with("or target iOS") && !g.contains("/ web"))),
            "admit_plan({slug}) must refuse with key {key}, got: {refusals:?}"
        );
        // Admission is portable. Both build commands check the host SDK first.
        if !cfg!(target_os = "macos") {
            continue;
        }
        let build_err = exact_macos::build::build_app(&dir, &Default::default()).unwrap_err();
        assert!(
            build_err.contains(needle) && build_err.contains("fix:"),
            "build_app({slug}) must refuse fail-fast with {needle} + fix, got: {build_err}"
        );
        let dev_err =
            exact_macos::build::build_or_stamp_dev_host(&dir, &tmp.join("cache")).unwrap_err();
        assert!(
            dev_err.contains(needle) && dev_err.contains("fix:"),
            "build_or_stamp_dev_host({slug}) must refuse fail-fast with {needle} + fix, got: {dev_err}"
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}
