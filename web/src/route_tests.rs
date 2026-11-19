#[cfg(test)]
const _: &str = include_str!("../ratchets/browser_commands.toml");
#[cfg(test)]
const _: &str = include_str!("../ratchets/routed_link_input.toml");
#[cfg(test)]
const _: &str = include_str!("../ratchets/navigate_input.toml");
#[cfg(test)]
const _: &str = include_str!("../ratchets/navigate_attachment.toml");
#[cfg(test)]
const _: &str = include_str!("../ratchets/routed_href.toml");
#[cfg(test)]
const _: &str = include_str!("../ratchets/routed_link_ink.toml");
#[cfg(test)]
const _: &str = include_str!("../ratchets/fragment_href.toml");
use super::*;
use std::process::Command;

#[test]
fn routed_publication_selects_path_binding_and_focus_landing() {
    let app = r#"component App
  state count = 0
  action next
    count = count + 1
  view
    column
      button press=next
        text `${count}`
"#;
    for development in [false, true] {
        for (routes, path_bound, inherits) in [
            ("", false, false),
            ("    item \"/items/:id\"\n", true, false),
            (
                "    item \"/items/:id\"\n      detail \"/items/:id/detail\"\n",
                true,
                true,
            ),
        ] {
            let source = format!("routes nav\n  home \"/\"\n{routes}{app}");
            let (_temp, mut request) = super::regressions_tests::fixture(&source);
            request.development = development;
            let result = build(&request);
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
            let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
            for (helper, selected) in [
                ("function routeParams(", path_bound),
                ("const urlEncode=", path_bound),
                ("function routeAncestor(", inherits),
                ("function routeArrive(", true),
                ("replace cannot change the root route", development),
            ] {
                assert_eq!(html.contains(helper), selected, "{routes:?} {helper}");
            }
        }
    }
}
#[test]
#[ignore = "Chrome process startup is qualified hourly"]
fn route_shell_builds_one_document_per_pattern() {
    let source="routes nav\n  home \"/\" render=build\n    item \"/items/:id\"\n  notfound render=build\ncomponent App\n  view\n    column\n      text top(nav).url role=\"heading\" aria-level=3 testId=\"url\"\n      text searchParam(top(nav), \"q\") testId=\"query\"\n      text fragment(top(nav)) testId=\"fragment\"\n      if fragment(top(nav)) == \"heading\"\n        text \"Fragment heading\" role=\"heading\" aria-level=4 testId=\"conditional-heading\"\n      if top(nav).name == \"notfound\"\n        text \"Missing\" testId=\"missing\"\n";
    let (_temp, mut request) = super::regressions_tests::fixture(source);
    request.development = false;
    let manifest = request.app.join("app.json");
    let original = std::fs::read(&manifest).unwrap();
    let mut exact_host: serde_json::Value = serde_json::from_slice(&original).unwrap();
    exact_host["web_host"] = json!("exact-path");
    std::fs::write(&manifest, serde_json::to_vec(&exact_host).unwrap()).unwrap();
    let refused = build(&request);
    assert_eq!(refused.exit_code, 1);
    assert!(refused.findings[0]
        .message
        .contains("Route /items/:id needs a pattern-capable host"));
    assert!(!request.out.exists());
    std::fs::write(&manifest, &original).unwrap();
    let result = build(&request);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    println!("URL shell bytes: {}", result.result["files"]);
    assert!(request.out.join("routes/1.html").exists());
    let table = std::fs::read_to_string(request.out.join("routes.json")).unwrap();
    assert!(table.contains("/items/:id"));
    let compare = |site: &std::path::Path| {
        Command::new("bun")
            .args([
                "test",
                "web/tests/routes/browser.test.mjs",
                "--test-name-pattern",
                "routes shell",
            ])
            .env("EXACT_ROUTES_SHELL", site)
            .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".."))
            .output()
            .unwrap()
    };
    let control = compare(&request.out);
    let diagnostic = |result: &std::process::Output| {
        format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        )
    };
    assert!(control.status.success(), "{}", diagnostic(&control));
    println!("{}", diagnostic(&control));
    for (seed, from, to) in [
        (
            "form-query",
            "urlDecode(pair.slice(equal+1))",
            "urlDecode(pair.slice(equal+1).replaceAll('+','%20'))",
        ),
        (
            "stale-fragment",
            "nav[5]=location.hash.slice(1);patch(r,view());",
            "patch(r,view());",
        ),
        ("heading-element", "tag:'h4'", "tag:'div'"),
    ] {
        let mutant = request.out.with_file_name(seed);
        let mut prepared = prepare(&request).unwrap();
        let mut changed = false;
        for (name, bytes) in &mut prepared.files {
            if name.ends_with(".html") {
                let original = String::from_utf8(bytes.clone()).unwrap();
                let seeded = original.replace(from, to);
                changed |= seeded != original;
                *bytes = seeded.into_bytes();
            }
        }
        assert!(changed);
        output::publish(&mutant, prepared.files).unwrap();
        let result = compare(&mutant);
        assert!(
            !result.status.success(),
            "{seed} must fail the same Chrome comparison"
        );
        assert!(
            diagnostic(&result).contains("AssertionError"),
            "{}",
            diagnostic(&result)
        );
        println!("emitted URL seed refused by Chrome: {seed}");
    }
}
