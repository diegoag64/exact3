//! Cargo owns each game's include and environment; the shared core owns neither.
#![cfg(debug_assertions)]
use exact_game_scene_text::{check, look_rust, Desc};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const SOURCE: &str = r#"
use exact_game_core::*;
#[derive(Clone, Copy, Data)]
struct Style { value: u32 }
authored! { Listed { params: [], tables: [], looks: [Style => &["clear"]] } }
struct Picture;
impl Game for Picture {
    type Args = ();
    fn registration() -> Registration { Registration::new() }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn look_bake() -> Result<Option<authoring::LookBake>, data::refusal::Fragment> {
        authoring::look_bake::<Self, Listed>()
    }
    fn view(_: &Read, view: &mut ViewTick) {
        let value = view.look_row::<Style>("clear").value;
        let mut pose = math::Pose::IDENTITY;
        pose.translation.x = value as f32;
        view.camera(Camera::new(pose, Lens::orthographic(12.0)));
    }
}
fn main() {
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    if let Some(path) = std::env::args().nth(1) {
        std::fs::write(path, authoring::describe::<Picture, Listed>().unwrap().export()).unwrap();
        return;
    }
    {
        let mut sim = Sim::new::<Picture>((), 1, Identity::default()).unwrap();
        sim.present(&Settings::default());
        let mut view = View::new(ViewId(0), Size { width: 80.0, height: 60.0 }, 1.0);
        sim.view(&mut view, &Settings::default());
        println!("{}", view.camera().unwrap().0.pose.translation.x as u32);
    }
}
"#;
struct Build {
    root: PathBuf,
    env: Vec<(String, String)>,
}
impl Drop for Build {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
impl Build {
    fn cargo(&self, extra: &[&str]) -> Output {
        Command::new("cargo")
            .args(["build", "--manifest-path"])
            .arg(self.root.join("Cargo.toml"))
            .args(["--workspace", "--message-format=json"])
            .args(extra)
            .envs(self.env.iter().cloned())
            .env("CARGO_BUILD_JOBS", "4")
            .env("CARGO_PROFILE_DEV_DEBUG", "0")
            .env("CARGO_INCREMENTAL", "0")
            .env("CARGO_TARGET_DIR", self.root.join("target"))
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env_remove("RUSTFLAGS")
            .output()
            .unwrap()
    }
    fn run(&self, game: &str, args: &[&Path]) -> Output {
        Command::new(self.root.join("target/debug").join(game))
            .args(args)
            .output()
            .unwrap()
    }
    fn bake(&mut self, game: &str, value: u32) {
        let description = self.root.join(format!("{game}.description"));
        success(self.run(game, &[&description]));
        let desc = Desc::read(&fs::read(description).unwrap()).unwrap();
        let text = format!("looks of Style\n  clear {{ value: {value} }}\n");
        let verdict = check(&desc, &[("look.scene".into(), text)]);
        let rows = self.root.join(format!("{game}.rs"));
        fs::write(&rows, look_rust(&desc, &verdict, game).unwrap()).unwrap();
        let suffix = game.replace('-', "_").to_uppercase();
        for (name, value) in [
            (
                format!("EXACT_LOOK_ROWS_{suffix}"),
                rows.display().to_string(),
            ),
            (
                format!("EXACT_LOOK_DESCRIPTION_{suffix}"),
                desc.digest.to_string(),
            ),
        ] {
            self.env.retain(|(key, _)| *key != name);
            self.env.push((name, value));
        }
    }
}
fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}
fn refused(output: Output, sentence: &str) {
    assert!(!output.status.success(), "seed compiled or ran: {sentence}");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.contains(sentence), "{text}");
}
fn fresh(output: &str, name: &str, expected: bool) {
    let artifact = output
        .lines()
        .find(|line| {
            line.contains(&format!("\"name\":\"{name}\"")) && line.contains("compiler-artifact")
        })
        .expect("Cargo artifact");
    assert!(
        artifact.contains(&format!("\"fresh\":{expected}")),
        "{artifact}"
    );
}
#[test]
fn game_owned_bakes_track_cargo_inputs_and_refuse_foreign_missing_and_stale_files() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/look-build-law");
    let mut build = Build { root, env: vec![] };
    fs::create_dir_all(&build.root).unwrap();
    let core = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../core")
        .canonicalize()
        .unwrap();
    fs::write(
        build.root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"game-a\", \"game-b\", \"quiet\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    for game in ["game-a", "game-b"] {
        fs::create_dir_all(build.root.join(game).join("src")).unwrap();
        fs::write(
            build.root.join(game).join("src/lib.rs"),
            SOURCE.replace("fn main()", "pub fn run()"),
        )
        .unwrap();
        fs::write(
            build.root.join(game).join("src/main.rs"),
            "fn main() { shared_picture::run(); }",
        )
        .unwrap();
        fs::write(build.root.join(game).join("Cargo.toml"), format!("[package]\nname = \"{game}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\nname = \"shared_picture\"\n[dependencies]\nexact-game-core = {{ path = {:?} }}\n", core)).unwrap();
    }
    fs::create_dir_all(build.root.join("quiet/src")).unwrap();
    fs::write(build.root.join("quiet/Cargo.toml"), format!("[package]\nname = \"quiet\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\ncrate-type = [\"cdylib\"]\n[dependencies]\nexact-game-core = {{ path = {core:?} }}\n")).unwrap();
    fs::write(
        build.root.join("quiet/src/lib.rs"),
        r#"
use exact_game_core::*;
struct Quiet;
impl Game for Quiet {
    type Args = ();
    fn registration() -> Registration { Registration::new() }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
#[no_mangle]
pub extern "C" fn draw() -> u64 {
    let mut sim = Sim::new::<Quiet>((), 1, Identity::default()).unwrap();
    sim.present(&Settings::default());
    sim.hash()
}
"#,
    )
    .unwrap();
    success(build.cargo(&[
        "--release",
        "--target",
        "wasm32-unknown-unknown",
        "--exclude",
        "game-a",
        "--exclude",
        "game-b",
    ]));
    let quiet_path = build
        .root
        .join("target/wasm32-unknown-unknown/release/quiet.wasm");
    let quiet = fs::read(&quiet_path).unwrap();
    success(build.cargo(&[]));
    build.bake("game-a", 17);
    build.bake("game-b", 29);
    assert_eq!(
        fs::read(build.root.join("game-a.description")).unwrap(),
        fs::read(build.root.join("game-b.description")).unwrap(),
        "the counterexample has identical descriptions"
    );
    let output = success(build.cargo(&[]));
    fresh(&output, "exact_game_core", true);
    fresh(&output, "game-a", false);
    fresh(&output, "game-b", false);
    assert_eq!(success(build.run("game-a", &[])).trim(), "17");
    assert_eq!(success(build.run("game-b", &[])).trim(), "29");
    let wasm = ["--release", "--target", "wasm32-unknown-unknown"];
    success(build.cargo(&wasm));
    assert_eq!(
        quiet,
        fs::read(&quiet_path).unwrap(),
        "a mixed build changes no no-row module"
    );
    build.bake("game-a", 31);
    let output = success(build.cargo(&[]));
    fresh(&output, "exact_game_core", true);
    fresh(&output, "game-a", false);
    fresh(&output, "game-b", true);
    assert_eq!(success(build.run("game-a", &[])).trim(), "31");
    let output = success(build.cargo(&wasm));
    fresh(&output, "exact_game_core", true);
    fresh(&output, "game-a", false);
    fresh(&output, "game-b", true);
    let own = build.root.join("game-a.rs");
    let saved = fs::read(&own).unwrap();
    build
        .env
        .iter_mut()
        .find(|(key, _)| key == "EXACT_LOOK_ROWS_GAME_A")
        .unwrap()
        .1 = build.root.join("game-b.rs").display().to_string();
    refused(build.cargo(&[]), "look rows name another package");
    build
        .env
        .iter_mut()
        .find(|(key, _)| key == "EXACT_LOOK_ROWS_GAME_A")
        .unwrap()
        .1 = own.display().to_string();
    fs::write(&own, &saved).unwrap();
    let source = build.root.join("game-a/src/lib.rs");
    fs::write(
        &source,
        SOURCE.replace("fn main()", "pub fn run()").replace(
            "struct Style { value: u32 }",
            "struct Style { value: u32, #[data(default)] extra: u32 }",
        ),
    )
    .unwrap();
    success(build.cargo(&[]));
    refused(
        build.run("game-a", &[]),
        "bake the look rows with this build's description",
    );
    let description = build.root.join("new.description");
    success(build.run("game-a", &[&description]));
    let digest = Desc::read(&fs::read(description).unwrap()).unwrap().digest;
    build
        .env
        .iter_mut()
        .find(|(key, _)| key == "EXACT_LOOK_DESCRIPTION_GAME_A")
        .unwrap()
        .1 = digest.to_string();
    refused(build.cargo(&wasm), "look rows name another description");
    fs::write(&source, SOURCE.replace("fn main()", "pub fn run()")).unwrap();
    build.env.clear();
    // Native export remains possible without a bake; the delivery must refuse it.
    refused(
        build.cargo(&wasm),
        "build through the page build or the fixture's entry",
    );
}

#[test]
fn dependent_delivery_cannot_remove_its_games_listing() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/look-dependency-law");
    let build = Build { root, env: vec![] };
    fs::create_dir_all(build.root.join("src")).unwrap();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/look-rows")
        .canonicalize()
        .unwrap();
    fs::write(build.root.join("Cargo.toml"), format!(
        "[workspace]\n[package]\nname = \"dependent-picture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nexact-game-look-rows-fixture = {{ path = {fixture:?} }}\n"
    )).unwrap();
    fs::write(
        build.root.join("src/lib.rs"),
        "pub use exact_game_look_rows_fixture::Picture;\n",
    )
    .unwrap();
    let output = Command::new("cargo")
        .args([
            "check",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "--manifest-path",
        ])
        .arg(build.root.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", build.root.join("target"))
        .env("CARGO_BUILD_JOBS", "4")
        .env("CARGO_PROFILE_DEV_DEBUG", "0")
        .env("CARGO_INCREMENTAL", "0")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("EXACT_LOOK_ROWS_EXACT_GAME_LOOK_ROWS_FIXTURE")
        .output()
        .unwrap();
    refused(
        output,
        "build through the page build or the fixture's entry",
    );
}
