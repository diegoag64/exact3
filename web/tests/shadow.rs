use exact_kernel::{Kernel, RowValue, StyleId};
use serde_json::json;
use std::{fs, path::Path};
const SOURCE: &str = include_str!("../../apps/web-fixture/shadow/app.contract");
const FIRST: &str = "0px 2px 4px light-dark(#555555, #aaaaaa)";
fn publish(name: &str, source: &str, development: bool) -> (tempfile::TempDir, exact_op::Envelope) {
    let temp = tempfile::tempdir().unwrap();
    fs::write(
        temp.path().join("app.json"),
        include_str!("../../apps/web-fixture/shadow/app.json"),
    )
    .unwrap();
    fs::write(temp.path().join("app.contract"), source).unwrap();
    let result = exact_static_web::build(&exact_static_web::Build {
        app: temp.path().into(),
        out: temp.path().join("site"),
        development,
        fragment: None,
    });
    if result.exit_code == 0 {
        if let Some(out) = std::env::var_os("EXACT_SHADOW_OUTPUT") {
            fs::create_dir_all(&out).unwrap();
            fs::copy(
                temp.path().join("site/index.html"),
                Path::new(&out).join(format!(
                    "{name}-{}.html",
                    if development {
                        "development"
                    } else {
                        "release"
                    }
                )),
            )
            .unwrap();
        }
    }
    (temp, result)
}
fn constant(value: &str) -> String {
    format!("component Shadow\n  view\n    button box-shadow=\"{value}\" testId=\"shadow\"\n      text \"Shadow\"\n")
}
#[test]
fn shadow_publication() {
    let mut failures = vec![];
    for development in [false, true] {
        for (name, source) in [
            ("live", SOURCE.to_string()),
            (
                "rebuilt",
                SOURCE.replace("changed = false", "changed = true"),
            ),
            ("constant", constant(FIRST)),
        ] {
            let (temp, result) = publish(name, &source, development);
            if include_str!("shadow-awaited.json").contains("box_shadow") {
                assert_ne!(result.exit_code, 0, "listed shadow must still refuse");
                assert!(format!("{:?}", result.findings).contains("style box_shadow projection"));
                if development {
                    assert!(
                        format!("{:?}", result.findings).contains("resource style 57 projection")
                    );
                }
                continue;
            }
            if result.exit_code != 0 {
                failures.push(format!(
                    "{name} development={development}: {:?}",
                    result.findings
                ));
                continue;
            }
            if name == "constant" {
                for scheme in ["light", "dark"] {
                    let source = source.replace(
                        "button box-shadow",
                        &format!("button color-scheme=\"{scheme}\" box-shadow"),
                    );
                    let (_, result) = publish(&format!("forced-{scheme}"), &source, development);
                    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
                }
            }
            if name == "constant" && !development {
                let html = fs::read_to_string(temp.path().join("site/index.html")).unwrap();
                assert!(!html.contains("<script"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[test]
fn shadow_runner_values() {
    let plan = contract::compile(SOURCE).unwrap();
    let mut runner =
        exact_runner::Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/")
            .unwrap();
    let key = runner.kernel().find_first_by_test_id("shadow").unwrap();
    let id = runner.kernel().node_by_key(key).unwrap().id;
    let mut values = vec![];
    for changed in [false, true] {
        if changed {
            runner.dispatch(id, exact_runner::Event::Press).unwrap();
        }
        let node = runner.kernel().node(id).unwrap();
        let RowValue::BoxShadow(shadows) = node.style.get(StyleId::BoxShadow) else {
            panic!("typed shadow")
        };
        assert_eq!(shadows.shadows().len(), 1);
        let exact_kernel::style::BoxShadow {
            color,
            offset,
            blur,
            spread,
            inset,
        } = shadows.shadows()[0];
        let colors = [false, true].map(|dark| {
            let c = color.resolve(dark);
            json!([c.r(), c.g(), c.b(), c.a()])
        });
        values.push(json!({"offset":[offset.x,offset.y],"blur":blur,"spread":spread,"inset":inset,"colors":colors}));
    }
    println!("SHADOW_RUNNER {values:?}");
    if let Some(out) = std::env::var_os("EXACT_SHADOW_OUTPUT") {
        fs::create_dir_all(&out).unwrap();
        fs::write(
            Path::new(&out).join("runner.json"),
            serde_json::to_vec(&values).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn shadow_inset_is_refused_by_name() {
    refused_shadow("inset 0px 2px 4px #555555", "inset");
}
#[test]
fn shadow_lists_are_refused_by_name() {
    refused_shadow("0px 2px #555555, 1px 2px #aaaaaa", "more than one shadow");
}
#[test]
fn shadow_non_numeric_lengths_are_refused() {
    for value in [
        "1em 2px 4px #555555",
        "0px 2px -1px #555555",
        "NaNpx 2px 4px #555555",
    ] {
        for development in [false, true] {
            let (_, result) = publish("invalid", &constant(value), development);
            assert_ne!(result.exit_code, 0, "{value} must refuse");
            let reason = format!("{:?}", result.findings);
            assert!(
                reason.contains("box-shadow") || reason.contains("box_shadow"),
                "{reason}"
            );
            println!("SHADOW_LENGTH_REFUSAL {value}: {reason}");
        }
    }
}
fn refused_shadow(value: &str, reason: &str) {
    for development in [false, true] {
        let (temp, result) = publish("refused", &constant(value), development);
        assert_ne!(result.exit_code, 0);
        assert!(
            !temp.path().join("site").exists(),
            "refusal publishes nothing"
        );
        assert!(
            format!("{:?}", result.findings).contains(reason),
            "{:?}",
            result.findings
        );
    }
}
#[test]
fn shadow_does_not_admit_other_paint_shapes() {
    for (attribute, value, row) in [
        ("filter", "blur(2px)", "filter"),
        ("backdrop-filter", "blur(2px)", "backdrop_filter"),
        ("clip-path", "path('M 0 0 L 10 0 L 10 10 Z')", "clip_path"),
    ] {
        for development in [false, true] {
            let source = constant(FIRST)
                .replace("box-shadow", attribute)
                .replace(FIRST, value);
            let (_, result) = publish("paint-refusal", &source, development);
            assert_ne!(result.exit_code, 0);
            assert!(
                format!("{:?}", result.findings).contains(&format!("style {row} projection")),
                "{:?}",
                result.findings
            );
        }
    }
}

#[test]
fn shadow_cost_publications() {
    for size in [8, 64] {
        let source = format!("component Shadow\n  state changed = false\n  action change\n    changed = not changed\n  view\n    column\n      button box-shadow=(changed ? \"3px -1px 4px 2px light-dark(#224466, #aaccee)\" : \"{FIRST}\") press=change testId=\"shadow\"\n        text \"Change shadow\"\n      for value in range({size}) key=value\n        text \"Retained\" testId=\"retained\"\n");
        for development in [false, true] {
            let (_, result) = publish(&format!("rows-{size}"), &source, development);
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        }
    }
}

const _: &str = include_str!("../ratchets/shadow_constant.toml");
const _: &str = include_str!("../ratchets/shadow_live.toml");
#[allow(dead_code)]
#[path = "support/records.rs"]
mod recorded;
fn compressed(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    use std::io::Write;
    let mut output = vec![];
    {
        let mut writer = brotli::CompressorWriter::new(&mut output, 4096, 11, 22);
        writer.write_all(bytes).unwrap();
    }
    output.len()
}
fn scripts(html: &str) -> String {
    html.split("<script>")
        .skip(1)
        .map(|s| s.split("</script>").next().unwrap())
        .collect()
}
#[test]
fn shadow_bytes_and_helpers() {
    let mut measurements = vec![];
    for (name, source) in [("constant", constant(FIRST)), ("live", SOURCE.to_string())] {
        let (temp, result) = publish(name, &source, false);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let html = fs::read_to_string(temp.path().join("site/index.html")).unwrap();
        let script = scripts(&html);
        let counts = [
            html.len(),
            compressed(html.as_bytes()),
            script.len(),
            compressed(script.as_bytes()),
        ];
        println!(
            "SHADOW_BYTES {name}: document={}/{} script={}/{} raw/Brotli",
            counts[0], counts[1], counts[2], counts[3]
        );
        if std::env::var("EXACT_SHADOW_RECORD").as_deref() == Ok("1") {
            fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("ratchets/shadow_{name}.toml")), format!("# One outer shadow, including automatic light/dark CSS; no shadow-specific script helper.\n[shadow_{name}]\nraw = {}\nbrotli = {}\nscript_raw = {}\nscript_brotli = {}\n", counts[0], counts[1], counts[2], counts[3])).unwrap();
        }
        measurements.push((name, counts, html, script));
    }
    let limits = recorded::ratchets();
    for (name, counts, html, script) in measurements {
        for (key, count) in ["raw", "brotli", "script_raw", "script_brotli"]
            .into_iter()
            .zip(counts)
        {
            let ceiling = limits[format!("shadow_{name}")][key].as_integer().unwrap() as usize;
            let original = if key.starts_with("script_") {
                script.as_bytes()
            } else {
                html.as_bytes()
            };
            let measure = |bytes: &[u8]| {
                if key.ends_with("brotli") {
                    compressed(bytes)
                } else {
                    bytes.len()
                }
            };
            let refuses = |bytes: &[u8]| measure(bytes) > ceiling;
            assert!(
                !refuses(original),
                "shadow_{name}.{key} grew to {count}; record its reason and bytes"
            );
            let seed = if key.ends_with("brotli") {
                let mut random = 0x12345678_u32;
                (0..4 * (ceiling + 1) + 64)
                    .map(|_| {
                        random ^= random << 13;
                        random ^= random >> 17;
                        random ^= random << 5;
                        random as u8
                    })
                    .collect::<Vec<_>>()
            } else {
                let mut bytes = original.to_vec();
                bytes.resize(ceiling + 1, b' ');
                bytes
            };
            assert!(refuses(&seed), "mutated bytes must fail the same ceiling");
            println!(
                "SHADOW_BYTE_SEED {name}.{key}: {} > {ceiling}, refused",
                measure(&seed)
            );
        }
    }
    // Two existing event readers select transactional style publication on both
    // pages. The new style adds no function to that existing closure.
    let shadow = SOURCE
        .replace("press=change", "press=change key=keyChange")
        .replace(
            "  view\n",
            "  action keyChange(key: string)\n    changed = true\n  view\n",
        );
    let plain = shadow
        .replace("box-shadow", "background-color")
        .replace(
            "3px -1px 4px 2px light-dark(#224466, #aaccee)",
            "light-dark(#224466, #aaccee)",
        )
        .replace(FIRST, "light-dark(#555555, #aaaaaa)");
    let helpers = |source: &str| {
        let (temp, result) = publish("helpers", source, false);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let html = fs::read_to_string(temp.path().join("site/index.html")).unwrap();
        scripts(&html)
            .split("function ")
            .skip(1)
            .map(|s| s.split('(').next().unwrap().to_owned())
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        helpers(&shadow),
        helpers(&plain),
        "a state-bound shadow selects no new helper"
    );
}

#[test]
fn shadow_refused_turn_keeps_the_accepted_style() {
    let source = format!("component Shadow\n  state changed = false\n  state amount = 1\n  state zero = 0\n  action change\n    changed = true\n  action refuse\n    changed = true\n    amount = amount / zero\n  view\n    column\n      button box-shadow=(changed ? \"3px -1px 4px 2px light-dark(#224466, #aaccee)\" : \"{FIRST}\") press=change testId=\"shadow\"\n        text \"Change\"\n      button press=refuse testId=\"refuse\"\n        text \"Refuse\"\n      text `${{amount}}` testId=\"amount\"\n");
    let mut runner = exact_runner::Runner::boot(
        contract::compile(&source).unwrap(),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let id = |runner: &exact_runner::Runner<()>, name| {
        let key = runner.kernel().find_first_by_test_id(name).unwrap();
        runner.kernel().node_by_key(key).unwrap().id
    };
    let shadow = id(&runner, "shadow");
    let before = runner.kernel().node(shadow).unwrap().style.clone();
    assert!(runner
        .dispatch(id(&runner, "refuse"), exact_runner::Event::Press)
        .is_err());
    assert_eq!(runner.kernel().node(shadow).unwrap().style, &before);
    for development in [false, true] {
        let (_, result) = publish("refused-turn", &source, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    }
}

#[test]
fn shadow_free_static_route_keeps_its_bytes() {
    let source = format!("routes nav\n  home \"/\" render=build\n  shadow \"/shadow\" render=build\ncomponent App\n  view\n    column\n      if top(nav).name == \"shadow\"\n        button box-shadow=\"{FIRST}\"\n          text \"Shadow\"\n      else\n        text \"Plain\"\n");
    let (shadow, result) = publish("routes", &source, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let plain = source.replace(&format!(" box-shadow=\"{FIRST}\""), "");
    let (control, result) = publish("routes-control", &plain, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let before = fs::read(control.path().join("site/index.html")).unwrap();
    let after = fs::read(shadow.path().join("site/index.html")).unwrap();
    assert_eq!(
        before, after,
        "an unused shadow changes no bytes on the static home route"
    );
    let mut seed = after;
    seed.extend_from_slice(b"<style>html{color-scheme:light dark}</style>");
    assert_ne!(
        before, seed,
        "the same byte comparison refuses leaked scheme CSS"
    );
}
