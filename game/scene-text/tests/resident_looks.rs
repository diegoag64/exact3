//! A resident edit, projection and bake use the same look rows as a delivery.
use exact_game_core::{authoring::describe, data::encode, *};
use exact_game_scene_text::{check, look_part, resident, rewrite, value_at, Desc};

#[derive(Clone, Copy, Default, Data)]
struct Light {
    #[hint(0.0..=8.0, step = 0.1, group = "sun")]
    sun: f32,
    #[hint(colour, group = "sun")]
    colour: [f32; 3],
    #[data(default)]
    haze: f32,
}
#[derive(Clone, Copy, Data)]
struct Rule {
    count: u32,
}
authored! { Listed { params: [], tables: [Rule], looks: [Light => &["clear"]] } }
mod sim {
    use exact_game_core::*;
    #[derive(Clone, Copy, Data)]
    #[data(name = "SimulationRow")]
    pub struct T {
        pub n: u32,
    }
}
mod art {
    use exact_game_core::*;
    #[derive(Clone, Copy, Data)]
    #[data(name = "PictureRow")]
    pub struct T {
        pub n: u32,
    }
}
authored! { SharedSpelling { params: [], tables: [sim::T], looks: [art::T] } }
struct Picture;
impl Game for Picture {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
const TEXT: &str = "// kept\nlooks of Light\n  clear { sun: 3.4, colour: [1, 0.5, 0] }\n\ntable of Rule\n  one { count: 4 }\n";
fn description() -> Desc {
    Desc::read(&describe::<Picture, Listed>().unwrap().export()).unwrap()
}
fn files(text: &str) -> Vec<(String, String)> {
    vec![("picture.scene".into(), text.into())]
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn ask(op: &str, text: &str, path: &str, value: Option<&str>) -> String {
    let description = format!(
        "bytes:{}",
        hex(&describe::<Picture, Listed>().unwrap().export())
    );
    let chunks = [
        description.as_str(),
        path,
        value.unwrap_or(""),
        "picture.scene",
        text,
    ];
    let lengths = chunks
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if i == 2 && value.is_none() {
                "-".into()
            } else {
                s.len().to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let input = format!("{op} {lengths}\n{}\n.\n", chunks.concat());
    let mut out = Vec::new();
    assert_eq!(resident(input.as_bytes(), &mut out), 0);
    String::from_utf8(out).unwrap()
}
#[test]
fn look_and_table_paths_rewrite_insert_and_project() {
    let desc = description();
    for (path, value) in [
        ("Light/clear/sun", "7"),
        ("Light/clear/haze", "0.2"),
        ("Rule/one/count", "5"),
    ] {
        let done = rewrite(&desc, &files(TEXT), path, value).unwrap();
        assert_eq!(
            value_at(&files(&done.text), path).unwrap().1.as_deref(),
            Some(value)
        );
        assert_eq!(&TEXT[..done.span.0], &done.text[..done.span.0]);
        assert!(done.text.ends_with(&TEXT[done.span.1..]));
        let inspected = ask("inspect", &done.text, "", None);
        assert!(
            inspected.contains(&format!("\"path\":\"{path}\"")),
            "{inspected}"
        );
    }
}
#[test]
fn resident_publishes_the_look_part_and_its_digest() {
    let desc = description();
    let part = look_part(&desc, &check(&desc, &files(TEXT))).unwrap();
    let answer = ask("bake", TEXT, "", None);
    assert!(
        answer.contains(&format!("\"part\":\"{}\"", hex(&encode(&part)))),
        "{answer}"
    );
    assert!(
        answer.contains(&format!("\"digest\":\"{:#018x}\"", part.digest())),
        "{answer}"
    );
    let answer = ask("edit", TEXT, "Light/clear/sun", Some("7"));
    assert!(answer.contains("\"ok\":true"), "{answer}");
}
#[test]
fn resident_describes_hints_from_the_description() {
    let answer = ask("describe", TEXT, "", None);
    assert!(answer.contains("\"type\":\"Light\""), "{answer}");
    assert!(
        answer
            .contains("\"hints\":{\"extent\":[0,8],\"step\":0.1,\"group\":\"sun\",\"kind\":null}"),
        "{answer}"
    );
    assert!(answer.contains("\"kind\":\"colour\""), "{answer}");
}
#[test]
fn a_removed_declared_key_refuses_without_ending_the_checker() {
    let answer = ask("bake", "table of Rule\n  one { count: 4 }\n", "", None);
    assert!(
        answer.contains("\"ok\":false") && answer.contains("clear"),
        "{answer}"
    );
    assert!(ask("bake", TEXT, "", None).contains("\"ok\":true"));
}
#[test]
#[cfg(debug_assertions)]
fn seeded_world_bundle_is_refused_as_a_look_part() {
    let desc = description();
    let bundle = exact_game_scene_text::bake(&desc, &check(&desc, &files(TEXT))).unwrap();
    assert!(LookPart::decode(&encode(&bundle)).is_err());
}

#[test]
fn export_required_description() {
    if let Ok(path) = std::env::var("TUNE_REQUIRED") {
        std::fs::write(path, describe::<Picture, Listed>().unwrap().export()).unwrap();
    }
    if let Ok(path) = std::env::var("TUNE_SHARED_SPELLING") {
        std::fs::write(
            path,
            describe::<Picture, SharedSpelling>().unwrap().export(),
        )
        .unwrap();
    }
    if let Ok(path) = std::env::var("TUNE_SHARED_TYPE") {
        let mut description = describe::<Picture, SharedSpelling>().unwrap();
        let table = description
            .tools
            .iter()
            .find(|t| t.role == authoring::Role::Row)
            .unwrap()
            .clone();
        let look = description
            .tools
            .iter_mut()
            .find(|t| t.role == authoring::Role::Look)
            .unwrap();
        look.node = table.node;
        look.path = table.path;
        std::fs::write(path, description.export()).unwrap();
    }
}
