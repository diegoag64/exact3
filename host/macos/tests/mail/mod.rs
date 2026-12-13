//! Bounded mail workload for the production AppKit presenter (LLP 1252).
mod load;
mod network;
mod store;

use super::*;
use exact_engine_api::Reply;
use exact_plan::Value;

fn fetch(store: &mut store::Store, split: usize, start: usize) -> Vec<Value> {
    let args = Value::list(vec![
        Value::Number(split as f64),
        Value::Number(start as f64),
    ]);
    let Reply::Called(Ok(bytes)) = store.call("mailWindow", &args.to_bytes()) else {
        panic!("mail window call failed")
    };
    let Value::List(rows) = Value::from_bytes(&bytes).unwrap() else {
        panic!()
    };
    rows.to_vec()
}

fn valid_page(rows: &[Value], first: usize) -> bool {
    rows.len() == 200
        && rows.iter().enumerate().all(|(i, row)| {
            let Value::Record(fields) = row else {
                return false;
            };
            fields.first() == Some(&Value::Number((first + i) as f64))
        })
}

#[test]
fn seeded_missing_reordered_and_stale_thread_windows_are_rejected() {
    let mut store = store::Store::open(PathBuf::new()).unwrap();
    let inbox = fetch(&mut store, 0, 0);
    assert!(valid_page(&inbox, 0));
    assert!(!valid_page(&inbox[..199], 0));
    let mut other = fetch(&mut store, 1, 49_800);
    assert!(valid_page(&other, 99_800));
    assert!(!valid_page(&other, 0));
    other.swap(0, 1);
    assert!(!valid_page(&other, 99_800));
}

#[test]
fn ibex_returns_the_same_bounded_pages_as_the_store() {
    if exact_js_ts_build::Tools::resolve().is_err() {
        return;
    }
    let app = workspace_root().join("host/macos/tests/mail");
    let (plan, _) = exact_macos::build::compile_app_plan(&app).unwrap();
    let dir = tempfile::tempdir().unwrap();
    fs::copy(app.join("ibex.ts"), dir.path().join("app.ts")).unwrap();
    let config = exact_macos::MacosAppConfig::defaults_for("MailBench");
    let bytes = exact_macos::calls::compile(&plan, dir.path(), &config, false, true)
        .unwrap()
        .unwrap();
    let mut ibex =
        exact_js_ibex::IbexAppCarrier::from_bytes(&plan.encode(), bytes, Default::default())
            .unwrap();
    let mut store = store::Store::open(PathBuf::new()).unwrap();
    for (split, offset) in [(0, 0), (1, 49_800), (1, 0), (0, 49_800), (0, 0)] {
        let args = Value::list(vec![
            Value::Number(split as f64),
            Value::Number(offset as f64),
        ]);
        let (page, _) = ibex.invoke_bytes("mailWindow", &args.to_bytes()).unwrap();
        let expected = Value::list(fetch(&mut store, split, offset));
        assert!(
            Value::from_bytes(&page).unwrap() == expected,
            "stale or malformed page at {split}/{offset}"
        );
    }
}

#[test]
#[ignore = "builds and exercises an optimized AppKit mailbox on macOS"]
fn bounded_mail_on_appkit() {
    exercise_mail(false);
}

#[test]
#[ignore = "builds the same mailbox with an Ibex TypeScript provider"]
fn ibex_mail_on_appkit() {
    exercise_mail(true);
}

#[test]
#[ignore = "checks native text dimensions and face selection on macOS"]
fn list_fonts_on_appkit() {
    exercise_list_fonts(true);
}

#[test]
#[ignore = "checks native font layout with the worker disabled"]
fn list_fonts_on_main() {
    exercise_list_fonts(false);
}

