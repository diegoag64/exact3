use exact_diag::Severity;
use exact_static_web::{build, Build};
use serde::Deserialize;
use std::{collections::BTreeSet, fs, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Refusal {
    id: String,
    mechanism: String,
    release: usize,
    development: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Awaited {
    #[serde(default)]
    refusal: Vec<Refusal>,
}

// Read only the leading clause. A field subject ends at its predicate.
// Named projections keep their kind and name. ID references share one
// subject regardless of target. A clause with no named subject is its own key.
fn mechanism(message: &str) -> String {
    let clause = message.split([';', ':']).next().unwrap_or_default();
    let mut words = clause.split_ascii_whitespace();
    let first = words.next().unwrap_or_default();
    let second = words.next().unwrap_or_default();
    match (first, second) {
        ("browser", "Command") | ("semantic", "element") => {
            format!("{first} {second} {}", words.next().unwrap_or_default())
        }
        ("id", "reference") | ("dimension" | "property" | "resource", _) => {
            format!("{first} {second}")
        }
        (_, "is" | "needs" | "requires") => first.into(),
        _ => clause.into(),
    }
}

fn differences(
    expected: &[Refusal],
    mode: &str,
    development: bool,
    out: &Path,
    result: &exact_op::Envelope,
) -> Vec<String> {
    let mut failures = Vec::new();
    let sites = |row: &Refusal| {
        if development {
            row.development
        } else {
            row.release
        }
    };
    let mut counts = vec![0; expected.len()];
    for finding in result
        .findings
        .iter()
        .flat_map(exact_op::every)
        .filter(|f| f.severity == Severity::Error)
    {
        let subject = mechanism(&finding.message);
        let matches: Vec<_> = expected
            .iter()
            .enumerate()
            .filter(|(_, row)| row.id == finding.id && row.mechanism == subject)
            .map(|(index, _)| index)
            .collect();
        match matches.as_slice() {
            [index] => counts[*index] += 1,
            matches => {
                let difference = if matches.is_empty() {
                    "unlisted refusal"
                } else {
                    "ambiguous refusal"
                };
                failures.push(format!(
                    "{mode}: {difference} {} at {:?}: {}",
                    finding.id, finding.range, finding.message
                ));
            }
        }
    }
    for (row, count) in expected.iter().zip(counts) {
        let sites = sites(row);
        if sites != count {
            failures.push(format!(
                "{mode}: {} {} expected {sites} sites, found {count}",
                row.id, row.mechanism
            ));
        }
    }
    if !expected.iter().any(|row| sites(row) > 0) {
        if result.exit_code != 0 {
            failures.push(format!("{mode}: publication exited {}", result.exit_code));
        }
        for route in ["arrangement", "panes"] {
            if !fs::read_to_string(out.join(route).join("index.html"))
                .is_ok_and(|html| html.starts_with("<!doctype html>"))
            {
                failures.push(format!("{mode}: missing document for /{route}"));
            }
        }
    } else if result.exit_code == 0 || out.exists() {
        failures.push(format!(
            "{mode}: refused publication must fail without creating the output directory"
        ));
    }
    failures
}

#[test]
#[ignore = "requires the optional exact-web-bake executable"]
fn duo_lab_publication_matches_its_awaited_refusals() {
    let awaited: Awaited =
        toml::from_str(include_str!("../../apps/duo-lab/web-awaited.toml")).unwrap();
    let mut keys = BTreeSet::new();
    for row in &awaited.refusal {
        assert!(!row.id.is_empty() && !row.mechanism.is_empty());
        assert!(row.release > 0 || row.development > 0);
        assert!(
            keys.insert((&row.id, &row.mechanism)),
            "duplicate mechanism {}",
            row.mechanism
        );
    }
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/duo-lab");
    let temp = tempfile::tempdir().unwrap();
    let failures: Vec<_> = [("release", false), ("development", true)]
        .into_iter()
        .flat_map(|(mode, development)| {
            let out = temp.path().join(mode);
            let result = build(&Build {
                app: app.clone(),
                out: out.clone(),
                development,
                fragment: None,
            });
            differences(&awaited.refusal, mode, development, &out, &result)
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const VIEWPORT_REFUSAL: &str =
    "viewport.devicePosture is not provided on the web yet; use width, height or pointer, or remove this field until its web slice is provided";

fn envelope(findings: Vec<exact_diag::Diagnostic>) -> exact_op::Envelope {
    exact_op::Envelope::new(
        Some("build"),
        exact_op::Outcome {
            findings,
            ..Default::default()
        },
        exact_op::Receipt {
            tool: "exact".into(),
            version: "0".into(),
            argv: vec![],
            input: serde_json::Value::Null,
            elapsed_ms: 0,
        },
        false,
    )
}

fn diagnostic() -> exact_diag::Diagnostic {
    exact_diag::Diagnostic::new(
        exact_diag::Id {
            name: "web.static-required",
            class: exact_diag::Class::Finding,
            severity: Severity::Error,
            title: "The route needs an active region",
        },
        VIEWPORT_REFUSAL,
    )
}

fn viewport_row() -> Refusal {
    Refusal {
        id: "web.static-required".into(),
        mechanism: "viewport.devicePosture".into(),
        release: 1,
        development: 1,
    }
}

#[test]
fn a_word_in_the_fix_is_not_the_subject() {
    let temp = tempfile::tempdir().unwrap();
    let mut row = viewport_row();
    row.mechanism = "width".into();
    let failures = differences(
        &[row],
        "release",
        false,
        &temp.path().join("out"),
        &envelope(vec![diagnostic()]),
    );
    assert!(
        failures
            .iter()
            .any(|line| line.contains("width expected 1 sites, found 0")),
        "width must be refused as a mechanism even when it occurs in the fix: {failures:?}"
    );
    assert!(
        failures
            .iter()
            .any(|line| line.contains("unlisted refusal")),
        "{failures:?}"
    );
    eprintln!("{}", failures.join("\n"));
}

#[test]
fn release_can_publish_while_development_refuses() {
    let temp = tempfile::tempdir().unwrap();
    for route in ["arrangement", "panes"] {
        let dir = temp.path().join(route);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("index.html"), "<!doctype html>").unwrap();
    }
    let mut row = viewport_row();
    row.release = 0;
    let failures = differences(
        std::slice::from_ref(&row),
        "release",
        false,
        temp.path(),
        &envelope(vec![]),
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    fs::remove_file(temp.path().join("panes/index.html")).unwrap();
    let failures = differences(
        std::slice::from_ref(&row),
        "release",
        false,
        temp.path(),
        &envelope(vec![]),
    );
    assert_eq!(failures, ["release: missing document for /panes"]);
    let failures = differences(
        &[row],
        "development",
        true,
        &temp.path().join("development"),
        &envelope(vec![diagnostic()]),
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_nested_error_adds_another_refusal_site() {
    let temp = tempfile::tempdir().unwrap();
    let nested = diagnostic().consequence(diagnostic());
    let failures = differences(
        &[viewport_row()],
        "release",
        false,
        &temp.path().join("out"),
        &envelope(vec![nested]),
    );
    let counted = "release: web.static-required viewport.devicePosture expected 1 sites, found 2";
    assert_eq!(failures, [counted], "the nested site must be counted");
    eprintln!("{counted}");

    let mut warning = diagnostic().consequence(diagnostic());
    warning.severity = Severity::Warning;
    let failures = differences(
        &[viewport_row()],
        "release",
        false,
        &temp.path().join("out"),
        &envelope(vec![warning]),
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn removed_entry_and_wrong_count_are_refused_even_without_live_rows() {
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("out");
    let result = envelope(vec![diagnostic()]);
    let mut row = viewport_row();
    assert!(differences(std::slice::from_ref(&row), "release", false, &out, &result).is_empty());
    let failures = differences(&[], "release", false, &out, &result);
    assert!(
        failures
            .iter()
            .any(|line| line.contains("unlisted refusal")),
        "{failures:?}"
    );
    eprintln!("removed entry seed: {}", failures[0]);
    row.release += 1;
    let failures = differences(&[row], "release", false, &out, &result);
    assert_eq!(
        failures,
        ["release: web.static-required viewport.devicePosture expected 2 sites, found 1"]
    );
    eprintln!("wrong count seed: {}", failures[0]);

    let mut extra = viewport_row();
    extra.mechanism = "viewport.nonexistentField".into();
    let failures = differences(&[viewport_row(), extra], "release", false, &out, &result);
    assert_eq!(
        failures,
        ["release: web.static-required viewport.nonexistentField expected 1 sites, found 0"]
    );
    eprintln!("extra entry seed: {}", failures[0]);
}

#[test]
fn fixed_viewport_messages_name_distinct_subjects() {
    // Every distinct message from the 101 fixed-viewport refusal sites.
    let cases = [
        (r#"LoadItem lowering"#, "LoadItem lowering"),
        (
            r#"browser Command blur needs its declared web lowering; use a supported browser command"#,
            "browser Command blur",
        ),
        (
            r#"browser Command focus needs its declared web lowering; use a supported browser command"#,
            "browser Command focus",
        ),
        (
            r#"dimension margin_left projection"#,
            "dimension margin_left",
        ),
        (
            r#"dimension margin_right projection"#,
            "dimension margin_right",
        ),
        (
            r#"dimension padding_left projection"#,
            "dimension padding_left",
        ),
        (
            r#"dimension padding_right projection"#,
            "dimension padding_right",
        ),
        (
            r#"dimension padding_top projection"#,
            "dimension padding_top",
        ),
        (
            r#"id reference "panes-activity-confirmation" from site Some(174) matches target sites []; give exactly one target in the same row or one unconditional target"#,
            "id reference",
        ),
        (
            r#"id reference "panes-activity-confirmation" from site Some(176) matches target sites []; give exactly one target in the same row or one unconditional target"#,
            "id reference",
        ),
        (
            r#"id reference "panes-workspace-confirmation" from site Some(151) matches target sites []; give exactly one target in the same row or one unconditional target"#,
            "id reference",
        ),
        (
            r#"id reference "panes-workspace-confirmation" from site Some(153) matches target sites []; give exactly one target in the same row or one unconditional target"#,
            "id reference",
        ),
        (
            r#"id reference "pushed-activity-confirmation" from site Some(244) matches target sites []; give exactly one target in the same row or one unconditional target"#,
            "id reference",
        ),
        (
            r#"id reference "pushed-activity-confirmation" from site Some(246) matches target sites []; give exactly one target in the same row or one unconditional target"#,
            "id reference",
        ),
        (
            r#"id reference "pushed-workspace-confirmation" from site Some(221) matches target sites []; give exactly one target in the same row or one unconditional target"#,
            "id reference",
        ),
        (
            r#"id reference "pushed-workspace-confirmation" from site Some(223) matches target sites []; give exactly one target in the same row or one unconditional target"#,
            "id reference",
        ),
        (
            r#"property dataset projection: this element or compound value needs its browser cases"#,
            "property dataset",
        ),
        (
            r#"property destructive projection: destructive needs menu or grouped-action styling; use an authored button color"#,
            "property destructive",
        ),
        (
            r#"property groupedAction projection: groupedAction needs grouped-list action placement; use an authored button"#,
            "property groupedAction",
        ),
        (
            r#"property groupedRowSeparator projection: groupedRowSeparator needs grouped-list separator layout; use hr"#,
            "property groupedRowSeparator",
        ),
        (
            r#"property hatch projection: this property needs host behaviour beyond an HTML attribute"#,
            "property hatch",
        ),
        (
            r#"property heightDragFor projection: this property needs host behaviour beyond an HTML attribute"#,
            "property heightDragFor",
        ),
        (
            r#"property listStyle projection: listStyle needs grouped-list layout and separators; use a list with authored CSS"#,
            "property listStyle",
        ),
        (
            r#"property retainFocus projection: this property needs host behaviour beyond an HTML attribute"#,
            "property retainFocus",
        ),
        (r#"resource NativeProps lowering"#, "resource NativeProps"),
        (
            r#"semantic element textarea needs its web cases"#,
            "semantic element textarea",
        ),
    ];
    let mut keys = BTreeSet::new();
    for (message, expected) in cases {
        let key = mechanism(message);
        assert_eq!(key, expected, "{message}");
        keys.insert(key);
    }
    assert_eq!(keys.len(), 19);
}
