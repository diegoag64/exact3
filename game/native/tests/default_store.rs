use exact_game_native::default_store;
use std::path::Path;
use std::process::Command;

const CHILD: &str = "EXACT_GAME_DEFAULT_STORE_CHILD";

#[test]
fn default_store_child() {
    let Some(expected) = std::env::var_os(CHILD) else {
        return;
    };
    let result = default_store("drift");
    match expected.to_str().unwrap() {
        "absolute" => assert!(
            result.as_ref().is_ok_and(|path| path.is_absolute()),
            "{result:?}"
        ),
        "refused" => assert!(
            result.as_ref().is_err_and(|error| error.contains("fix:")),
            "{result:?}"
        ),
        expected => panic!("unknown expectation {expected}"),
    }
}

fn child(expected: &str, home: &Path, xdg: Option<&Path>) {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .arg("--exact")
        .arg("default_store_child")
        .env(CHILD, expected)
        .env("HOME", home);
    match xdg {
        Some(path) => {
            command.env("XDG_DATA_HOME", path);
        }
        None => {
            command.env_remove("XDG_DATA_HOME");
        }
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "child failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_default_store_under_an_absolute_home_is_absolute() {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    child("absolute", &std::env::temp_dir(), None);
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    child("refused", &std::env::temp_dir(), None);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_empty_or_relative_default_roots_are_refused_or_ignored() {
    child("refused", Path::new(""), None);
    child("refused", Path::new("relative-home"), None);

    #[cfg(target_os = "linux")]
    {
        child("absolute", &std::env::temp_dir(), Some(Path::new("")));
        child(
            "absolute",
            &std::env::temp_dir(),
            Some(Path::new("relative-data")),
        );
    }
}