fn exercise_list_fonts(worker: bool) {
    let ws = workspace_root();
    let app = tempfile::tempdir().unwrap();
    let dir = app.path();
    fs::create_dir_all(dir.join("assets/fonts")).unwrap();
    fs::copy(
        ws.join("layout/corpus/data/flow-square.ttf"),
        dir.join("assets/fonts/square.ttf"),
    )
    .unwrap();
    fs::write(
        dir.join("app.contract"),
        r#"font "Tiles" = "assets/fonts/square.ttf"
component App
  state rows = range(80)
  view
    column width="100%" height="100%"
      list virtualized=true width="100%" height=200 testId="rows"
        for i in rows key=`r${i}`
          row width="100%" height=40 gap=8
            text "iiiii" font-family="Tiles" font-size=18 testId=`square-${i}`
            text "iiiii" font-family="Missing Face, Georgia, serif" font-size=18 font-weight=700 font-style="italic" testId=`serif-${i}`
            text "iiiii" font-family="Menlo" font-size=18 testId=`mono-${i}`
            text "iiiii" font-family="Missing Face, ui-monospace" font-size=18 testId=`fixed-${i}`
            text "Reminder" font-family="ui-rounded" font-size=18 font-weight=425 testId=`round-${i}`
            text "Incoming mail" font-family="ui-serif" font-size=21 font-weight=500 font-style="italic" testId=`book-${i}`
            text "1111111" font-family="Missing Face, system-ui" font-size=18 font-variant-numeric="tabular-nums" testId=`digits-${i}`
            text "ii0" font-family="Tiles, Menlo" font-size=18 testId=`fallback-${i}`
"#,
    ).unwrap();
    fs::write(
        dir.join("app.json"),
        serde_json::json!({
            "app":{"name":"ListFonts","id":"org.example.listfonts"},
            "host":{"macos":{"workerEngine":worker}}
        })
        .to_string(),
    )
    .unwrap();
    let out = if worker {
        "target/macos-list-fonts"
    } else {
        "target/macos-list-fonts-direct"
    };
    let fixture = include_str!("FontsWindow.swift");
    let _home = exercise_window(
        dir,
        &ws.join(out),
        "ListFonts",
        &format!("private let expectsWorker = {worker}\n{fixture}"),
        false,
    );
}

#[test]
#[ignore = "exercises scroll callbacks and pagination on the AppKit worker"]
fn scroll_actions_on_appkit() {
    exercise_scroll_actions(true);
}

#[test]
#[ignore = "checks the same callbacks with the worker disabled"]
fn scroll_actions_on_main() {
    exercise_scroll_actions(false);
}

fn exercise_scroll_actions(worker: bool) {
    let app = tempfile::tempdir().unwrap();
    let dir = app.path();
    fs::write(
        dir.join("app.contract"),
        r#"component App
  state count = 80
  state starts = 0
  state moves = 0
  state position = "-"
  state page = "-"
  action started
    starts = starts + 1
  action more(batch: number)
    count = count + batch
  action moved(label: string, x: number, y: number, e: ScrollEvent)
    moves = moves + 1
    position = `${label}:${x}:${y}:${e.firstVisibleKey ?? "-"}:${e.firstVisibleOffset}`
  action paged(x: number, y: number, e: ScrollEvent)
    page = `${x}:${y}:${e.scrollLeft}:${e.scrollWidth}:${e.clientWidth}`
  view
    column width="100%" height="100%"
      text `${starts}:${count}:${moves}:${position}` testId="status"
      list virtualized=true listStyle="none" width=320 height=200 estimated-item-height=40 testId="rows" reach-margin="0px" reachstart=started reachend=more(10) scroll=moved("row")
        for i in range(count) key=`r${i}`
          row width="100%" height=40
            text `Row ${i}` testId=`item-${i}`
      text page testId="page"
      scroll width=240 height=60 overflow-x="auto" overflow-y="hidden" scroll=paged testId="strip"
        row width=720 height=40 flex-shrink=0
          text "Pages"
"#,
    ).unwrap();
    fs::write(
        dir.join("app.json"),
        serde_json::json!({
            "app":{"name":"ScrollActions","id":"org.example.scrollactions"},
            "host":{"macos":{"workerEngine":worker}}
        })
        .to_string(),
    )
    .unwrap();
    let out = if worker {
        "target/macos-scroll-actions"
    } else {
        "target/macos-scroll-actions-direct"
    };
    let fixture = include_str!("ScrollWindow.swift");
    let _home = exercise_window(
        dir,
        &workspace_root().join(out),
        "ScrollActions",
        &format!("private let expectsWorker = {worker}\n{fixture}"),
        false,
    );
}

#[test]
#[ignore = "exercises AppKit route changes, Back and toolbar insets on the worker"]
fn list_navigation_on_appkit() {
    exercise_list_navigation(true);
}

#[test]
#[ignore = "checks list navigation with the worker disabled"]
fn list_navigation_on_main() {
    exercise_list_navigation(false);
}

#[test]
#[ignore = "exercises AppKit list windows and sibling wakeups on the worker"]
fn list_windows_on_appkit() {
    exercise_list_fixture(
        true,
        "Windows",
        include_str!("windows.contract"),
        include_str!("WindowsWindow.swift"),
    );
}

#[test]
#[ignore = "checks list windows with the worker disabled"]
fn list_windows_on_main() {
    exercise_list_fixture(
        false,
        "Windows",
        include_str!("windows.contract"),
        include_str!("WindowsWindow.swift"),
    );
}

fn exercise_list_navigation(worker: bool) {
    exercise_list_fixture(
        worker,
        "Navigation",
        include_str!("navigation.contract"),
        include_str!("NavigationWindow.swift"),
    );
}

