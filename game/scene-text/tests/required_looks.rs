//! A game's declared reads must exist before either look output is written.
use exact_game_core::{authoring::describe, *};
use exact_game_scene_text::{check, look_part, look_rust, Desc};

#[derive(Clone, Copy, Data)]
struct Tint {
    value: u32,
}
const KEYS: &[&str] = &["blue", "green"];
authored! { Listed { params: [], tables: [], looks: [Tint => KEYS] } }
struct Picture;
impl Game for Picture {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn acceptance(omit_requirements: bool) {
    let mut description = describe::<Picture, Listed>().unwrap();
    if omit_requirements {
        description
            .tools
            .retain(|t| t.role != authoring::Role::LookKey);
    }
    let desc = Desc::read(&description.export()).unwrap();
    for text in ["", "looks of Tint\n  blue { value: 17 }\n"] {
        let verdict = check(&desc, &[("picture.scene".into(), text.into())]);
        let key = if text.is_empty() { "blue" } else { "green" };
        for refusal in [
            look_part(&desc, &verdict).err(),
            look_rust(&desc, &verdict, "fixture").err(),
        ] {
            let refusal = refusal.expect("a missing declared read must refuse the bake");
            assert!(
                refusal.contains("Tint") && refusal.contains(key),
                "{refusal}"
            );
        }
    }
    let verdict = check(
        &desc,
        &[(
            "picture.scene".into(),
            "looks of Tint\n  blue { value: 17 }\n  green { value: 29 }\n".into(),
        )],
    );
    assert_eq!(look_part(&desc, &verdict).unwrap().rows.len(), 2);
    assert!(look_rust(&desc, &verdict, "fixture").is_ok());
}

#[test]
fn both_bakes_refuse_a_missing_declared_read_by_type_and_key() {
    acceptance(false);
}

#[test]
fn a_colliding_spelling_does_not_supply_the_declared_key() {
    #[derive(Clone, Copy, Data)]
    struct Collision {
        value: u32,
    }
    authored! { CollisionList { params: [], tables: [], looks: [Collision => &["k123e9a837ed6c9ad"]] } }
    let desc = Desc::read(&describe::<Picture, CollisionList>().unwrap().export()).unwrap();
    let verdict = check(
        &desc,
        &[(
            "picture.scene".into(),
            "looks of Collision\n  k20f3c45db681bbef { value: 1 }\n".into(),
        )],
    );
    let refusal = look_rust(&desc, &verdict, "fixture").unwrap_err();
    assert!(
        refusal.contains("Collision") && refusal.contains("k123e9a837ed6c9ad"),
        "{refusal}"
    );
}

#[test]
fn a_missing_key_leaves_every_build_output_unwritten() {
    let root = std::env::temp_dir().join(format!("required-looks-{}", std::process::id()));
    std::fs::create_dir_all(root.join("content")).unwrap();
    let description = root.join("description");
    std::fs::write(
        &description,
        describe::<Picture, Listed>().unwrap().export(),
    )
    .unwrap();
    let args = [
        "description",
        "content",
        "--bake",
        "bundle",
        "--looks",
        "part",
        "--look-package",
        "fixture",
        "--look-rust",
        "rows.rs",
    ];
    let args: Vec<String> = args
        .iter()
        .map(|s| {
            if s.starts_with("--") {
                (*s).into()
            } else {
                root.join(s).to_str().unwrap().into()
            }
        })
        .collect();
    assert_ne!(exact_game_scene_text::command(&args), 0);
    for output in ["bundle", "bundle.keys", "part", "rows.rs"] {
        assert!(
            !root.join(output).exists(),
            "the refused build wrote {output}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
#[cfg(debug_assertions)]
fn seeded_omitted_key_requirements_are_refused() {
    assert!(std::panic::catch_unwind(|| acceptance(true)).is_err());
}
