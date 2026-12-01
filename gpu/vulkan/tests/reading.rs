//! The reading's runner keeps what its cold launches save where no other party can write
//! (LLP 1187 D3): `examples/reading/private.rs`, on directories made here.
#![cfg(any(target_os = "android", target_os = "linux"))]
#[path = "../examples/reading/private.rs"]
mod private;

use rustix::fs::{Mode, chmod, fstat, symlink};
use std::io::{Read, Write};
use std::path::PathBuf;

/// A directory of this test's own, standing for the directory the fixtures are in.
fn fixtures(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("exact-vulkan-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir(&path).unwrap();
    path
}

#[test]
fn a_saved_cache_is_kept_in_a_directory_the_reading_made_for_its_owner_alone() {
    let within = fixtures("kept");
    let missing = private::directory(&within, false).unwrap_err();
    assert!(missing.contains("was not opened"), "{missing}");
    let made = private::directory(&within, true).unwrap();
    let mode = Mode::from_raw_mode(fstat(&made).unwrap().st_mode);
    // The owner alone enters, lists and writes. A parent may hand down its group bit.
    assert!(
        mode.contains(Mode::RWXU) && !mode.intersects(Mode::RWXG | Mode::RWXO),
        "{mode:?}"
    );
    private::saved(&made, "cold0.cache", true)
        .unwrap()
        .write_all(b"an envelope")
        .unwrap();
    // A later launch of the reading, cold or warm, opens the directory that is there.
    for create in [true, false] {
        let again = private::directory(&within, create).unwrap();
        let mut read = Vec::new();
        let mut file = private::saved(&again, "cold0.cache", false).unwrap();
        file.read_to_end(&mut read).unwrap();
        assert_eq!(read, b"an envelope");
    }
    std::fs::remove_dir_all(within).unwrap();
}

/// What another party with the fixture directory could put in the reading's way: a directory
/// others can enter or write, a link to a directory elsewhere, and a link in place of the
/// saved cache. Each is refused by name, and nothing behind a link is opened.
#[test]
fn seeded_directories_and_links_another_party_could_plant_are_refused_by_name() {
    let within = fixtures("planted");
    let own = within.join("saved-caches");
    let made = private::directory(&within, true).unwrap();
    private::saved(&made, "cold0.cache", true).unwrap();
    for (mode, who) in [
        (Mode::RWXU | Mode::XGRP, "group"),
        (Mode::RWXU | Mode::WOTH, "other"),
    ] {
        chmod(&own, mode).unwrap();
        for create in [true, false] {
            let refusal = private::directory(&within, create).unwrap_err();
            assert!(refusal.contains("is open to others"), "{who}: {refusal}");
        }
    }
    chmod(&own, Mode::RWXU).unwrap();
    private::directory(&within, false).unwrap();

    // A link where the directory should be, to a directory that would itself pass.
    let elsewhere = within.join("elsewhere");
    std::fs::rename(&own, &elsewhere).unwrap();
    symlink(&elsewhere, &own).unwrap();
    for create in [true, false] {
        let refusal = private::directory(&within, create).unwrap_err();
        assert!(refusal.contains("was not opened"), "{refusal}");
    }
    std::fs::remove_file(&own).unwrap();
    std::fs::rename(&elsewhere, &own).unwrap();

    // A link where the saved cache should be, to bytes the reading never saved.
    let planted = within.join("planted.cache");
    std::fs::write(&planted, b"another party's bytes").unwrap();
    std::fs::remove_file(own.join("cold0.cache")).unwrap();
    symlink(&planted, own.join("cold0.cache")).unwrap();
    let directory = private::directory(&within, false).unwrap();
    for write in [false, true] {
        let refusal = private::saved(&directory, "cold0.cache", write).unwrap_err();
        assert!(refusal.contains("was not opened"), "{refusal}");
    }
    assert_eq!(std::fs::read(&planted).unwrap(), b"another party's bytes");
    std::fs::remove_dir_all(within).unwrap();
}
