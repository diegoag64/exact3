//! Fixture Cargo state lives with the fixture, and tool lookup uses the build's Rust pin.
use std::{
    ffi::OsStr,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
};

pub fn cargo_home(root: &Path) -> PathBuf {
    root.join("target/fixture-cargo-home")
}

fn tool_home(variable: &str, default: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(default)))
}

pub fn isolate_cargo(root: &Path) {
    let cargo = cargo_home(root);
    std::fs::create_dir_all(&cargo).expect("create fixture Cargo home");
    if let Some(toolchains) = tool_home("RUSTUP_HOME", ".rustup")
        .map(|home| home.join("toolchains"))
        .filter(|path| path.is_dir())
    {
        let rustup = cargo.join("rustup");
        std::fs::create_dir_all(&rustup).expect("create fixture rustup home");
        symlink(toolchains, rustup.join("toolchains")).expect("link installed toolchains");
    }
}

#[allow(dead_code)]
pub fn link_registry(root: &Path) -> std::io::Result<()> {
    let source = tool_home("CARGO_HOME", ".cargo")
        .ok_or_else(|| std::io::Error::other("fixture needs a populated offline Cargo registry"))?;
    let registry = cargo_home(root).join("registry");
    std::fs::create_dir_all(&registry)?;
    // Offline Cargo reads the index and archives. It extracts sources under its own lock.
    for name in ["index", "cache"] {
        symlink(source.join("registry").join(name), registry.join(name))?;
    }
    let git_db = source.join("git").join("db");
    if git_db.is_dir() {
        let git = cargo_home(root).join("git");
        std::fs::create_dir_all(&git)?;
        symlink(git_db, git.join("db"))?;
    }
    Ok(())
}

pub fn prepare(command: &mut Command) -> usize {
    let mut visits = 0;
    let declared: Vec<_> = command
        .get_envs()
        .map(|(key, value)| {
            visits += 1;
            (key.to_owned(), value.map(|v| v.to_owned()))
        })
        .collect();
    let fixture_home =
        command.get_current_dir().into_iter().flat_map(Path::ancestors).find_map(|root| {
            visits += 1;
            let home = cargo_home(root);
            home.is_dir().then_some(home)
        });
    command.env_clear();
    for key in ["PATH", "HOME", "TMPDIR", "DEVELOPER_DIR"] {
        visits += 1;
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
            visits += 1;
        }
    }
    visits += 3;
    if let Some(home) = fixture_home.as_ref() {
        command.env("CARGO_HOME", home).env("CARGO_NET_OFFLINE", "true");
        visits += 2;
    } else if let Some(home) = std::env::var_os("CARGO_HOME") {
        command.env("CARGO_HOME", home);
        visits += 1;
    }
    if let Some(rustup) = fixture_home.map(|home| home.join("rustup")).filter(|path| path.is_dir())
    {
        command.env("RUSTUP_HOME", rustup);
        visits += 1;
    } else if let Some(home) = std::env::var_os("RUSTUP_HOME") {
        command.env("RUSTUP_HOME", home);
        visits += 1;
    }
    command
        .env("CARGO_INCREMENTAL", "0")
        .env("CARGO_BUILD_JOBS", "6")
        .env("CARGO_CACHE_AUTO_CLEAN_FREQUENCY", "never")
        .env("RUSTUP_AUTO_INSTALL", "0");
    visits += 4;
    if let Some(pin) = option_env!("RUSTUP_TOOLCHAIN") {
        command.env("RUSTUP_TOOLCHAIN", pin);
        visits += 1;
    }
    for (key, value) in declared {
        visits += 1;
        if let Some(value) = value {
            command.env(key, value);
        } else {
            command.env_remove(key);
        }
    }
    visits
}

pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    prepare(&mut command);
    command
}

pub fn command_in(program: impl AsRef<OsStr>, directory: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(directory);
    prepare(&mut command);
    command
}