#[test]
#[ignore = "plays and retires bundled video in a worker list"]
fn list_video_on_appkit() {
    exercise_list_video(true);
}

#[test]
#[ignore = "plays and retires bundled video with the worker disabled"]
fn list_video_on_main() {
    exercise_list_video(false);
}

fn exercise_list_video(worker: bool) {
    exercise_list_fixture(
        worker,
        "Video",
        include_str!("video.contract"),
        include_str!("VideoWindow.swift"),
    );
}

fn exercise_list_fixture(worker: bool, case: &str, contract: &str, fixture: &str) {
    let name = format!("List{case}");
    let app = tempfile::tempdir().unwrap();
    let dir = app.path();
    fs::write(dir.join("app.contract"), contract).unwrap();
    if case == "Video" {
        fs::create_dir(dir.join("assets")).unwrap();
        fs::write(dir.join("assets/clip.mp4"), include_bytes!("clip.mp4")).unwrap();
    }
    fs::write(
        dir.join("app.json"),
        serde_json::json!({
            "app":{"name":name,"id":format!("org.example.{}",name.to_lowercase())},
            "host":{"macos":{"workerEngine":worker}}
        })
        .to_string(),
    )
    .unwrap();
    let suffix = if worker { "" } else { "-direct" };
    let out = format!("target/macos-{}{suffix}", case.to_lowercase());
    let _home = exercise_window(
        dir,
        &workspace_root().join(out),
        &name,
        &format!("private let expectsWorker = {worker}\n{fixture}"),
        false,
    );
}

fn exercise_mail(ibex: bool) {
    let ws = workspace_root();
    let out = std::env::var_os("EXACT_MAIL_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| ws.join("target/macos-mail"));
    let app = ws.join("host/macos/tests/mail");
    let out = if ibex { out.join("ibex") } else { out };
    let copy = out.join("worker-mail");
    let requested = std::env::var("EXACT_APPLE_WORKER").ok().map(|v| v == "1");
    let worker = requested.unwrap_or(true);
    let app = if requested.is_some() || ibex {
        fs::create_dir_all(&copy).unwrap();
        fs::copy(app.join("app.contract"), copy.join("app.contract")).unwrap();
        fs::create_dir_all(copy.join("assets")).unwrap();
        fs::copy(
            app.join("assets/sender.png"),
            copy.join("assets/sender.png"),
        )
        .unwrap();
        if ibex {
            fs::copy(app.join("ibex.ts"), copy.join("app.ts")).unwrap();
        } else {
            fs::copy(app.join("store.rs"), copy.join("store.rs")).unwrap();
        }
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(app.join("app.json")).unwrap()).unwrap();
        if let Some(enabled) = requested {
            manifest["host"]["macos"]["workerEngine"] = enabled.into();
        }
        manifest["host"]["macos"]["store"] = (!ibex).into();
        fs::write(copy.join("app.json"), manifest.to_string()).unwrap();
        copy
    } else {
        app
    };
    let mode = std::env::var("EXACT_MAIL_VISIBLE").unwrap_or_default();
    if matches!(mode.as_str(), "live" | "physical" | "stage" | "replay") {
        return live_mail(&app, &out, &mode, worker);
    }
    let visible = mode == "1";
    let home = exercise_window(
        &app,
        &out,
        "MailBench",
        include_str!("MailWindow.swift"),
        visible,
    );
    let bytes = fs::read(home.path().join("report.json")).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    fs::write(
        out.join(if visible {
            "desktop.json"
        } else {
            "offscreen.json"
        }),
        &bytes,
    )
    .unwrap();
    eprintln!("{}", String::from_utf8_lossy(&bytes));
    assert_eq!(report["worker"], worker);
    assert_eq!(report["sweep_gaps"], 0);
    assert_eq!(report["covers_viewport"], true);
    assert_eq!(report["missed_moves"], 0);
    assert_eq!(report["key_loop_rebuilds"], 0);
    assert_eq!(report["tracking_areas"], 1);
    assert_eq!(report["tab_rows_ms"].as_array().unwrap().len(), 50);
    let actions = &report["actions"];
    if worker {
        // Most one-row advances stay inside the already mounted band.
        let follow = actions["follow_posted"]["n"].as_u64().unwrap_or(0);
        let quiet = actions["follow_quiet"]["n"].as_u64().unwrap_or(0);
        assert!(follow < quiet, "{follow} follow reports, {quiet} quiet");
        let scroll = report["scroll_posted"].as_u64().unwrap();
        assert!((1..120).contains(&scroll), "{scroll} reports for 240 steps");
    }
    assert_eq!(actions["f13"]["work"]["published"], 0);
    for (action, count) in [
        ("repeat_j_30ms", 40),
        ("repeat_j_60hz", 120),
        ("tab_rows", 50),
        ("escape", 96),
    ] {
        assert_eq!(actions[action]["n"], count, "{action}");
        assert_eq!(actions[action]["work"]["published"], count, "{action}");
        assert_eq!(actions[action]["work"]["created"], 0, "{action}");
    }
}

