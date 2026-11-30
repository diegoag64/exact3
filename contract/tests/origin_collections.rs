use std::path::Path;

const SOURCE: &str = include_str!("../corpus/origin-collection.contract");

#[test]
fn origin_collection_formatter_keeps_the_corpus_fixture() {
    assert_eq!(contract_syntax::fmt::format(SOURCE).unwrap(), SOURCE);
}

pub(crate) fn assert_port_refusal(error: &contract::CompileError) {
    assert_eq!(error.pass, "lower", "{error}");
    assert_eq!(error.id, "lower-collection-port", "{error}");
    assert_eq!(
        (error.span.line, error.span.col, error.span.end_col),
        (4, 1, 11)
    );
    assert_eq!(
        error.message,
        "no target carries the collection port yet for `notes`"
    );
}

fn notes_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus/origin-collection.contract")
}

const WRITE_ELEMENT: &str = include_str!("fixtures/write-element.contract");
const WRITE_COMPONENT: &str = include_str!("fixtures/write-component.contract");

#[test]
fn contextual_write_views_keep_their_old_compilation() {
    assert!(
        contract::compile(WRITE_ELEMENT).is_ok(),
        "{:?}",
        contract::compile(WRITE_ELEMENT).err()
    );
    for src in [
        include_str!("fixtures/write-method-attribute.contract"),
        include_str!("fixtures/write-method-positional.contract"),
    ] {
        assert!(
            contract::compile(src).is_ok(),
            "{:?}",
            contract::compile(src).err()
        );
    }
    let component = contract_syntax::parse(WRITE_COMPONENT).unwrap();
    assert!(contract_types::check(&component, contract_lower::tags::style).is_ok());
    let error = contract::compile(WRITE_COMPONENT).unwrap_err();
    assert_eq!(error.id, "lower-unknown-tag", "{error}");
    for src in [WRITE_ELEMENT, WRITE_COMPONENT] {
        assert!(contract_syntax::fmt::format(src).is_ok());
    }
}

