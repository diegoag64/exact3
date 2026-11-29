#![allow(unexpected_cfgs)]
use exact_game_core::*;

#[derive(Clone, Copy, Default, Data)]
struct DefaultHour(u8);
#[derive(Clone, Copy, Default, Data)]
struct Config {
    #[data(default)]
    #[hint(1..=23)]
    hour: DefaultHour,
}
#[derive(Clone, Copy, Default, Data)]
struct Nested {
    #[data(default)]
    config: Config,
}
#[development_commands]
#[derive(Clone, Copy, Data)]
enum DefaultCommands {
    Set(Config),
    Nested(Nested),
}
struct Defaults;
impl Game for Defaults {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn finalize_description(d: &mut authoring::Description) {
        d.commands::<DefaultCommands>();
    }
}

#[test]
#[cfg(debug_assertions)]
fn a_default_outside_its_command_extent_refuses_the_description() {
    let refused = authoring::describe::<Defaults, ()>().unwrap_err();
    for text in ["hour", "default", "0", "1..=23"] {
        assert!(refused.contains(text), "{refused}");
    }
}

#[test]
#[cfg(debug_assertions)]
fn a_nested_default_outside_its_command_extent_refuses_an_import() {
    let mut d = authoring::Description::unchecked::<Defaults, ()>().unwrap();
    d.commands::<DefaultCommands>();
    // The nested record's own default is valid, while its containing field defaults to zero.
    for node in &mut d.nodes {
        if let authoring::Node::Record(_, _, _, members) = node {
            for member in members.iter_mut().filter(|m| m.name == "hour") {
                member.default = vec![1];
            }
        }
    }
    let hex: String = d.export().iter().map(|b| format!("{b:02x}")).collect();
    println!("invalid-default-description {hex}");
    let refused = crate::Desc::read(&d.export()).err().unwrap();
    let text = refused.message;
    for word in ["config", "hour", "default", "0", "1..=23"] {
        assert!(text.contains(word), "{text}");
    }
}

#[test]
fn defaulted_command_payload_is_checked_before_it_is_queued() {
    let mut d = authoring::Description::unchecked::<Defaults, ()>().unwrap();
    d.commands::<DefaultCommands>();
    for node in &mut d.nodes {
        if let authoring::Node::Record(_, _, _, members) = node {
            for member in members
                .iter_mut()
                .filter(|m| matches!(m.name.as_str(), "hour" | "config"))
            {
                member.default = vec![1];
            }
        }
    }
    let mut desc = crate::Desc::read(&d.export()).unwrap();
    for name in ["Set", "Nested"] {
        let path = format!(
            "{}/{name}",
            <DefaultCommands as data::DevelopmentCommands>::NAME
        );
        assert!(super::command(&desc, &path, "{}").contains("\"ok\":true"));
    }
    // A stale endpoint must check the payload even after its description was accepted.
    for node in &mut desc.description.nodes {
        if let authoring::Node::Record(_, _, _, members) = node {
            for member in members
                .iter_mut()
                .filter(|m| matches!(m.name.as_str(), "hour" | "config"))
            {
                member.default = vec![0];
            }
        }
    }
    for name in ["Set", "Nested"] {
        let path = format!(
            "{}/{name}",
            <DefaultCommands as data::DevelopmentCommands>::NAME
        );
        let answer = super::command(&desc, &path, "{}");
        assert!(answer.contains("\"ok\":false"), "{answer}");
        assert!(
            answer.contains("hour") && answer.contains("extent") && answer.contains("1..=23"),
            "{answer}"
        );
    }
}
