const _: &str = include_str!("../ratchets/viewport_presence.toml");
const _: &str = include_str!("../ratchets/viewport_style.toml");
const _: &str = include_str!("../ratchets/viewport_data.toml");
const _: &str = include_str!("../ratchets/viewport_helper.toml");
#[allow(dead_code)]
#[path = "support/records.rs"]
mod recorded;
use std::path::{Path, PathBuf};
fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/viewport")
}
fn publish(
    name: &str,
    source: &str,
    fragment: bool,
    development: bool,
) -> (tempfile::TempDir, exact_op::Envelope) {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::copy(fixture().join("app.json"), app.join("app.json")).unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    let result = exact_static_web::build(&exact_static_web::Build {
        app,
        out: temp.path().join(name),
        development,
        fragment: fragment.then(|| "mount".into()),
    });
    (temp, result)
}
#[test]
fn viewport_unprovided_fields_and_embedded_mounts_are_refused() {
    let declarations = include_str!("fixtures/viewport/unprovided.contract");
    for field in exact_runner::viewport::FIELDS
        .iter()
        .filter(|f| !["width", "height"].contains(f))
    {
        let declaration = declarations
            .lines()
            .find(|line| line.trim_start().starts_with(&format!("{field}:")))
            .map(str::to_owned)
            .unwrap_or(format!("  {field}: number"));
        let source = format!("shape Segment\n  x: number\n  y: number\n  width: number\n  height: number\nshape Window\n{declaration}\ncomponent App\n  resource viewport = exactViewport() as shape Window\n  view\n    text (viewport.{field} == viewport.{field} ? \"Probe\" : \"Missing\")\n");
        for development in [false, true] {
            let (_, result) = publish("refusal", &source, false, development);
            assert_ne!(result.exit_code, 0, "viewport.{field} must refuse");
            assert!(
                result.findings.iter().any(|finding| finding
                    .message
                    .contains(&format!("viewport.{field}"))
                    && finding.range.is_some()),
                "viewport refusal needs its declaration range"
            );
            let diagnostic = format!("{:?}", result.findings);
            assert!(
                diagnostic.contains(&format!("viewport.{field} is not provided on the web yet")),
                "{diagnostic}"
            );
            assert!(
                diagnostic.contains("width and height"),
                "remedy: {diagnostic}"
            );
        }
    }
    for field in ["width", "height"] {
        let source = format!("shape Window\n  {field}: number\ncomponent App\n  resource viewport = exactViewport() as shape Window\n  view\n    text `${{viewport.{field}}}`\n");
        let (_, result) = publish("embedded", &source, true, false);
        assert_ne!(result.exit_code, 0);
        assert!(result
            .findings
            .iter()
            .any(|finding| finding.range.is_some()));
        let diagnostic = format!("{:?}", result.findings);
        assert!(
            diagnostic.contains("an embedded mount does not measure itself yet"),
            "{diagnostic}"
        );
        assert!(diagnostic.contains("standalone document"), "{diagnostic}");
    }
}

