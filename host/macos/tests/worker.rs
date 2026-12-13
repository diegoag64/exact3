use exact_macos::{
    build::{compile_app_plan, emit_links, select_for_plan},
    MacosAppConfig,
};
use std::path::Path;

#[test]
fn worker_mail_links_have_one_owner_and_no_direct_session_borrows() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mail");
    let (plan, _) = compile_app_plan(&app).unwrap();
    let opt = MacosAppConfig::load(&app).unwrap();
    let direct = MacosAppConfig::parse_json(
        r#"{"host":{"macos":{"store":true,"workerEngine":false}}}"#,
        "Mail",
    )
    .unwrap();
    let selected = select_for_plan(&plan, &opt, true);
    assert!(selected.hrefs && selected.worker_engine);
    assert!(!selected.router && !selected.multi_window);
    assert!(selected.form_controls);
    assert!(selected.context_menus && selected.dialogs);
    let (_, swift) = emit_links(&selected);
    for kind in [
        "SceneSelectView",
        "SceneCheckboxView",
        "SceneSwitchView",
        "SceneRangeView",
    ] {
        assert!(swift.contains(kind));
    }
    for hook in [
        "exact_worker_create_styled_ctx_inputs",
        "exact_worker_mac_calls_pump",
        "exact_worker_identifiers",
        "exact_worker_native",
        "exact_worker_submit",
        "exact_worker_scrolled",
        "exact_worker_acknowledge",
        "exact_worker_image_sizes",
        "exact_worker_take_window_updates",
        "exact_worker_set_presented_dialogs",
        "resolveMenu(update.request)",
        "WorkerSessionHost.attach",
    ] {
        assert!(swift.contains(hook), "missing {hook}");
    }
    assert!(
        !swift.contains("exact_clock_shown_"),
        "mixed worker and direct session pointers"
    );
    assert!(!swift.contains("exact_session_native_decision"));
    assert!(!swift.contains("install_hover_receiver(session)"));
    for other in [
        select_for_plan(&plan, &opt, false),
        select_for_plan(&plan, &direct, true),
    ] {
        let (_, swift) = emit_links(&other);
        assert!(!swift.contains("exact_worker_"));
        assert!(swift.contains("image_sizes"));
        assert!(swift.contains("acknowledge_host_commands"));
        assert!(swift.contains("install_hover_receiver(session)"));
    }
    let mut script = opt.clone();
    script.store = false;
    let scripted = select_for_plan(&plan, &script, true);
    assert!(scripted.archive_plan.ibex_carrier && scripted.worker_engine);
    let (header, links) = emit_links(&scripted);
    assert!(links.contains("macDeliveryIbc"));
    assert!(links.contains("exact_worker_image_sizes"));
    assert!(!header.contains("exact_clock_shown_image_sizes"));
    assert!(links.contains("exact_worker_mac_calls_pump"));
    assert!(!header.contains("exact_mac_calls_pump("));
    let (_, args) = exact_macos::build::preview_recipe_args(&plan, &script, true).unwrap();
    assert!(args.iter().any(|arg| arg.contains("ibex-carrier")));
    assert!(args.iter().any(|arg| arg.contains("exact_mac_calls")));
    assert!(!args.iter().any(|arg| arg.contains("exact_mac_reader")));
    script.worker_engine = false;
    let fallback = select_for_plan(&plan, &script, true);
    assert!(fallback.archive_plan.ibex_carrier && !fallback.worker_engine);
    let (header, links) = emit_links(&fallback);
    assert!(header.contains("exact_mac_calls_pump(") && !links.contains("exact_worker_"));
    assert!(
        MacosAppConfig::parse_json(r#"{"host":{"macos":{"workerEngine":"yes"}}}"#, "Mail").is_err()
    );
    let hello = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    assert!(!emit_links(&select_for_plan(&hello, &opt, true))
        .1
        .contains("exact_worker_"));
}

