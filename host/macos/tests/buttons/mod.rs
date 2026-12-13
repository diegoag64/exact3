use super::*;

#[test]
#[ignore = "builds a wrapping row and hit-tests its buttons in AppKit"]
fn nested_buttons_survive_row_background_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("app.contract"),
        r##"component Buttons:
  state gray = true
  state hit = ""
  action flip:
    gray = !gray
  action clear(over: bool):
    gray = false
  action point(name: string, over: bool):
    hit = over ? name : hit
  view:
    column width=300 height=300 background-color="#ffffff":
      row width=270 height=120 flex-wrap="wrap" background-color=(gray ? "#888888" : "transparent"):
        column width=100 height=100:
          button testId="a" hover=point("A") press=flip width=100 height=100 background-color="#ff0000":
            text "A"
        button testId="b" hover=point("B") press=flip width=100 height=100 background-color="#0000ff":
          text "B"
      button testId="toggle" press=flip:
        text "Toggle"
      button testId="clear" hover=clear:
        text "Clear"
      text `${gray ? "gray" : "clear"}:${hit}`
"##,
    )
    .unwrap();
    let output = workspace_root().join("target/macos-nested-buttons");
    let app = build_app(root, &release_in(output)).unwrap();
    // Scene text survives a detached view. Hover goes through AppKit hit testing.
    for (steps, expected) in [
        ("hover:a", "gray:A"),
        ("press:toggle;hover:b;hover:a", "clear:A"),
        ("press:toggle;press:toggle;hover:a", "gray:A"),
        ("hover:clear;hover:a;hover:b", "clear:B"),
        ("hover:clear;hover:a", "clear:A"),
    ] {
        let probe = run_with_probe_and_script(&app.executable, &root.join("hit.json"), Some(steps));
        let texts = probe_texts(&probe);
        assert!(texts.contains(&expected), "{steps}: {texts:?}");
    }
}

#[test]
#[ignore = "builds a signed AppKit window and renders its native symbol captions"]
fn appkit_symbol_captions_follow_state_and_appearance() {
    caption_window(
        "macos-button-window",
        r#"routes nav:
  map "/"
"#,
        r#"main navigationKey=`${top(nav).id}` navigationBack="back":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` width="100%" padding=24 gap=12:"#,
    );
}

#[test]
#[ignore = "drives a button-owned conditional in a signed AppKit window"]
fn appkit_symbol_captions_without_navigation() {
    caption_window(
        "macos-button-plain",
        "",
        r#"main:
      column width="100%":
        column width="100%" padding=24 gap=12:"#,
    );
}

fn caption_window(output: &str, routes: &str, root: &str) {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Captions","id":"org.example.captions"}}"#,
    )
    .unwrap();
    fs::write(
        app.path().join("app.contract"),
        format!(r#"{routes}component App:
  state open = false
  action toggle:
    open = !open
  view:
    {root}
          button press=toggle testId="badge" aria-label=(open ? "Close" : "Badges") width=64 height=46:
            image (open ? "symbol:close" : "symbol:sf/hexagon.fill") font-size=19 font-weight=500
          button press=toggle testId="trail" width=180 height=48:
            image (open ? "symbol:sf/exact.unavailable" : "symbol:sf/map.fill") font-size=22 font-weight=700 -exact-tint-color="light-dark(#ff0055, #00ff55)"
            text "Trail" font-size=14 font-weight=400
          button press=toggle testId="park" width=180 height=48:
            text "Park" font-size=15
            if !open:
              image "symbol:sf/star.fill" font-size=18
          row gap=12:
            button press=toggle testId="auto":
              image "symbol:sf/map.fill" font-size=18
              text (open ? "Clear trail" : "Trail") font-size=14
            button press=toggle testId="computed":
              image `symbol:sf/${{open ? "" : "map.fill"}}` font-size=18
              text "Trail" font-size=14
            button press=toggle testId="title":
              text "Trail" font-size=14
            button press=toggle testId="narrow" width=55:
              image "symbol:sf/map.fill" font-size=18
              text "Trail" font-size=14
          row:
            button press=toggle testId="unavailable":
              image (open ? "symbol:sf/exact.unavailable" : "symbol:sf/map.fill") font-size=18
              text "Trail" font-size=14
          row:
            button press=toggle testId="large":
              text "Export High-Resolution Archive" font-size=22 font-weight=800
          row:
            button press=toggle testId="largeMissing":
              image "symbol:sf/exact.unavailable" font-size=14
              text "Export High-Resolution Archive" font-size=22 font-weight=800
"#),
    )
    .unwrap();
    let out = workspace_root().join("target").join(output);
    let home = exercise_window(
        app.path(),
        &out,
        "Captions",
        include_str!("ButtonWindow.swift"),
        false,
    );
    for name in ["light.png", "dark.png", "open.png"] {
        fs::copy(home.path().join(name), out.join(name)).unwrap();
    }
}

#[test]
#[ignore = "drives symbol caption sizing through the off-main list window"]
fn appkit_symbol_captions_on_worker() {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"ListFace","id":"org.example.listface"},"host":{"macos":{"workerEngine":true}}}"#,
    )
    .unwrap();
    fs::write(
        app.path().join("app.contract"),
        r#"component App:
  state open = false
  state rows = range(100)
  action toggle:
    open = !open
  view:
    column width="100%":
      list virtualized=true width="100%" height=180 testId="rows":
        for i in rows key=`r${i}`:
          row width="100%" height=40:
            button press=toggle testId=`button-${i}`:
              image "symbol:sf/map.fill" font-size=18
              text (open ? "Clear trail" : "Trail") font-size=14
"#,
    )
    .unwrap();
    let out = workspace_root().join("target/macos-list-button-window");
    let _home = exercise_window(
        app.path(),
        &out,
        "ListFace",
        include_str!("ListButtonWindow.swift"),
        false,
    );
}
