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

pub fn implementation_key(root: &Path) -> String {
    let mut paths = vec![root.join("Cargo.toml")];
    sources(&root.join("src"), &mut paths);
    paths.sort();
    let mut hash = Sha256::new();
    for path in paths {
        let bytes = fs::read(&path).expect("read implementation input");
        hash.update(path.strip_prefix(root).unwrap().to_string_lossy().as_bytes());
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    format!("{:x}", hash.finalize())
}

fn main() {
    for input in ["src", "Cargo.toml"] {
        println!("cargo:rerun-if-changed={input}");
    }
    println!("cargo:rustc-env=EXACT_LOOP_IMPLEMENTATION={}", implementation_key(Path::new(".")));
}
