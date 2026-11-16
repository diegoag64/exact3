//! A named stage snapshot, replaced at each boundary; it is not a log.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Stage {
    pub name: String,
    pub started_at_ms: u64,
}
fn path(dir: &Path) -> PathBuf {
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    dir.with_file_name(format!("{name}.open-stage.json"))
}
pub fn write(dir: &Path, name: &str) -> Result<(), String> {
    let stage = Stage {
        name: name.into(),
        started_at_ms: crate::lease::now_ms(),
    };
    let file = path(dir);
    fs::create_dir_all(file.parent().ok_or("stage needs a parent directory")?)
        .map_err(|e| e.to_string())?;
    let own = file.with_extension("next");
    fs::write(&own, serde_json::to_vec(&stage).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::rename(own, file).map_err(|e| e.to_string())
}
pub fn read(dir: &Path) -> Result<Stage, String> {
    serde_json::from_slice(&fs::read(path(dir)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}
pub fn remove(dir: &Path) {
    let _ = fs::remove_file(path(dir));
}

/// Carriers report stages only when a session has started an open handle.
pub fn advance(dir: &Path, name: &str) -> Result<(), String> {
    if path(dir).exists() {
        write(dir, name)
    } else {
        Ok(())
    }
}