fn compressed(bytes: &[u8]) -> usize {
    use std::io::Write;
    let mut output = Vec::new();
    {
        let mut writer = brotli::CompressorWriter::new(&mut output, 4096, 11, 22);
        writer.write_all(bytes).unwrap();
    }
    output.len()
}
#[test]
fn viewport_bytes_and_seeded_growth() {
    let limits: toml::Value = recorded::ratchets();
    let mut failures = vec![];
    for name in ["presence", "style", "data"] {
        let source = std::fs::read_to_string(fixture().join(format!("{name}.contract"))).unwrap();
        let (temp, result) = publish(name, &source, false, false);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let html = std::fs::read(temp.path().join(name).join("index.html")).unwrap();
        let row = &limits[format!("viewport_{name}")];
        let raw = row["raw"].as_integer().unwrap() as usize;
        let brotli = row["brotli"].as_integer().unwrap() as usize;
        let refuses = |bytes: &[u8]| bytes.len() > raw || compressed(bytes) > brotli;
        println!(
            "VIEWPORT_BYTES {name}: raw={} brotli={}",
            html.len(),
            compressed(&html)
        );
        if refuses(&html) {
            failures.push(format!("{name}: measured bytes exceed their row"));
        }
        let mut seed = html.clone();
        seed.resize(raw + 1, b' ');
        assert!(refuses(&seed));
        if name == "data" {
            let width = "shape Window\n  width: number\ncomponent App\n  resource viewport = exactViewport() as shape Window\n  view\n    text `${viewport.width}`\n";
            let (width_temp, width_result) = publish("width", width, false, false);
            assert_eq!(width_result.exit_code, 0);
            let width_html = std::fs::read(width_temp.path().join("width/index.html")).unwrap();
            let text = std::str::from_utf8(&width_html).unwrap();
            let start = text.find("let platformFrame=").unwrap();
            let marker = "r.addEventListener('exact-retire',platformRetire);";
            let end = text.find(marker).unwrap() + marker.len();
            let helper = &text.as_bytes()[start..end];
            println!(
                "VIEWPORT_HELPER raw={} brotli={}",
                helper.len(),
                compressed(helper)
            );
            let helper_row = &limits["viewport_helper"];
            if helper.len() > helper_row["raw"].as_integer().unwrap() as usize {
                failures.push("viewport helper raw bytes".into());
            }
            if compressed(helper) > helper_row["brotli"].as_integer().unwrap() as usize {
                failures.push("viewport helper Brotli bytes".into());
            }
            assert!(!text.contains("viewportSamples"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("; "));
}

#[test]
fn viewport_publication() {
    for name in [
        "presence",
        "style",
        "data",
        "gated",
        "refused",
        "references",
        "paged",
    ] {
        let source = std::fs::read_to_string(fixture().join(format!("{name}.contract"))).unwrap();
        for development in [false, true] {
            emit(
                &format!("{name}{}", if development { "-dev" } else { "" }),
                &source,
                development,
            );
        }
    }
    let keyed = include_str!("fixtures/viewport/keyed-gate.contract").replace(
        "https://viewport.example",
        &std::env::var("EXACT_VIEWPORT_ORIGIN").unwrap_or("https://viewport.example".into()),
    );
    emit("keyed-gate", &keyed, false);
    emit("keyed-gate-dev", &keyed, true);
    let ratio = "shape Window\n  width: number\ncomponent App\n  resource viewport = exactViewport() as shape Window\n  derive ratio = 100 / viewport.width\n  view\n    text `${ratio}` testId=\"ratio\"\n";
    emit("ratio", ratio, false);
    emit("ratio-dev", ratio, true);
    for size in [8, 64] {
        let source=include_str!("fixtures/viewport/data.contract").replace("      text `${viewport.width},${viewport.height}` testId=\"size\"\n", "")
            .replace("      button press=add", &format!("      text (viewport.width >= 800 ? \"Large\" : \"Small\") testId=\"second\"\n      for i in range({size}) key=i\n        text `${{count}}` testId=\"retained\"\n      button press=add"));
        emit(&format!("work-{size}"), &source, true);
        emit(&format!("work-{size}-release"), &source, false);
        let leaf=source.replace("text `${count}` testId=\"retained\"", "text label testId=\"retained\"").replace("  state count", "  state label = \"Before\"\n  action edit\n    label = \"After\"\n  state count")
            .replace("      button press=add", "      text label testId=\"label\"\n      button press=edit testId=\"edit\"\n        text \"Edit\"\n      button press=add");
        emit(&format!("leaf-{size}"), &leaf, false);
        emit(&format!("leaf-{size}-dev"), &leaf, true);
        let refused=include_str!("fixtures/viewport/refused.contract").replace("      button press=fix", &format!("      for i in range({size}) key=i\n        text \"Stable\" testId=\"retained\"\n      button press=fix"));
        emit(&format!("refused-list-{size}"), &refused, true);
        emit(&format!("refused-list-{size}-release"), &refused, false);
    }
}
fn emit(name: &str, source: &str, development: bool) {
    for two in [false, true] {
        let source = format!(
            "routes nav\n  home \"/\" render=build\n{}{source}",
            if two {
                "  away \"/away\" render=build\n"
            } else {
                ""
            }
        );
        let (temp, result) = publish("site", &source, false, development);
        assert_eq!(
            result.exit_code, 0,
            "{name} two={two}: {:?}",
            result.findings
        );
        if let Some(out) = std::env::var_os("EXACT_VIEWPORT_OUTPUT") {
            std::fs::create_dir_all(&out).unwrap();
            std::fs::write(
                Path::new(&out).join(format!("{name}{}.html", if two { "-two" } else { "" })),
                std::fs::read(temp.path().join("site/index.html")).unwrap(),
            )
            .unwrap();
        }
    }
}

#[test]
fn viewport_without_reads_has_no_helper_or_listener() {
    let plain = "component App\n  view\n    text \"Hello\"\n";
    let unused = "shape Window\n  width: number\ncomponent App\n  resource viewport = exactViewport() as shape Window\n  view\n    text \"Hello\"\n";
    for roots in [1, 2] {
        let routes = format!(
            "routes nav\n  home \"/\" render=build\n{}",
            if roots == 2 {
                "  away \"/away\" render=build\n"
            } else {
                ""
            }
        );
        let (plain_temp, plain_result) =
            publish("plain", &format!("{routes}{plain}"), false, false);
        let (unused_temp, unused_result) =
            publish("unused", &format!("{routes}{unused}"), false, false);
        assert_eq!(plain_result.exit_code, 0);
        assert_eq!(unused_result.exit_code, 0);
        let expected = std::fs::read(plain_temp.path().join("plain/index.html")).unwrap();
        let actual = std::fs::read(unused_temp.path().join("unused/index.html")).unwrap();
        assert_eq!(
            actual, expected,
            "an unread viewport costs no publication bytes"
        );
    }
}
