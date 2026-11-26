#![cfg(debug_assertions)]

use exact_game_core::data::decode;
use exact_game_scene::{Bundle, Scenes};

mod shown {
    use exact_game_asset::{Picture, Sound};
    use exact_game_core::*;

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    pub struct Shown {
        pub picture: Picture,
        pub cry: Sound,
    }
    components! { saved: [Shown], }
    pub struct G;
    impl Game for G {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}

const SCENE: &str = "scene camp\n  entity keeper\n    Shown { picture: \"art/keeper.png\", cry: \"sfx/cry.wav\" }\n";

fn wav(samples: &[i16]) -> Vec<u8> {
    let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    let mut fmt = vec![1, 0, 1, 0];
    fmt.extend(8_000u32.to_le_bytes());
    fmt.extend(16_000u32.to_le_bytes());
    fmt.extend([2, 0, 16, 0]);
    let mut body = b"WAVE".to_vec();
    for (id, chunk) in [(b"fmt ", &fmt), (b"data", &data)] {
        body.extend(id);
        body.extend((chunk.len() as u32).to_le_bytes());
        body.extend(chunk);
    }
    [&b"RIFF"[..], &(body.len() as u32).to_le_bytes(), &body].concat()
}

struct Dirs {
    root: std::path::PathBuf,
}

impl Dirs {
    fn new(tag: &str) -> Dirs {
        let root =
            std::env::temp_dir().join(format!("scene-publication-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["content", "assets/art", "assets/sfx", "out"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let desc = exact_game_core::authoring::describe::<shown::G, ()>().unwrap();
        std::fs::write(root.join("description"), desc.export()).unwrap();
        std::fs::write(
            root.join("assets/art/keeper.png"),
            include_bytes!("../../asset-bake/tests/files/rgba8.png"),
        )
        .unwrap();
        std::fs::write(root.join("assets/sfx/cry.wav"), wav(&[1, -1, 2])).unwrap();
        Dirs { root }
    }

    fn put(&self, path: &str, bytes: &[u8]) {
        std::fs::write(self.root.join(path), bytes).unwrap();
    }

    fn scene_args(&self) -> Vec<String> {
        vec![
            self.root.join("description").display().to_string(),
            self.root.join("content").display().to_string(),
            "--bake".into(),
            self.root.join("out/scene").display().to_string(),
        ]
    }
}

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn bare_output_helper() {
    let Some(root) = std::env::var_os("EXACT_BARE_OUTPUT_ROOT") else {
        return;
    };
    let root = std::path::PathBuf::from(root);
    let args = vec![
        root.join("description").display().to_string(),
        root.join("content").display().to_string(),
        "--bake".into(),
        "bundle".into(),
    ];
    let seeded = std::env::var_os("EXACT_BARE_OUTPUT_SEEDED").is_some();
    let code = match seeded {
        true => exact_game_scene_text::command_seeded(
            &args,
            exact_game_scene_text::Seed::EmptyParentAsIs,
        ),
        false => exact_game_scene_text::command(&args),
    };
    assert_eq!(code, if seeded { 2 } else { 0 });
}

fn run_bare_output(tag: &str, seeded: bool) -> std::process::Output {
    let dirs = Dirs::new(tag);
    dirs.put("content/camp.scene", SCENE.as_bytes());
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .current_dir(&dirs.root)
        .arg("--exact")
        .arg("bare_output_helper")
        .arg("--nocapture")
        .env("EXACT_BARE_OUTPUT_ROOT", &dirs.root);
    if seeded {
        command.env("EXACT_BARE_OUTPUT_SEEDED", "1");
    }
    command.output().unwrap()
}

#[test]
fn a_bare_output_name_uses_the_current_directory() {
    let output = run_bare_output("bare-output", false);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn seeded_empty_parent_read_as_it_is_is_refused() {
    let output = run_bare_output("bare-output-seeded", true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn partial_publication_helper() {
    let Some(root) = std::env::var_os("EXACT_PARTIAL_PUBLICATION_ROOT") else {
        return;
    };
    let root = std::path::PathBuf::from(root);
    let args = vec![
        root.join("description").display().to_string(),
        root.join("content").display().to_string(),
        "--bake".into(),
        root.join("out/scene").display().to_string(),
        "--assets".into(),
        root.join("assets").display().to_string(),
        root.join("out").display().to_string(),
    ];
    let second = std::env::var_os("EXACT_PARTIAL_PUBLICATION_SECOND").is_some();
    let mut boundary = 0;
    let code = exact_game_scene_text::command_between(&args, &mut |_| {
        if (!second && boundary == 1) || (second && boundary == 2) {
            let name = if second {
                "scene.keys.part"
            } else {
                "scene.part"
            };
            std::fs::remove_file(root.join("out/.scene.staging").join(name)).unwrap();
        }
        boundary += 1;
    });
    assert_eq!(code, 2);
}

fn run_partial_publication(tag: &str, second: bool) -> (Dirs, [Vec<u8>; 2], std::process::Output) {
    let dirs = Dirs::new(tag);
    dirs.put("content/camp.scene", SCENE.as_bytes());
    assert_eq!(exact_game_scene_text::command(&dirs.scene_args()), 0);
    let before = [
        std::fs::read(dirs.root.join("out/scene")).unwrap(),
        std::fs::read(dirs.root.join("out/scene.keys")).unwrap(),
    ];
    dirs.put(
        "content/camp.scene",
        SCENE
            .replace("entity keeper", "entity keeper_after")
            .as_bytes(),
    );
    dirs.put(
        "assets/art/keeper.png",
        include_bytes!("../../asset-bake/tests/files/greyalpha8.png"),
    );
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .arg("--exact")
        .arg("partial_publication_helper")
        .arg("--nocapture")
        .env("EXACT_PARTIAL_PUBLICATION_ROOT", &dirs.root);
    if second {
        command.env("EXACT_PARTIAL_PUBLICATION_SECOND", "1");
    }
    let output = command.output().unwrap();
    (dirs, before, output)
}

#[test]
fn a_partial_publication_names_what_is_on_disk_and_says_to_bake_again() {
    let (first, before, output) = run_partial_publication("partial-first", false);
    assert!(output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(
        "publication is incomplete: new assets are on disk; the previous scene and keys remain, or there is no scene on a first bake. Bake again."
    ), "{stderr}");
    assert!(first.root.join("out/catalogue").is_file());
    assert_eq!(
        [
            std::fs::read(first.root.join("out/scene")).unwrap(),
            std::fs::read(first.root.join("out/scene.keys")).unwrap(),
        ],
        before
    );

    let (second, before, output) = run_partial_publication("partial-second", true);
    assert!(output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(
        "publication is incomplete: the new scene is on disk with the previous keys, which a reader ignores. Bake again."
    ), "{stderr}");
    let bundle = decode::<Bundle>(&std::fs::read(second.root.join("out/scene")).unwrap()).unwrap();
    let keys = std::fs::read(second.root.join("out/scene.keys")).unwrap();
    assert_ne!(
        std::fs::read(second.root.join("out/scene")).unwrap(),
        before[0]
    );
    assert_eq!(keys, before[1]);
    assert!(!Scenes::new(bundle).name_keys(&keys));
}
