use std::path::{Path, PathBuf};

pub struct Notes(pub PathBuf);
impl Notes {
    pub fn new(label: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("exact-shell-notes-{}-{label}", std::process::id()));
        let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes");
        fn copy(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for entry in std::fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                let target = to.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    copy(&entry.path(), &target);
                } else {
                    std::fs::copy(entry.path(), target).unwrap();
                }
            }
        }
        copy(&original, &dir);
        Self(dir)
    }
}
impl Drop for Notes {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
