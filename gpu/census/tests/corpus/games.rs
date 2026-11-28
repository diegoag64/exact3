use super::Census;
pub fn fixtures(census: &mut Census) {
    use std::{fs, process::Command};
    let dir = std::env::temp_dir().join(format!(
        "shader-fixtures-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&dir).unwrap();
    struct Temp(std::path::PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _temp = Temp(dir.clone());
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let status = Command::new("bun")
        .arg("fixtures/record.mjs")
        .arg(&dir)
        .arg(profile)
        .status()
        .unwrap();
    assert!(status.success(), "game workspace fixture capture failed");
    let mut files = fs::read_dir(&dir)
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect::<Vec<_>>();
    files.sort();
    let empty = fs::read_to_string(dir.join("empty.games")).unwrap();
    census.1 = empty.lines().map(str::to_owned).collect();
    for path in files {
        if path.extension().is_none_or(|s| s != "frame") {
            continue;
        }
        let case = path.file_stem().unwrap().to_str().unwrap();
        let names = fs::read_to_string(path.with_extension("names")).unwrap();
        // A case no place names is an engine option the sweep registers for no game.
        let games = fs::read_to_string(path.with_extension("games")).unwrap_or_default();
        let frame = exact_gpu_device::decode(&fs::read(&path).unwrap()).unwrap();
        census.read(
            case,
            &names.lines().map(str::to_owned).collect::<Vec<_>>(),
            &games.lines().collect::<Vec<_>>(),
            &frame,
        );
    }
}
