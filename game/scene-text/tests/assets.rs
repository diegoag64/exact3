//! A handle-typed value in a scene or a table is written as its path (LLP
//! 1183.006 B2, amending LLP 1183.004 §9): the checker writes the path's hash,
//! eight bytes, and lists each handle with its file and line; the bake refuses
//! one that names no file, at that line, with the nearest path.

use exact_game_asset::{Picture, Sound};
use exact_game_asset_bake::{bake, Inputs, Memo, Named, Seeds};
use exact_game_core::data::fnv1a;
use exact_game_scene_text::{check, Desc};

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

fn desc() -> Desc {
    let d = exact_game_core::authoring::describe::<shown::G, ()>().expect("described");
    Desc::read(&d.export()).expect("it reads")
}

const SCENE: &str = "scene camp\n  entity keeper\n    Shown { picture: \"art/keeper.png\", cry: \"sfx/cry.wav\" }\n";

#[test]
fn a_handle_is_written_as_its_paths_hash_and_listed_with_its_line() {
    let v = check(&desc(), &[("camp.scene".into(), SCENE.into())]);
    assert!(v.diagnostics.is_empty(), "{}", v.report());
    let listed: Vec<_> = v
        .assets
        .iter()
        .map(|h| (h.path.as_str(), h.kind, h.pos.line))
        .collect();
    assert_eq!(listed, [("art/keeper.png", 1, 3), ("sfx/cry.wav", 2, 3)]);
    let row = &v.parts[0].entities[0].components[0].1.bytes;
    let want = [
        Picture::named("art/keeper.png").0,
        Sound::named("sfx/cry.wav").0,
    ];
    assert_eq!(row[..], want.map(u64::to_le_bytes).concat());
    assert_eq!(want[0], fnv1a(b"art/keeper.png"));
}

#[test]
fn a_handle_written_as_a_number_is_refused() {
    let text = SCENE.replace("\"art/keeper.png\"", "5");
    let v = check(&desc(), &[("camp.scene".into(), text)]);
    assert_eq!(v.diagnostics.len(), 1, "{}", v.report());
    assert_eq!(v.diagnostics[0].fault.id, "K-value-kind");
}

#[test]
fn a_handle_that_names_no_file_is_refused_at_its_line() {
    let v = check(&desc(), &[("content/camp.scene".into(), SCENE.into())]);
    let named = (v.assets.iter())
        .map(|h| Named {
            path: h.path.clone(),
            kind: [
                exact_game_asset::Kind::Picture,
                exact_game_asset::Kind::Sound,
            ][h.kind as usize - 1],
            file: h.file.clone(),
            line: h.pos.line,
        })
        .collect();
    let keeper = b"not read: the refusal comes first".to_vec();
    let files = vec![
        ("art/keeper.png".into(), keeper),
        ("sfx/cries.wav".into(), Vec::new()),
    ];
    let inputs = Inputs {
        root: "assets".into(),
        files,
        declared: Vec::new(),
        named,
        hz: 60,
    };
    let refused = bake(&inputs, &Memo::default(), Seeds::default())
        .err()
        .expect("refused");
    assert_eq!(refused.len(), 1, "{refused:?}");
    let r = &refused[0];
    let got = (
        r.fault.id,
        r.file.as_str(),
        r.line,
        r.fault.nearest.as_deref(),
    );
    assert_eq!(
        got,
        ("A-missing", "content/camp.scene", 3, Some("sfx/cries.wav"))
    );
}

/// A WAV of one channel at 8,000 Hz, sixteen bits, of `samples`.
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

/// A game's files in a scratch directory: its description, its content and
/// its assets; and where the command writes.
struct Dirs {
    root: std::path::PathBuf,
}

impl Dirs {
    fn new(tag: &str) -> Dirs {
        let root = std::env::temp_dir().join(format!("scene-check-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["content", "assets/art", "assets/sfx", "out"] {
            std::fs::create_dir_all(root.join(d)).expect("a scratch directory");
        }
        let d = exact_game_core::authoring::describe::<shown::G, ()>().expect("described");
        std::fs::write(root.join("description"), d.export()).unwrap();
        let keeper = include_bytes!("../../asset-bake/tests/files/rgba8.png");
        std::fs::write(root.join("assets/art/keeper.png"), keeper).unwrap();
        std::fs::write(root.join("assets/sfx/cry.wav"), wav(&[1, -1, 2])).unwrap();
        Dirs { root }
    }

    fn put(&self, path: &str, bytes: &[u8]) {
        std::fs::write(self.root.join(path), bytes).unwrap();
    }

    fn args(&self) -> Vec<String> {
        let at = |p: &str| self.root.join(p).display().to_string();
        let args = [
            at("description"),
            at("content"),
            "--bake".into(),
            at("out/bundle"),
        ];
        [
            &args[..],
            &["--assets".into(), at("assets"), at("out/assets")],
        ]
        .concat()
    }

    /// Every file the command wrote, by its path under `out`.
    fn written(&self) -> Vec<(String, Vec<u8>)> {
        fn walk(dir: &std::path::Path, prefix: &str, out: &mut Vec<(String, Vec<u8>)>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let name = format!("{prefix}{}", e.file_name().to_string_lossy());
                match e.path().is_dir() {
                    true => walk(&e.path(), &format!("{name}/"), out),
                    false => out.push((name, std::fs::read(e.path()).unwrap())),
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root.join("out"), "", &mut out);
        out.sort();
        out
    }
}

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Runs the command once to write its outputs, then once more after one pass
/// is made to refuse and the other is given something new to write: the exit
/// code, and whether the first run's outputs are as they were.
fn second_run_refused(
    scene_refuses: bool,
    seed: Option<exact_game_scene_text::Seed>,
) -> (u8, bool) {
    let dirs = Dirs::new(&format!("{scene_refuses}-{}", seed.is_some()));
    dirs.put("content/camp.scene", SCENE.as_bytes());
    assert_eq!(exact_game_scene_text::command(&dirs.args()), 0);
    let before = dirs.written();
    assert!(before.len() > 4, "{} files", before.len());
    let (scene, keeper): (String, &[u8]) = match scene_refuses {
        // The scene refuses; the assets would write a repainted keeper.
        true => (
            SCENE.replace("\"sfx/cry.wav\"", "5"),
            include_bytes!("../../asset-bake/tests/files/greyalpha8.png"),
        ),
        // The scene names a picture that is not there, and would write a new bundle.
        false => (SCENE.replace("keeper.png", "keeper2.png"), &[]),
    };
    dirs.put("content/camp.scene", scene.as_bytes());
    if !keeper.is_empty() {
        dirs.put("assets/art/keeper.png", keeper);
    }
    let args = dirs.args();
    let code = match seed {
        None => exact_game_scene_text::command(&args),
        #[cfg(debug_assertions)]
        Some(seed) => exact_game_scene_text::command_seeded(&args, seed),
        #[cfg(not(debug_assertions))]
        Some(_) => unreachable!("a seed is planted in a development build alone"),
    };
    (code, dirs.written() == before)
}

#[test]
fn the_command_writes_nothing_unless_both_passes_pass() {
    for scene_refuses in [false, true] {
        let got = second_run_refused(scene_refuses, None);
        assert_eq!(got, (1, true), "the scene refuses: {scene_refuses}");
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_each_pass_written_as_it_passes_is_refused() {
    let seed = exact_game_scene_text::Seed::WrittenBeforeChecked;
    for scene_refuses in [false, true] {
        let got = second_run_refused(scene_refuses, Some(seed));
        assert_eq!(got, (1, false), "the scene refuses: {scene_refuses}");
    }
}