// The opt-in replay and trackpad tests use a foreground NSWindow.
pub(super) fn live_entry(source: String) -> String {
    let activate = "win.makeKeyAndOrderFront(nil)\n      NSApp.activate(ignoringOtherApps: true)";
    let policy = "headless ? .accessory : .regular";
    assert!(source.contains(activate) && source.contains(policy));
    source
        .replace(
            "  private var window: ExactWindow?",
            "  var mailLive: MailLive?\n  private var window: ExactWindow?",
        )
        .replace(
            policy,
            r#"headless || !(CommandLine.arguments.contains("--trackpad") || CommandLine.arguments.contains("--replay")) ? .accessory : .regular"#,
        )
        .replace(
            activate,
            r#"if CommandLine.arguments.contains("--trackpad") || CommandLine.arguments.contains("--replay") {
        win.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
      } else { win.orderFront(nil) }
      mailLive = MailLive(win, view)
      mailLive!.start()"#,
        )
}

fn live_mail(app: &Path, out: &Path, mode: &str, worker: bool) {
    let home = build_window_fixture(app, out, "MailBench", include_str!("MailLive.swift"), true);
    let bundle = home.path().join("MailBench.app");
    assert!(Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&bundle)
        .status()
        .unwrap()
        .success());
    if mode == "stage" {
        eprintln!("Staged MailBench.app in {}", home.keep().display());
        return;
    }
    let physical = mode == "physical";
    let arg = match mode {
        "physical" => Some("--trackpad"),
        "replay" => Some("--replay"),
        _ => None,
    };
    run_window(&home, "MailBench", arg);
    let bytes = fs::read(home.path().join("report.json")).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    fs::write(out.join("live.json"), &bytes).unwrap();
    eprintln!("{}", String::from_utf8_lossy(&bytes));
    assert_eq!(report["worker"], worker);
    assert_eq!(report["repeat"]["dispatch"]["n"], 64);
    assert_eq!(report["repeat"]["to_next_target"]["n"], 64);
    if mode == "replay" {
        assert_eq!(report["sweep"]["dispatch"]["n"], 400);
        assert!(report["peak_offset"].as_f64().unwrap() > 6_000.);
        assert_eq!(report["occluded_frames"], 0);
        assert_eq!(report["settled"], true);
    }
    if physical {
        assert!(report["drag"]["dispatch"]["n"].as_u64().unwrap() > 0);
        assert!(report["clip"]["to_commit"]["n"].as_u64().unwrap() > 0);
        assert_eq!(
            report["clip"]["to_commit"]["n"],
            report["clip"]["to_next_target"]["n"]
        );
        assert_eq!(report["valid_scroll"], true);
        assert_eq!(report["settled"], true);
    }
    assert_eq!(report["missed_moves"], 0);
    assert_eq!(report["uncovered_frames"], 0);
}

#[test]
fn multiple_email_links_only_the_address_editor() {
    let config = exact_macos::MacosAppConfig::defaults_for("Addresses");
    for (attrs, tokens) in [
        (r#"type="email" multiple"#, true),
        (r#"type="EMAIL" multiple=true"#, true),
        (r#"type="email""#, false),
        (r#"type="email" multiple=false"#, false),
        (r#"type="text""#, false),
    ] {
        let src = format!("component App:\n  state to = \"\"\n  view:\n    input {attrs} bind=to aria-label=\"To\"\n");
        let plan = contract::compile(&src).unwrap();
        let selected = exact_macos::select::select_for_plan(&plan, &config, true);
        let (_, links) = exact_macos::links::emit_links(&selected);
        assert_eq!(links.contains("SceneRecipientField"), tokens, "{attrs}");
    }
    let file = contract::compile(
        "component App:\n  view:\n    input type=\"file\" multiple aria-label=\"Attachments\"\n",
    )
    .unwrap();
    let selected = exact_macos::select::select_for_plan(&file, &config, true);
    assert!(!selected.recipient_fields);
    for attrs in [
        r#"type="text" multiple"#,
        r#"type="password" multiple=true"#,
        r#"type="email" accept="image/*""#,
        r#"type="email" capture="user""#,
    ] {
        let src = format!("component App:\n  view:\n    input {attrs} aria-label=\"To\"\n");
        assert!(contract::compile(&src).is_err(), "{attrs}");
    }
}
