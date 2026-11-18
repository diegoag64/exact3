#![cfg(exact_native)]
#[path = "navigation/presented_stack.rs"]
mod presented_stack;

use exact_scene::*;
fn tables(attrs: &str) -> Result<Tables, String> {
    let source = format!(
        r#"routes nav
  home "/"
component App
  view
    main navigationKey="1" navigationBack="back"
      column navigationKey="1" {attrs}
        text "Child"
"#
    );
    let plan = contract::compile(&source).map_err(|e| format!("{e:?}"))?;
    let r = exact_runner::Runner::boot(
        plan,
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    walk(r.kernel(), &Facts::default())
}
#[test]
fn navigation_records_destinations_and_refuses_ambiguous_platform_intent() {
    let Href { node: _, external: _, destination_offset: _, destination_count: _ } =
        Href::default();
    let Chrome {
        node: _,
        bar: _,
        mode: _,
        large: _,
        scroll: _,
        header: _,
        title_offset: _,
        title_count: _,
    } = Chrome::default();
    let ViewportFit { node: _, cover: _ } = ViewportFit::default();
    let Covered { node: _, whole: _ } = Covered::default();
    let t = tables("href=\"/detail\" viewport-fit=\"cover\" navigationBar=\"none\"").unwrap();
    assert_eq!(t.sides.hrefs.values().next().unwrap().1, "/detail");
    assert_eq!(t.sides.viewports.values().next().unwrap().0.cover, 1);
    assert!(t.sides.chrome.values().any(|(r, _)| r.mode == 1));
    for (attrs, name) in [
        ("href=\"relative\"", "href"),
        ("navigationScroll=\"absent\"", "navigationScroll"),
        ("navigationBar=\"unknown\"", "navigationBar"),
        ("viewport-fit=\"unknown\"", "viewport-fit"),
    ] {
        assert!(tables(attrs).unwrap_err().contains(name));
    }
}
