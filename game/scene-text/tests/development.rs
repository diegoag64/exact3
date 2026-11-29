#![allow(unexpected_cfgs)]
#![cfg(any(debug_assertions, exact_game_development))]
use exact_game_core::*;

#[derive(Clone, Copy, Data)]
struct Hour(u8);

#[development_commands]
#[derive(Clone, Copy, Data)]
enum Commands {
    Hour {
        #[hint(0..=23, step = 1, group = "clock")]
        hour: Hour,
    },
    Grow,
    DevFill(#[hint(0..=65536)] u32),
}
struct Empty;
impl Game for Empty {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn finalize_description(d: &mut authoring::Description) {
        d.commands::<Commands>();
    }
}
fn ask(op: &str, path: &str, value: &str) -> String {
    let d = authoring::describe::<Empty, ()>().unwrap();
    let hex: String = d.export().iter().map(|b| format!("{b:02x}")).collect();
    let description = format!("bytes:{hex}");
    let input = format!(
        "{op} {} {} {}\n{description}{path}{value}\n.\n",
        description.len(),
        path.len(),
        value.len()
    );
    let mut output = vec![];
    assert_eq!(
        exact_game_scene_text::resident(input.as_bytes(), &mut output),
        0
    );
    String::from_utf8(output).unwrap()
}

#[test]
fn declaration_generates_controls_and_checker_encodes_or_refuses_fields() {
    let description = ask("describe", "", "");
    assert!(description.contains("\"commands\":["), "{description}");
    assert!(description.contains("\"extent\":[0,23]"), "{description}");
    assert!(description.contains("\"name\":\"Grow\""), "{description}");
    assert!(
        description
            .contains("\"name\":\"DevFill\",\"form\":\"positional\",\"fields\":[{\"name\":\"0\""),
        "{description}"
    );
    let fill = format!("{}/DevFill", <Commands as data::DevelopmentCommands>::NAME);
    let accepted = ask("command", &fill, "4");
    assert!(
        accepted.contains("\"payload\":\"0200000004000000\""),
        "{accepted}"
    );
    let path = format!("{}/Hour", <Commands as data::DevelopmentCommands>::NAME);
    let accepted = ask("command", &path, "{ hour: 18 }");
    assert!(
        accepted.contains("\"payload\":\"0000000012\""),
        "{accepted}"
    );
    for fields in ["{ hour: 24 }", "{ hour: -1 }", "{ hour: 1.5 }", "{}"] {
        let refused = ask("command", &path, fields);
        assert!(refused.contains("\"ok\":false"), "{fields}: {refused}");
    }
}

#[development_commands]
#[derive(Clone, Copy, Data)]
enum Unsupported {
    Toggle {
        #[hint(0..=1)]
        value: bool,
    },
}
#[test]
fn an_extent_on_an_incomparable_command_field_refuses_the_description() {
    struct Invalid;
    impl Game for Invalid {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn finalize_description(d: &mut authoring::Description) {
            d.commands::<Unsupported>();
        }
    }
    let refused = authoring::describe::<Invalid, ()>().unwrap_err();
    assert!(
        refused.contains("extent") && refused.contains("number"),
        "{refused}"
    );
}

#[test]
fn a_numeric_wrapper_keeps_its_command_extent() {
    let path = format!("{}/Hour", <Commands as data::DevelopmentCommands>::NAME);
    let refused = ask("command", &path, "{ hour: 24 }");
    assert!(refused.contains("\"ok\":false"), "{refused}");
}
