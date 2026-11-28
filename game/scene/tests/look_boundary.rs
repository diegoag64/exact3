//! The row declaration fixes which reader can name it.
use std::{fs, process::Command};

fn compile(body: &str, role: &str) -> (bool, String) {
    let deps = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let source = deps.join(format!(
        "look_boundary_{}.rs",
        std::thread::current().name().unwrap()
    ));
    fs::write(
        &source,
        format!(
            r#"
use exact_game_core::*;
#[derive(Clone, Copy, Data)]
struct Lighting {{ sun: f32 }}
authored! {{ Listed {{ params: [], tables: [{table}], looks: [{look}] }} }}
{body}
"#,
            table = if role == "table" { "Lighting" } else { "" },
            look = if role == "look" { "Lighting" } else { "" }
        ),
    )
    .unwrap();
    let mut command = Command::new("rustc");
    command
        .args(["--crate-type=lib", "--edition=2021", "--emit=metadata"])
        .arg(&source)
        .arg("--out-dir")
        .arg(&deps)
        .arg("-L")
        .arg(format!("dependency={}", deps.display()));
    for name in ["exact_game_core", "exact_game_scene"] {
        let library = fs::read_dir(&deps)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&format!("lib{name}-"))
                    && p.extension().is_some_and(|e| e == "rlib")
            })
            .max_by_key(|p| p.metadata().unwrap().modified().unwrap())
            .unwrap();
        command
            .arg("--extern")
            .arg(format!("{name}={}", library.display()));
    }
    let output = command.output().unwrap();
    fs::remove_file(source).unwrap();
    (
        output.status.success(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn only_table_rows_compile_in_tables_and_neither_world_reader_reaches_looks() {
    let body = "fn read(t: exact_game_scene::Tables) { let _ = t.get::<Lighting>(\"clear\"); }";
    let (ok, error) = compile(body, "table");
    assert!(ok, "{error}");
    let (ok, error) = compile(body, "look");
    assert!(!ok && error.contains("TableKind"), "{error}");
    for handle in ["World", "Read"] {
        let body =
            format!("fn read(w: &{handle}) {{ let _ = w.look_row::<Lighting>(\"clear\"); }}");
        let (ok, error) = compile(&body, "look");
        assert!(
            !ok && error.contains("no method named `look_row`"),
            "{error}"
        );
    }
    let body = "fn read(out: &Out, view: &ViewTick) { let _ = out.look_row::<Lighting>(\"clear\"); let _ = view.look_row::<Lighting>(\"clear\"); }";
    let (ok, error) = compile(body, "look");
    assert!(ok, "{error}");
    let (ok, error) = compile(body, "table");
    assert!(!ok && error.contains("authoring::LookRow"), "{error}");
}

#[test]
fn a_part_is_not_saved() {
    for body in [
        "fn arguments<G: Game<Args = LookPart>>() {} fn saved<T: Data>() {} fn probe() { saved::<LookPart>(); }",
        "#[derive(Clone, Data)] struct Saved { #[data(owned)] part: LookPart }",
        "#[derive(Clone, Data)] struct Held { #[data(owned)] part: LookPart } components! { resources: [Held], }",
    ] {
        let (ok, error) = compile(body, "look");
        assert!(!ok, "a tick boundary compiled: {body}");
        assert!(error.contains("LookPart") || error.contains("TableKind"), "{error}");
    }
}

#[test]
fn a_handwritten_listing_cannot_change_a_look_role() {
    let body = "struct Other; impl authoring::Authored for Other { fn list(to: &mut impl authoring::Listing) { to.rows::<Lighting>(); } }";
    let (ok, error) = compile(body, "look");
    assert!(!ok, "a handwritten look-as-table listing compiled");
    assert!(error.contains("TableKind"), "{error}");
}

#[test]
fn a_baked_provider_exposes_no_row_bytes_to_a_tick() {
    let body = "use authoring::Authored; fn tick() { let _ = Listed::bake().unwrap().rows; }";
    let (ok, error) = compile(body, "look");
    assert!(!ok && error.contains("private"), "{error}");
}
