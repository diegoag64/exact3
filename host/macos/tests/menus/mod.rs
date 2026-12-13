use super::{exercise_window, workspace_root};

#[test]
#[ignore = "builds a macOS app and checks the live AppKit menu bar offscreen"]
fn menu_commands_follow_the_key_window() {
    let ws = workspace_root();
    let _home = exercise_window(
        &ws.join("host/macos/tests/menus"),
        &ws.join("target/macos-menu-window"),
        "Commands",
        include_str!("MenuWindow.swift"),
        false,
    );
}

#[test]
fn menu_names_and_sections_keep_the_existing_placement_rules() {
    let source = include_str!("app.contract");
    contract::compile(source).expect("named menu with sections and a Dock command");
    for invalid in [
        "message",
        "menu()",
        "menu(  )",
        "menu(File)",
        "menu(Broken",
        "menu(Foo)edit",
        "menu(A) menu(B)",
        "file menu(Message)",
        "status menu(Message)",
        "separator",
        "separator none",
        "separator dock",
        "file separator separator",
        "dock dock menu(Message)",
    ] {
        let bad = source.replace("separator menu(Message)", invalid);
        assert!(contract::compile(&bad).is_err(), "admitted {invalid}");
    }
}

#[test]
fn a_title_selects_tooltips_independently_of_menus() {
    use exact_macos::{
        build::{emit_links, select_for_plan},
        MacosAppConfig,
    };

    for (attr, help) in [(r#" title="Save this note""#, true), ("", false)] {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    text \"Save\"{attr}\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("title"), true);
        assert!(!selected.menus);
        let (_, links) = emit_links(&selected);
        assert_eq!(links.contains("SceneTable.advisorytitle"), help);
        assert!(!links.contains("ExactSceneMenuCommand"));
    }
}

#[test]
fn links_select_window_support_only_when_the_target_can_open_a_window() {
    use exact_macos::{build::select_for_plan, MacosAppConfig};
    let app = include_str!("links/app.contract");
    let config = MacosAppConfig::defaults_for("Links");
    let plain = app
        .replace(r#" window="reuse""#, "")
        .replace(r#" target="_blank""#, "");
    let local = "/preferences";
    for (href, target, windows) in [
        (local, "", false),
        (local, r#" target="_self""#, false),
        (local, r#" target="_blank""#, true),
        (
            local,
            r#" target=(top(nav).name == "home" ? "_blank" : "_self")"#,
            true,
        ),
        (local, r#" window="new""#, true),
        (local, r#" window="reuse""#, true),
        (local, r#" window="auto""#, true),
        ("https://example.org/", r#" target="_blank""#, false),
    ] {
        let source = plain
            .replacen(r#"href="/preferences""#, &format!(r#"href="{href}""#), 1)
            .replacen(
                " aria-keyshortcuts",
                &format!("{target} aria-keyshortcuts"),
                1,
            );
        let plan = contract::compile(&source).unwrap();
        assert!(plan.route_windows.is_empty());
        let selected = select_for_plan(&plan, &config, true);
        assert_eq!(selected.multi_window, windows, "{href} {target:?}");
    }
}

#[test]
#[ignore = "exercises link activation and target reuse in offscreen AppKit windows"]
fn settings_link_opens_and_reuses_its_own_window() {
    let ws = workspace_root();
    let _home = exercise_window(
        &ws.join("host/macos/tests/menus/links"),
        &ws.join("target/macos-link-window"),
        "Links",
        include_str!("links/LinkWindow.swift"),
        false,
    );
}
