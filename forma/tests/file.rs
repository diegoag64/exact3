//! File edits check before publishing, preserve their preimage, and return a diff.
use exact_forma::{set_token_file, undo, write_file, Vocab};
use std::path::PathBuf;
struct File(PathBuf);
impl File {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "exact-forma-file-{}-{}.forma",
            std::process::id(),
            std::thread::current().name().unwrap()
        ));
        std::fs::write(&path, ORIGINAL).unwrap();
        Self(path)
    }
    fn read(&self) -> String {
        std::fs::read_to_string(&self.0).unwrap()
    }
}
impl Drop for File {
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).unwrap();
    }
}
const ORIGINAL: &str = "forma notes\r\n\r\ntheme\r\n  note.ink = #1d4ed8  scheme=fixed // kept\r\n";
#[test]
fn the_file_edit_and_its_inverse_restore_every_byte() {
    let file = File::new();
    let edit = set_token_file(
        &file.0,
        "note.ink",
        "#b91c1c",
        &Vocab::default(),
        |candidate| {
            assert!(candidate.contains("#b91c1c"));
            Ok(())
        },
    )
    .unwrap();
    assert!(!edit.changed_lines().is_empty());
    assert_eq!(file.read(), edit.edited.text);
    let restored = undo(&edit.edited.text, &edit.edited.inverse, &Vocab::default()).unwrap();
    write_file(&file.0, &edit.edited.text, &restored.text).unwrap();
    assert_eq!(file.read().as_bytes(), ORIGINAL.as_bytes());
}
#[test]
fn a_refused_design_or_app_changes_no_file() {
    let file = File::new();
    assert!(
        set_token_file(&file.0, "note.ink", "#b91c1c", &Vocab::default(), |_| Err(
            "the app refused the candidate".into()
        ))
        .is_err()
    );
    assert_eq!(file.read(), ORIGINAL);
    assert!(set_token_file(
        &file.0,
        "note.ink",
        "invalid-colour",
        &Vocab::default(),
        |_| panic!("a refused design reaches no host check")
    )
    .is_err());
    assert_eq!(file.read(), ORIGINAL);
}
#[test]
fn a_concurrent_edit_is_preserved_for_changed_and_unchanged_values() {
    let file = File::new();
    for value in ["#b91c1c", "#1d4ed8"] {
        std::fs::write(&file.0, ORIGINAL).unwrap();
        let external = format!("{ORIGINAL}// external edit\r\n");
        let result = set_token_file(&file.0, "note.ink", value, &Vocab::default(), |_| {
            std::fs::write(&file.0, &external).unwrap();
            Ok(())
        });
        assert!(result.unwrap_err().contains("retry"));
        assert_eq!(file.read(), external);
        assert!(!file.0.with_extension("forma.edit").exists());
    }
}