#[test]
fn only_virtualized_local_lists_select_the_worker_without_a_store() {
    let source = r#"component App
  state rows = range(80)
  view
    column width="100%" height="100%"
      list virtualized=true width="100%" height=200
        for i in rows key=`r${i}`
          row width="100%" height=40
            text `Row ${i}`
"#;
    let opt = MacosAppConfig::defaults_for("LocalList");
    let plan = contract::compile(source).unwrap();
    let selected = select_for_plan(&plan, &opt, true);
    assert!(selected.worker_engine);
    let (_, links) = emit_links(&selected);
    assert!(links.contains("exact_worker_scrolled"));
    assert!(!links.contains("exact_worker_mac_calls_pump"));
    assert!(!links.contains("exact_worker_take_window_updates"));
    for action in ["reachstart", "reachend", "scroll"] {
        let params = if action == "scroll" {
            "(x: number, y: number)"
        } else {
            ""
        };
        let list = source
            .replace(
                "  view",
                &format!(
                    "  state visits = 0\n  action moved{params}\n    visits = visits + 1\n  view"
                ),
            )
            .replace(
                "list virtualized",
                &format!("list {action}=moved virtualized"),
            );
        let plan = contract::compile(&list).unwrap();
        assert!(select_for_plan(&plan, &opt, true).worker_engine, "{action}");
    }
    let focus = source
        .replace(
            "  view",
            r#"  action edit
    focus("search")
  view"#,
        )
        .replace(
            "      list virtualized",
            r#"      input id="search" aria-label="Search"
      button press=edit
        text "Edit"
      list virtualized"#,
        );
    let plan = contract::compile(&focus).unwrap();
    let edit = select_for_plan(&plan, &opt, true);
    assert!(edit.worker_engine && edit.host_commands && !edit.dialogs);
    let (_, links) = emit_links(&edit);
    assert!(links.contains("exact_worker_take_window_updates"));
    assert!(!links.contains("exact_worker_set_presented_dialogs"));
    assert!(!links.contains("exact_clock_shown_"));
    assert!(!links.contains("exact_worker_image_sizes"));
    let (_, args) = exact_macos::build::preview_recipe_args(&plan, &opt, true).unwrap();
    assert!(!args
        .iter()
        .any(|a| a.contains("exact_mac_calls") || a.contains("ibex-carrier")));
    let illustrated = source.replace(
        "          row width=\"100%\" height=40",
        r#"          row width="100%" height=40
            image "symbol:sf/person.fill" width=24 height=24
            svg width=16 height=16 viewBox="0 0 24 24" fill="none" stroke="blue"
              path d="M12 5v14M5 12h14""#,
    );
    let plan = contract::compile(&illustrated).unwrap();
    let icons = select_for_plan(&plan, &opt, true);
    assert!(icons.worker_engine && icons.vectors && icons.archive_plan.images);
    let (header, swift) = emit_links(&icons);
    assert!(header.contains("exact_worker_image_sizes_try("));
    assert!(!swift.contains("exact_clock_shown_image_sizes"));
    assert!(swift.contains("SceneVectorView"));
    for control in [
        r#"input type="checkbox" aria-label="Pick""#,
        r#"input type="checkbox" switch aria-label="Notify""#,
        r#"input type="range" aria-label="Limit""#,
        "select aria-label=\"Target\"\n              option \"Next\" value=\"next\"",
    ] {
        let source = source.replace("text `Row ${i}`", control);
        let plan = contract::compile(&source).unwrap();
        let selected = select_for_plan(&plan, &opt, true);
        assert!(
            selected.form_controls && selected.worker_engine,
            "{control}"
        );
        let (_, links) = emit_links(&selected);
        assert!(links.contains("exact_worker_native"));
        assert!(!links.contains("exact_session_native_decision"));
    }
    let handler = source
        .replace(
            "  view",
            "  state picked = -1\n  action pick(i: number)\n    picked = i\n  view",
        )
        .replace("row width=", "row contextmenu=pick(i) width=");
    let plan = contract::compile(&handler).unwrap();
    let selected = select_for_plan(&plan, &opt, true);
    assert!(selected.worker_engine && selected.context_menus && !selected.dialogs);
    let (_, links) = emit_links(&selected);
    assert!(links.contains("exact_worker_native"));
    assert!(!links.contains("exact_worker_take_window_updates"));
    assert!(!links.contains("exact_session_native_decision"));
    assert!(!links.contains("NSWorkspace.shared.open("));
    assert!(!links.contains("MacCustomFontRegistry"));
    assert!(!links.contains("MacFontSeed"));
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    std::fs::create_dir(app.join("assets")).unwrap();
    std::fs::write(
        app.join("assets/square.ttf"),
        include_bytes!("../../../layout/corpus/data/flow-square.ttf"),
    )
    .unwrap();
    for (declaration, family) in [
        ("", "ui-rounded"),
        ("", "Menlo"),
        ("", "Missing Face, Georgia, serif"),
        ("font \"Square\" = \"assets/square.ttf\"\n", "Square"),
    ] {
        let window = source.replace(
            "text `Row ${i}`",
            &format!("text `Row ${{i}}` font-family=\"{family}\""),
        );
        std::fs::write(app.join("app.contract"), format!("{declaration}{window}")).unwrap();
        let (plan, _) = compile_app_plan(app).unwrap();
        let selected = select_for_plan(&plan, &opt, true);
        assert!(selected.font_families && selected.worker_engine, "{family}");
        assert_eq!(selected.custom_fonts, family != "ui-rounded");
        let (_, links) = emit_links(&selected);
        assert!(links.contains("resolveWorkerCustomFontHook("));
        assert_eq!(
            links.contains("MacCustomFontRegistry"),
            selected.custom_fonts
        );
        if family == "ui-rounded" {
            for (weight, expected) in [
                ("425", vec![400, 425, 700]),
                ("(i == 0 ? 425 : 500)", vec![]),
            ] {
                let styled = window.replace(
                    "font-family=",
                    &format!("font-weight={weight} font-family="),
                );
                let plan = contract::compile(&styled).unwrap();
                assert_eq!(
                    select_for_plan(&plan, &opt, true).worker_font_weights,
                    expected
                );
            }
        }
        let dev = select_for_plan(&plan, &opt, false);
        assert!(!dev.worker_engine && !emit_links(&dev).1.contains("WorkerCoreTextMeasurer"));
    }
    for href in [
        r#"href="https://example.test/help" target="_blank""#,
        r#"href="mailto:help@example.test""#,
        r#"href=`https://example.test/item/${i}`"#,
    ] {
        let link = source.replace("text `Row ${i}`", &format!("text `Row ${{i}}` {href}"));
        let plan = contract::compile(&link).unwrap();
        let selected = select_for_plan(&plan, &opt, true);
        assert!(
            selected.hrefs && !selected.multi_window && selected.worker_engine,
            "{href}"
        );
        let (_, links) = emit_links(&selected);
        assert!(links.contains("NSWorkspace.shared.open("));
        assert!(!links.contains("exact_clock_shown_"));
    }
    let ordinary = contract::compile(&source.replace("virtualized=true ", "")).unwrap();
    assert!(!select_for_plan(&ordinary, &opt, true).worker_engine);
}

