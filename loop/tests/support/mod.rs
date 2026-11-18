//! Fixture Cargo state lives with the fixture, and tool lookup uses the build's Rust pin.
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
};

fn cargo_home(root: &Path) -> PathBuf {
    root.join("target/fixture-cargo-home")
}

pub fn isolate_cargo(root: &Path) {
    std::fs::create_dir_all(cargo_home(root)).expect("create fixture Cargo home");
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
    for key in ["PATH", "HOME", "RUSTUP_HOME", "DEVELOPER_DIR"] {
        visits += 1;
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
            visits += 1;
        }
    }
    visits += 1;
    if let Some(home) =
        fixture_home.map(PathBuf::into_os_string).or_else(|| std::env::var_os("CARGO_HOME"))
    {
        command.env("CARGO_HOME", home);
        visits += 1;
    }
    command.env("CARGO_INCREMENTAL", "0").env("CARGO_BUILD_JOBS", "6");
    visits += 2;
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
