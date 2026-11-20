const _: &str = include_str!("../ratchets/viewport_presence.toml");
const _: &str = include_str!("../ratchets/viewport_style.toml");
const _: &str = include_str!("../ratchets/viewport_data.toml");
const _: &str = include_str!("../ratchets/viewport_helper.toml");
const _: &str = include_str!("../ratchets/viewport_pointer.toml");
const _: &str = include_str!("../ratchets/viewport_pointer_style.toml");
const _: &str = include_str!("../ratchets/viewport_pointer_eight.toml");
const POINTER: &str = include_str!("../../apps/web-fixture/viewport-pointer/app.contract");
const POINTER_STYLE: &str =
    include_str!("../../apps/web-fixture/viewport-pointer/style/app.contract");

fn eight_pointer_reads() -> String {
    POINTER.replace(
        "      text viewport.pointer testId=\"pointer\"\n",
        &"      text viewport.pointer testId=\"pointer\"\n".repeat(8),
    )
}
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
    if name.starts_with("pointer") {
        std::fs::write(
            app.join("app.json"),
            include_str!("../../apps/web-fixture/viewport-pointer/app.json"),
        )
        .unwrap();
    } else {
        std::fs::copy(fixture().join("app.json"), app.join("app.json")).unwrap();
    }
    std::fs::write(app.join("app.contract"), source).unwrap();
    if name.starts_with("snapshot-") {
        std::fs::write(app.join("reply.json"), "\"Ready\"").unwrap();
        std::fs::write(app.join("app.json"), r#"{"name":"Viewport","app":{"id":"dev.exact.viewport","name":"Viewport"},"web":{"url_states":["/"],"snapshots":{"https://viewport.example/value":"reply.json"}}}"#).unwrap();
    }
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
        .filter(|f| !["width", "height", "pointer"].contains(f))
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
                diagnostic.contains("width, height or pointer"),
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
    let pointer_eight = eight_pointer_reads();
    let pointer = [
        ("pointer", POINTER),
        ("pointer_style", POINTER_STYLE),
        ("pointer_eight", pointer_eight.as_str()),
    ];
    let size = ["presence", "style", "data"].map(|name| {
        (
            name,
            std::fs::read_to_string(fixture().join(format!("{name}.contract"))).unwrap(),
        )
    });
    for (name, source) in size
        .iter()
        .map(|(name, source)| (*name, source.as_str()))
        .chain(pointer)
    {
        let (temp, result) = publish(name, source, false, false);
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
        let raw_seed = vec![b' '; raw + 1];
        let mut random = 0x12345678_u32;
        let compressed_seed = (0..raw)
            .map(|_| {
                random ^= random << 13;
                random ^= random >> 17;
                random ^= random << 5;
                b' ' + (random % 95) as u8
            })
            .collect::<Vec<_>>();
        assert!(compressed_seed.len() <= raw && compressed(&compressed_seed) > brotli);
        let acceptance = |check: &dyn Fn(&[u8]) -> bool| {
            !check(&html) && check(&raw_seed) && check(&compressed_seed)
        };
        if !refuses(&html) {
            assert!(
                acceptance(&refuses),
                "both independent growth seeds must refuse"
            );
            assert!(
                !acceptance(&|bytes| bytes.len() > raw),
                "deleting the Brotli leg must fail"
            );
            assert!(
                !acceptance(&|bytes| compressed(bytes) > brotli),
                "deleting the raw leg must fail"
            );
            println!("VIEWPORT_BYTE_SEEDS {name}: raw-only={} Brotli-only={}; deleting either comparison refuses", raw_seed.len(), compressed(&compressed_seed));
        }
        if name == "data" {
            let width = "shape Window\n  width: number\ncomponent App\n  resource viewport = exactViewport() as shape Window\n  view\n    text `${viewport.width}`\n";
            let (width_temp, width_result) = publish("width", width, false, false);
            assert_eq!(width_result.exit_code, 0);
            let width_html = std::fs::read(width_temp.path().join("width/index.html")).unwrap();
            println!(
                "VIEWPORT_WIDTH_DOCUMENT raw={} brotli={}",
                width_html.len(),
                compressed(&width_html)
            );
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
    emit(
        "keyed-removal",
        r#"shape Window
  width: number
component App
  resource viewport = exactViewport() as shape Window
  state shown = true
  action hide
    shown = false
  view
    column
      text `${viewport.width}` testId="measured"
      button press=hide testId="hide"
        text "Hide"
      for id in (shown ? ["a"] : []) key=id
        text id testId="removable"
"#,
        false,
    );
    let ratio = "shape Window\n  width: number\ncomponent App\n  resource viewport = exactViewport() as shape Window\n  derive ratio = 100 / viewport.width\n  view\n    text `${ratio}` testId=\"ratio\"\n";
    emit("ratio", ratio, false);
    emit("ratio-dev", ratio, true);
    let header = "shape Window\n  width: number\n  height: number\ncomponent App\n  resource viewport = exactViewport() as shape Window\n";
    let cases = [
        ("paint-fields", format!("{header}  view\n    column testId=\"content\"\n      text `${{viewport.height}}`\n      text (viewport.width >= 640 ? \"Wide\" : \"Narrow\")\n")),
        ("paint-document", format!("{header}  state count = 0\n  action add\n    count = count + 1\n  view\n    column testId=\"content\"\n      if top(nav).name == \"home\"\n        text (viewport.width >= 640 ? \"Wide\" : \"Narrow\")\n      else\n        text `${{viewport.width}}`\n      button press=add\n        text \"Add\"\n")),
        ("paint-navigate", include_str!("fixtures/viewport/paint-navigate.contract").to_owned()),
        ("paint-derive", format!("{header}  derive w = viewport.width\n  view\n    column testId=\"content\"\n      text (w >= 640 ? \"Wide\" : \"Narrow\")\n")),
        ("paint-shared", format!("{header}  state label = \"Idle\"\n  action choose(w: number)\n    if w >= 640\n      label = \"Wide\"\n  action higher(w: number)\n    if w >= 800\n      label = \"Huge\"\n  view\n    column testId=\"content\"\n      if top(nav).name == \"home\"\n        column\n          button press=choose(0)\n            text label\n          button press=higher(viewport.width)\n            text \"High\"\n      else\n        button press=choose(viewport.width)\n          text label\n")),
        ("paint-local", format!("{header}  state label = \"Narrow\"\n  action choose\n    let w = viewport.width\n    if w >= 640\n      label = \"Wide\"\n  view\n    column testId=\"content\"\n      button press=choose\n        text label\n")),
        ("paint-param", format!("{header}  state label = \"Narrow\"\n  action choose(w: number)\n    if w >= 640\n      label = \"Wide\"\n  view\n    column testId=\"content\"\n      button press=choose(viewport.width)\n        text label\n")),
    ];
    for (name, source) in cases {
        emit(name, &source, false);
        emit(&format!("{name}-dev"), &source, true);
    }
    for size in [8, 64] {
        let adoption = format!("shape Window\n  width: number\ncomponent App\n  resource viewport = exactViewport() as shape Window\n  view\n    column\n      text (viewport.width >= 640 ? \"Wide\" : \"Narrow\") testId=\"class\"\n      for i in range({size}) key=i\n        input aria-label=\"Draft\" testId=\"adopt-row\"\n");
        emit(&format!("adopt-{size}"), &adoption, false);
        emit(&format!("adopt-{size}-dev"), &adoption, true);
        let nested = adoption.replace(
            &format!("      for i in range({size}) key=i\n        input"),
            &format!(
                "      for i in range(2) key=i\n        for j in range({}) key=j\n          input",
                size / 2
            ),
        );
        emit(&format!("adopt-nested-{size}"), &nested, false);
        emit(&format!("adopt-nested-{size}-dev"), &nested, true);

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
        let repair = refused
            .replace(
                "  state allowed",
                "  state label = \"Before\"\n  state allowed",
            )
            .replace(
                "    allowed = true",
                "    allowed = true\n    label = \"After\"",
            )
            .replace(
                "text \"Stable\" testId=\"retained\"",
                "text label testId=\"retained\"",
            );
        emit(&format!("refused-leaf-{size}"), &repair, false);
        emit(&format!("refused-leaf-{size}-dev"), &repair, true);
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

#[test]
fn unread_viewport_beside_fetch_costs_nothing_before_admission() {
    let source = "shape Window\n  width: number\nsource load() as shape string\n  url \"https://viewport.example/value\"\ncomponent App\n  resource answer = load() as shape string\n  derive entry = top(nav)\n  view\n    column\n      text entry.name\n      text answer\n";
    for snapshot in [true, false] {
        for development in [false, true] {
            for position in ["  resource answer", "  view"] {
                let plain = if snapshot {
                    format!(
                        "routes nav\n  home \"/\" render=build\n{}",
                        source
                            .replace("  derive entry = top(nav)\n", "")
                            .replace("      text entry.name\n", "")
                    )
                } else {
                    format!("routes nav\n  home \"/\" render=build\n    away \"/away\" render=build\n{}", source.replace("  derive entry = top(nav)\n", "  state count = 0\n  action add\n    count = count + 1\n").replace("      text entry.name", "      button press=add\n        text `${count}`"))
                };
                let unused = plain.replace(
                    position,
                    &format!("  resource viewport = exactViewport() as shape Window\n{position}"),
                );
                let name = if snapshot { "snapshot-plain" } else { "plain" };
                let (a, ar) = publish(name, &plain, snapshot, development);
                let (b, br) = publish(name, &unused, snapshot, development);
                assert_eq!(ar.exit_code, 0, "{:?}", ar.findings);
                assert_eq!(br.exit_code, 0, "{:?}", br.findings);
                if development {
                    continue;
                }
                let page = Path::new(name).join("index.html");
                let expected = std::fs::read_to_string(a.path().join(&page)).unwrap();
                let actual = std::fs::read_to_string(b.path().join(page)).unwrap();
                let at = expected
                    .bytes()
                    .zip(actual.bytes())
                    .position(|(a, b)| a != b)
                    .unwrap_or(0);
                assert!(
                    actual == expected,
                    "snapshot={snapshot} dev={development} position={position}: {} != {}",
                    &actual[at.saturating_sub(50)..(at + 180).min(actual.len())],
                    &expected[at.saturating_sub(50)..(at + 180).min(expected.len())]
                );
            }
        }
    }
}

#[test]
fn viewport_publication_pointer() {
    let repeated = eight_pointer_reads();
    let compare = POINTER
        .replace("  view\n", "  derive isCoarse = viewport.pointer == \"coarse\"\n  state answer = \"Unrecorded\"\n  action remember(coarse: bool)\n    answer = coarse ? \"coarse\" : \"other\"\n  view\n")
        .replace("text viewport.pointer", "text (isCoarse ? \"coarse\" : \"other\")")
        + "      button press=remember(isCoarse) testId=\"pointer-call\"\n        text \"list.addEventListener('change',platformChanged)\"\n      text answer testId=\"pointer-answer\"\n";
    let refused = POINTER.replace(
        "  view\n",
        "  state armed = false\n  action arm\n    armed = true\n  derive division = 100 / (armed && viewport.pointer != \"coarse\" ? 0 : 2)\n  view\n",
    ) + "      button press=arm disabled=armed testId=\"pointer-arm\"\n        text \"Arm\"\n      text `${division}` testId=\"pointer-result\"\n";
    for development in [false, true] {
        let suffix = if development { "-dev" } else { "" };
        for (name, source) in [
            ("pointer", POINTER),
            ("pointer-eight", repeated.as_str()),
            ("pointer-style", POINTER_STYLE),
            ("pointer-compare", compare.as_str()),
            ("pointer-refused", refused.as_str()),
        ] {
            emit(&format!("{name}{suffix}"), source, development);
        }
    }
}