#[test]
fn routed_lists_post_navigation_and_read_only_the_shown_viewport() {
    let plan = contract::compile(include_str!("mail/navigation.contract")).unwrap();
    let mut config = MacosAppConfig::defaults_for("Inbox");
    for worker in [true, false] {
        config.worker_engine = worker;
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.router && selected.nav_chrome && selected.hrefs && selected.viewport);
        assert_eq!(selected.worker_engine, worker);
        let (header, swift) = emit_links(&selected);
        for entry in [
            "back",
            "native",
            "resize_with_insets",
            "scroll_clearance",
            "viewport_cover",
        ] {
            let symbol = format!("exact_worker_{entry}");
            assert_eq!(header.contains(&format!("{symbol}(")), worker, "{entry}");
            assert_eq!(
                swift.contains(&format!("let exact_session_{entry} = {symbol}")),
                worker,
                "{entry}"
            );
        }
        assert!(!swift.contains("exact_worker_update_owner"));
    }
}

#[test]
fn network_list_uses_the_same_owner_for_requests_replies_and_kept_answers() {
    let plan = contract::compile(include_str!("mail/network.contract")).unwrap();
    let mut config = MacosAppConfig::defaults_for("Inbox");
    for worker in [true, false] {
        config.worker_engine = worker;
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.transport);
        assert_eq!(selected.worker_engine, worker);
        let (header, swift) = emit_links(&selected);
        for entry in [
            "poll",
            "release",
            "ticket",
            "url",
            "method",
            "request_body",
            "header_count",
            "header_name",
            "header_value",
            "request_debug",
            "deliver",
            "open_kept",
            "take_kept",
        ] {
            let symbol = format!("exact_worker_carrier_{entry}");
            assert_eq!(header.contains(&format!("{symbol}(")), worker, "{entry}");
            assert_eq!(
                swift.contains(&format!("let exact_carrier_{entry} = {symbol}")),
                worker,
                "{entry}"
            );
        }
        assert!(swift.contains("MacTransportHost()"));
        assert!(swift.contains("persistKept: host.isPrimaryWindow"));
        assert_eq!(swift.contains("WorkerSessionHost.attach"), worker);
        assert_eq!(swift.contains("WorkerSessionHost.detach"), worker);
    }
    config.worker_engine = true;
    assert!(!select_for_plan(&plan, &config, false).worker_engine);
}

#[test]
fn multi_window_lists_share_the_app_but_each_window_owns_its_engine() {
    let plan = contract::compile(include_str!("mail/windows.contract")).unwrap();
    let mut config = MacosAppConfig::defaults_for("Inbox");
    for worker in [true, false] {
        config.worker_engine = worker;
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.multi_window);
        assert_eq!(selected.worker_engine, worker);
        let (header, swift) = emit_links(&selected);
        for entry in [
            "exact_worker_create_mac_window",
            "exact_worker_take_window_intent",
        ] {
            assert_eq!(
                header.contains(entry) && swift.contains(entry),
                worker,
                "{entry}"
            );
        }
        assert_eq!(
            swift.contains("exact_session_create_styled_in_app("),
            !worker
        );
        assert_eq!(swift.contains("exact_session_take_window_intent("), !worker);
    }
}

#[test]
fn video_list_keeps_the_selected_owner_and_uses_snapshot_media() {
    let plan = contract::compile(include_str!("mail/video.contract")).unwrap();
    let mut config = MacosAppConfig::defaults_for("Clips");
    for worker in [true, false] {
        config.worker_engine = worker;
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.video && selected.scroll);
        assert_eq!(selected.worker_engine, worker);
        let (_, swift) = emit_links(&selected);
        assert!(swift.contains("snapshot.row(id, .videomedia)"));
        assert!(swift.contains("exact_snapshot_side_text(snapshot.raw, SceneTable.videomedia"));
        assert_eq!(
            swift.contains("exact_worker_create_styled_ctx_inputs("),
            worker
        );
    }
}
