#![cfg(debug_assertions)]

use exact_game_durable::Store;
use exact_game_native::DirectorySeed;
use exact_game_native::DirectoryStore;
use std::path::PathBuf;

struct CurrentDirectory(PathBuf);

impl Drop for CurrentDirectory {
    fn drop(&mut self) {
        std::env::set_current_dir(&self.0).unwrap();
    }
}

fn paths(seed: Option<DirectorySeed>) -> Result<(), String> {
    let before = std::env::current_dir().map_err(|e| e.to_string())?;
    let root = std::env::temp_dir().join(format!("exact-game-relative-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir(&root).map_err(|e| e.to_string())?;
    std::env::set_current_dir(&root).map_err(|e| e.to_string())?;
    let _restore = CurrentDirectory(before);
    for (at, path) in [
        PathBuf::from("saves"),
        PathBuf::from("./other"),
        PathBuf::from("a/b/saves"),
        root.join("absolute"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut store = match seed {
            Some(seed) => DirectoryStore::open_seeded(&path, seed),
            None => DirectoryStore::open(&path),
        }
        .map_err(|e| e.to_string())?;
        store.put("save", &[at as u8]).map_err(|e| e.to_string())?;
        drop(store);
        let reopened = DirectoryStore::open(&path).map_err(|e| e.to_string())?;
        if reopened.get("save").map_err(|e| e.to_string())? != Some(vec![at as u8]) {
            return Err(format!("{} did not survive a relaunch", path.display()));
        }
    }
    drop(_restore);
    std::fs::remove_dir_all(&root).map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn relative_store_paths_work_and_the_seeded_unresolved_path_is_refused() {
    paths(None).unwrap();
    let error = paths(Some(DirectorySeed::RelativeUnresolved))
        .expect_err("the unresolved relative path was not refused");
    assert!(error.contains("E0741"), "{error}");
}
