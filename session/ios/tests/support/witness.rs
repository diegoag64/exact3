use std::{fs, path::Path};

/// Only the active witness can change during an input. The old slot may survive cleanup
/// briefly after a replacement, so count the difference across the input itself.
pub fn total(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name == "witness"
                || name
                    .strip_prefix("witness-")
                    .is_some_and(|id| id.parse::<u64>().is_ok())
        })
        .map(|entry| {
            fs::read_to_string(entry.path())
                .unwrap()
                .parse::<u64>()
                .unwrap()
        })
        .sum()
}
