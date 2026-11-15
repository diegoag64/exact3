//! Each test sets up a case in which replacing a file could lose data, and
//! checks that nothing but that file changes, and only when it should.

use super::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Dir(PathBuf);

impl Dir {
    fn new(files: &[(&str, &str)]) -> Dir {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "exact-replace-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (path, text) in files {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Dir(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Every entry under the directory, with a file's text or a link's target.
    fn listing(&self) -> BTreeMap<String, String> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let name = path.strip_prefix(root).unwrap().display().to_string();
                let meta = std::fs::symlink_metadata(&path).unwrap();
                if meta.is_symlink() {
                    let to = std::fs::read_link(&path).unwrap();
                    out.insert(name, format!("-> {}", to.display()));
                } else if meta.is_dir() {
                    walk(root, &path, out);
                } else {
                    out.insert(name, std::fs::read_to_string(&path).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.0, &self.0, &mut out);
        out
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn listing(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

const OLD: &str = "colour = blue\n";
const NEW: &str = "colour = green\n";

fn replace_new(path: &Path) -> Result<(), Failure> {
    let meta = std::fs::symlink_metadata(path).unwrap();
    let before = exact_diag::revision(OLD.as_bytes());
    replace(path, &meta, &before, NEW.as_bytes(), rename)
}

#[test]
#[cfg(unix)]
fn a_name_already_taken_is_never_reused_nor_followed() {
    let d = Dir::new(&[("notes.txt", OLD), ("victim.txt", "secret")]);
    let taken = format!(".notes.txt.exact-fix.{}.0", std::process::id());
    std::os::unix::fs::symlink("victim.txt", d.path(&taken)).unwrap();
    replace_new(&d.path("notes.txt")).unwrap();
    assert_eq!(
        d.listing(),
        listing(&[
            ("notes.txt", NEW),
            (&taken, "-> victim.txt"),
            ("victim.txt", "secret"),
        ])
    );
}

#[test]
#[cfg(unix)]
fn the_mode_is_kept_even_when_it_forbids_writing() {
    use std::os::unix::fs::PermissionsExt;
    for mode in [0o600, 0o755, 0o444] {
        let d = Dir::new(&[("f", OLD)]);
        let path = d.path("f");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        replace_new(&path).unwrap();
        let kept = std::fs::metadata(&path).unwrap().permissions().mode() & 0o7777;
        assert_eq!(kept, mode, "{mode:o}");
        assert_eq!(d.listing(), listing(&[("f", NEW)]));
    }
}

/// The copy carries extended attributes and ACLs on macOS; set and read
/// them with the system's own tools.
#[test]
#[cfg(target_os = "macos")]
fn extended_attributes_and_acls_are_kept_on_macos() {
    use std::process::Command;
    let d = Dir::new(&[("f", OLD)]);
    let path = d.path("f");
    let run = |args: &[&str]| {
        let out = Command::new(args[0]).args(&args[1..]).output().unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let p = path.to_str().unwrap();
    run(&["xattr", "-w", "org.exact.test", "kept", p]);
    run(&["chmod", "+a", "everyone allow readattr", p]);
    replace_new(&path).unwrap();
    assert_eq!(run(&["xattr", "-p", "org.exact.test", p]).trim(), "kept");
    assert!(run(&["ls", "-le", p]).contains("allow readattr"));
    run(&["chmod", "-N", p]);
    assert_eq!(d.listing(), listing(&[("f", NEW)]));
}

#[test]
fn a_file_that_changed_is_left_as_it_is_now() {
    let d = Dir::new(&[("f", "colour = red\n")]);
    let now = exact_diag::revision(b"colour = red\n");
    match replace_new(&d.path("f")) {
        Err(Failure::Stale(actual)) => assert_eq!(actual, now),
        other => panic!("{other:?}"),
    }
    assert_eq!(d.listing(), listing(&[("f", "colour = red\n")]));
}

#[test]
fn a_failed_rename_leaves_the_file_and_no_copy() {
    let d = Dir::new(&[("f", OLD)]);
    let path = d.path("f");
    let meta = std::fs::symlink_metadata(&path).unwrap();
    let before = exact_diag::revision(OLD.as_bytes());
    let failed = replace(&path, &meta, &before, NEW.as_bytes(), |_, _| {
        Err(io::Error::other("injected"))
    });
    assert!(matches!(failed, Err(Failure::Io(_))), "{failed:?}");
    assert_eq!(d.listing(), listing(&[("f", OLD)]));
}

#[test]
fn a_rehearsal_runs_every_step_but_the_rename_and_leaves_no_copy() {
    let d = Dir::new(&[("f", OLD)]);
    let path = d.path("f");
    let meta = std::fs::symlink_metadata(&path).unwrap();
    let before = exact_diag::revision(OLD.as_bytes());
    replace(&path, &meta, &before, NEW.as_bytes(), rehearse).unwrap();
    assert_eq!(d.listing(), listing(&[("f", OLD)]));
}
