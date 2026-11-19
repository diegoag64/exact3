use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

fn sources(path: &Path, paths: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(path).expect("read loop sources") {
        let path = entry.expect("source entry").path();
        if path.is_dir() {
            sources(&path, paths);
        } else {
            paths.push(path);
        }
    }
}

fn main() {
    let mut paths = vec![
        PathBuf::from("Cargo.toml"),
        PathBuf::from("build.rs"),
        PathBuf::from("../Cargo.lock"),
    ];
    sources(Path::new("src"), &mut paths);
    sources(Path::new("tables"), &mut paths);
    paths.sort();
    let mut hash = Sha256::new();
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=tables");
    for path in paths {
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes = fs::read(&path).expect("read implementation input");
        hash.update(path.to_string_lossy().as_bytes());
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    println!("cargo:rustc-env=EXACT_LOOP_IMPLEMENTATION={:x}", hash.finalize());
}
