//! The generated module and the host transport contain the same canonical rows.
use exact_game_core::{authoring::describe, *};
use exact_game_scene_text::{check, look_part, look_rust, Desc};
use std::{fs, process::Command};
#[derive(Clone, Copy, Data)]
struct Tint {
    value: u32,
}
authored! { Listed { params: [], tables: [], looks: [Tint] } }
struct Picture;
impl Game for Picture {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
fn acceptance(seed: bool) {
    let desc = Desc::read(&describe::<Picture, Listed>().unwrap().export()).unwrap();
    let verdict = check(
        &desc,
        &[(
            "picture.scene".into(),
            "looks of Tint\n  blue { value: 17 }\n  green { value: 29 }\n".into(),
        )],
    );
    let part = look_part(&desc, &verdict).unwrap();
    let mut source = look_rust(&desc, &verdict, "fixture").unwrap();
    if seed {
        let before = format!("{:?}", part.rows[0].bytes);
        let mut bytes = part.rows[0].bytes.clone();
        *bytes.last_mut().unwrap() ^= 1;
        source = source.replacen(&before, &format!("{bytes:?}"), 1);
    }
    let target = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("look_constants_{}", u8::from(seed)));
    let file = target.with_extension("rs");
    fs::write(&file, format!("fn main() {{ let bake: (&str, u64, &[(u64,u64,&[u8])]) = {source}; for (ty,key,bytes) in bake.2 {{ println!(\"{{ty}}:{{key}}:{{bytes:?}}\"); }} }}")).unwrap();
    assert!(Command::new("rustc")
        .arg(&file)
        .arg("-o")
        .arg(&target)
        .status()
        .unwrap()
        .success());
    let output = Command::new(&target).output().unwrap();
    fs::remove_file(file).unwrap();
    fs::remove_file(target).unwrap();
    let rows = part.rows;
    let expected = rows
        .iter()
        .map(|r| format!("{}:{}:{:?}\n", r.row, r.key, r.bytes))
        .collect::<String>();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
}
#[test]
fn generated_constants_equal_the_parts_canonical_rows() {
    acceptance(false);
}
#[test]
#[cfg(debug_assertions)]
fn seeded_changed_constant_is_refused() {
    assert!(std::panic::catch_unwind(|| acceptance(true)).is_err());
}