#[test]
fn origin_entry_points_refuse_at_declaration() {
    use contract::{Manifest, SourceMap, Stop};
    use contract_lower::{CaptureSites, Profile};
    fn one<T>(result: Result<T, contract::CompileError>) -> Vec<contract::CompileError> {
        result.err().into_iter().collect()
    }
    fn many<T>(result: Result<T, Vec<contract::CompileError>>) -> Vec<contract::CompileError> {
        result.err().unwrap_or_default()
    }
    let path = notes_path();
    let path = path.as_path();
    let folder = path.parent().unwrap();
    let file = contract_syntax::parse(SOURCE).unwrap();
    let mut manifest = Manifest::read(folder).unwrap();
    manifest.json["watch"] = serde_json::json!({
        "source": "origin-collection.contract", "component": "Notes"
    });
    let watch = manifest.watch().unwrap().unwrap();
    let checked = contract_types::check(&file, contract_lower::tags::style).unwrap();
    let activity = contract::Activity {
        kind: "NoteActivity".into(),
        title: None,
        description: None,
        component: "Notes".into(),
        state: "Note".into(),
        preview: serde_json::json!({}),
        push: false,
        frequent: false,
    };
    let widget = contract::Widget {
        kind: "NoteWidget".into(),
        title: None,
        description: None,
        families: vec![],
        watch_families: vec![],
        component: "Notes".into(),
        props: "Note".into(),
        refresh: "refreshNotes".into(),
        requires_secrets: false,
        preview: serde_json::json!({}),
        configuration: None,
    };
    let entries = Sources::new("collection-entries");
    entries.write("app.contract", SOURCE);
    entries.write("origin-collection.contract", SOURCE);
    let advised = contract::compile_path_advised(path, false, Profile::Terminal);
    assert!(advised.compiled.1.is_empty(), "{:?}", advised.compiled.1);
    assert!(advised.clocks.is_empty(), "{:?}", advised.clocks);
    let mut cases = Vec::from([
        ("compile", one(contract::compile(SOURCE))),
        ("compile_warned", one(contract::compile_warned(SOURCE).0)),
        ("compile_terminal", one(contract::compile_terminal(SOURCE))),
        ("compile_path", one(contract::compile_path(path))),
        (
            "compile_path_mapped",
            one(contract::compile_path_mapped(path)),
        ),
        (
            "compile_path_source",
            one(contract::compile_path_source(path, SOURCE)),
        ),
        (
            "compile_path_source_mapped",
            one(contract::compile_path_source_mapped(path, SOURCE)),
        ),
        (
            "compile_path_all",
            many(contract::compile_path_all(path, false)),
        ),
        (
            "compile_path_all mapped",
            many(contract::compile_path_all(path, true)),
        ),
        (
            "compile_path_source_all",
            many(contract::compile_path_source_all(path, SOURCE, true)),
        ),
        (
            "compile_path_all_unchecked",
            many(contract::compile_path_all_unchecked(path, false)),
        ),
        (
            "compile_path_all_warned",
            many(contract::compile_path_all_warned(path, false).0),
        ),
        (
            "compile_path_all_with_warnings",
            many(contract::compile_path_all_with_warnings(path, true).0),
        ),
        (
            "compile_path_mapped_with_omissions release",
            one(contract::compile_path_mapped_with_omissions(path, false)),
        ),
        (
            "compile_path_mapped_with_omissions development",
            one(contract::compile_path_mapped_with_omissions(path, true)),
        ),
        (
            "SourceMap::compile_path_capturing",
            one(SourceMap::compile_path_capturing(path, CaptureSites::None)),
        ),
        (
            "SourceMap::compile_path_source_capturing",
            one(SourceMap::compile_path_source_capturing(
                path,
                SOURCE,
                CaptureSites::None,
            )),
        ),
        ("compile_path_advised", many(advised.compiled.0)),
        (
            "check_path_reusing",
            contract::check_path_reusing(path, &mut None, Stop::View)
                .first
                .into_iter()
                .collect(),
        ),
        (
            "compile_path_terminal",
            many(contract::compile_path_terminal(path)),
        ),
        (
            "compile_watch",
            many(contract::compile_watch(folder, &watch)),
        ),
        ("watch::check", many(contract::watch::check(&file))),
        (
            "symbols_json",
            contract::symbols_json(path, None)
                .err()
                .map_or_else(Vec::new, |p| p.errors),
        ),
        (
            "editor_symbols_json",
            contract::editor_symbols_json(path, None)
                .err()
                .map_or_else(Vec::new, |p| p.errors),
        ),
        (
            "testing::compile_snapshot",
            one(contract::testing::compile_snapshot(SOURCE).0),
        ),
        (
            "testing::compile_snapshot_at",
            one(contract::testing::compile_snapshot_at(SOURCE, path).0),
        ),
        (
            "compile_path_for_rust",
            many(contract::compile_path_for_rust(path)),
        ),
        ("lean::lean", one(contract::lean::lean(SOURCE, "notes"))),
        (
            "lean::lean_plain",
            one(contract::lean::lean_plain(SOURCE, "notes")),
        ),
        (
            "lean::lean_path",
            one(contract::lean::lean_path(path, "notes")),
        ),
        (
            "lean::lean_path_plain",
            one(contract::lean::lean_path_plain(path, "notes")),
        ),
        (
            "lean::lean_components",
            one(contract::lean::lean_components(SOURCE, "notes")),
        ),
        (
            "lean::lean_components_path",
            one(contract::lean::lean_components_path(path, "notes")),
        ),
        (
            "lean::emit_checked",
            one(contract::lean::emit_checked(&checked, "notes")),
        ),
        (
            "snapshot::compile",
            many(contract::snapshot::compile(SOURCE, &widget)),
        ),
        (
            "snapshot::compile_activity",
            many(contract::snapshot::compile_activity(SOURCE, &activity)),
        ),
        (
            "snapshot::compile_entries",
            many(contract::snapshot::compile_entries(&entries.0, &manifest)),
        ),
        (
            "check_properties_path",
            many(contract::check_properties_path(path, &[])),
        ),
        (
            "check_suggestions_path",
            many(contract::check_suggestions_path(path, &[])),
        ),
        ("load_program", many(contract::load_program(path))),
        ("shortcut_findings", many(contract::shortcut_findings(path))),
        ("surface_findings", many(contract::surface_findings(path))),
        (
            "resource_clock_warnings",
            many(contract::resource_clock_warnings(path)),
        ),
        ("fix_uses", many(contract::fix_uses(path))),
        (
            "formatter admission",
            one(contract_syntax::fmt::format_checked(SOURCE, |file| {
                contract_lower::check_collection_port(file).map_err(contract::CompileError::from)
            })),
        ),
    ]);
    cases.push((
        "check_path_reusing whole",
        contract::check_path_reusing(path, &mut None, Stop::Refusal)
            .first
            .into_iter()
            .collect(),
    ));
    let failures: Vec<_> = cases
        .iter()
        .filter(|(_, errors)| {
            errors.len() != 1
                || errors[0].id != "lower-collection-port"
                || (
                    errors[0].span.line,
                    errors[0].span.col,
                    errors[0].span.end_col,
                ) != (4, 1, 11)
        })
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
    for (_, errors) in cases {
        assert_port_refusal(&errors[0]);
    }

    let cli_source = entries.0.join("app.contract");
    for arguments in [
        &["symbols"][..],
        &["symbols", "--editor"],
        &["fmt"],
        &["fmt", "--check"],
        &["fmt", "--stdout"],
        &["fmt", "--uses"],
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_contract"))
            .args(arguments)
            .arg(&cli_source)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{arguments:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(stderr.lines().count(), 1, "{arguments:?}: {stderr}");
        assert!(stderr.contains(":4:1 [lower-collection-port] no target carries the collection port yet for `notes`"), "{arguments:?}: {stderr}");
        if arguments[0] == "symbols" {
            let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            let errors = response["errors"].as_array().unwrap();
            assert_eq!(errors.len(), 1);
            assert_eq!(errors[0]["end_col"], 11);
        } else {
            assert!(output.stdout.is_empty(), "{arguments:?}");
            assert_eq!(std::fs::read_to_string(&cli_source).unwrap(), SOURCE);
        }
    }
}

struct Sources(std::path::PathBuf);

impl Sources {
    fn new(case: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("origin-collections-{case}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, file: &str, source: &str) -> std::path::PathBuf {
        let path = self.0.join(file);
        std::fs::write(&path, source).unwrap();
        path
    }
}

impl Drop for Sources {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn assert_file_refusal(
    path: &Path,
    located_in: &Path,
    id: &str,
    at: (u32, u32, u32),
    remedy: &str,
) {
    let errors = contract::compile_path_all(path, false)
        .err()
        .expect("expected refusal");
    assert_eq!(errors.len(), 1, "{errors:?}");
    let error = &errors[0];
    assert_eq!(error.id, id, "{error}");
    assert_eq!(error.file.as_deref(), Some(located_in), "{error}");
    assert_eq!(
        (error.span.line, error.span.col, error.span.end_col),
        at,
        "{error}"
    );
    assert!(error.message.contains(remedy), "{error}");
}

#[test]
fn origin_collection_import_requires_a_declaration_in_the_using_file() {
    let files = Sources::new("collection-import");
    files.write("rows.contract", SOURCE);
    let app = files.write(
        "app.contract",
        "use notes from \"./rows.contract\"\ncomponent App\n  view\n    text \"ok\"\n",
    );
    assert_file_refusal(
        &app,
        &app,
        "contract-use-collection",
        (1, 5, 10),
        "declare the collection in the file that uses it",
    );
}

#[test]
fn origin_write_in_a_second_file_requires_a_local_collection() {
    let files = Sources::new("collection-write");
    let child = files.write(
        "rows.contract",
        "component Rows\n  action change\n    write notes.remove(\"a\")\n  view\n    text \"ok\"\n",
    );
    let app = files.write(
        "app.contract",
        &format!(
            "use Rows from \"./rows.contract\"\n{}component App\n  view\n    Rows()\n",
            SOURCE.split_once("component Notes").unwrap().0
        ),
    );
    assert_file_refusal(
        &app,
        &child,
        "type-write-target",
        (3, 11, 16),
        "declare the collection in the file that uses it",
    );
}

#[test]
fn origin_write_status_is_local_to_the_file_of_its_action() {
    let files = Sources::new("collection-status");
    let members = files.write(
        "more.contract",
        "members Notes\n  derive busy = pending(saved)\n",
    );
    let app = files.write(
        "app.contract",
        &SOURCE
            .replace(
                "component Notes\n",
                "component Notes\n  members \"./more.contract\"\n",
            )
            .replace("write notes.put", "write saved = notes.put"),
    );
    assert_file_refusal(
        &app,
        &members,
        "type-pending-argument",
        (2, 25, 30),
        "read the write status in the file of the action that writes",
    );
}

#[test]
fn origin_second_collection_is_refused_through_use_or_members() {
    for (case, access, body) in [
        (
            "use",
            "use Rows from \"./rows.contract\"\n",
            "component Rows\n  view\n    text \"ok\"\n",
        ),
        ("members", "", "members App\n  state label = \"ok\"\n"),
    ] {
        let files = Sources::new(case);
        let rows = files.write(
            "rows.contract",
            &format!("shape Other\n  id: string\ncollection archive: Other key id origin\n  order (id)\n{body}"),
        );
        let (member, view) = if case == "use" {
            ("", "Rows()")
        } else {
            ("  members \"./rows.contract\"\n", "text label")
        };
        let decl = SOURCE.split_once("component Notes").unwrap().0;
        let app = files.write(
            "app.contract",
            &format!("{access}{decl}component App\n{member}  view\n    {view}\n"),
        );
        assert_file_refusal(&app, &rows, "type-collection-count", (3, 1, 11), "`notes`");
    }
}

#[test]
fn origin_formatter_checks_the_collection_reached_by_a_proposed_import() {
    let files = Sources::new("collection-formatter-import");
    let rows = files.write("rows.contract", SOURCE);
    let source = "component App\n  view\n    Notes()\n";
    for (arguments, status) in [(&["fmt"][..], 0), (&["fmt", "--uses"], 1)] {
        let app = files.write("app.contract", source);
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_contract"))
            .args(arguments)
            .arg(&app)
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(
            (
                output.status.code(),
                std::fs::read_to_string(&app).unwrap().as_str()
            ),
            (Some(status), source),
            "{arguments:?}: {stderr}"
        );
        assert_eq!(std::fs::read_to_string(&rows).unwrap(), SOURCE);
        if status == 1 {
            assert!(output.stdout.is_empty());
            assert!(
                stderr.contains("rows.contract:4:1 [lower-collection-port]"),
                "{stderr}"
            );
        }
    }
}

#[test]
fn origin_result_is_in_scope_above_its_action_in_a_members_file() {
    let files = Sources::new("collection-members-order");
    let app = files.write(
        "app.contract",
        "component App\n  members \"./rows.contract\"\n  view\n    text \"ok\"\n",
    );
    let decl = SOURCE.split_once("component Notes").unwrap().0;
    for body in [
        "  derive busy = pending(saved)\n  action edit\n    write saved = notes.remove(\"a\")\n",
        "  action edit\n    write saved = notes.remove(\"a\")\n  derive busy = pending(saved)\n",
    ] {
        let rows = files.write("rows.contract", &format!("{decl}members App\n{body}"));
        assert_file_refusal(&app, &rows, "lower-collection-port", (4, 1, 11), "`notes`");
    }
}
