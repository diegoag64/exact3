#![cfg(debug_assertions)]

use exact_game_core::*;
mod a {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    pub struct Pair {
        #[data(tag = 1)]
        pub x: u8,
        #[data(tag = 0)]
        pub y: u32,
    }
}
mod b {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    pub struct Pair {
        #[data(tag = 0)]
        pub y: u32,
        #[data(tag = 1)]
        pub x: u8,
    }
}
#[derive(Clone, Copy, Default, Data)]
struct Args {
    left: a::Pair,
    right: b::Pair,
}
struct Build;
impl Game for Build {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &Args) {}
    fn tick(_: &mut World, _: &Input, _: &Args) {}
}
#[test]
fn conflicting_nested_record_layouts_are_refused_before_setup() {
    let error = Sim::new::<Build>(Args::default(), 0, Identity::default()).err();
    assert!(error.is_some(), "ambiguous Pair names registered");
    let text = error.unwrap().to_string();
    assert!(
        text.contains("Pair") && text.contains("data(name"),
        "{text}"
    );
}

mod same {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    pub struct Pair {
        #[data(tag = 1)]
        pub x: u8,
        #[data(tag = 0)]
        pub y: u32,
    }
}
#[derive(Clone, Copy, Default, Data)]
struct Aliases {
    left: a::Pair,
    right: same::Pair,
}
struct Unambiguous;
impl Game for Unambiguous {
    type Args = Aliases;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &Aliases) {}
    fn tick(_: &mut World, _: &Input, _: &Aliases) {}
}
#[test]
fn equal_names_and_layouts_are_one_wire_record() {
    let sim = Sim::new::<Unambiguous>(Aliases::default(), 0, Identity::default()).unwrap();
    assert_eq!(
        Sim::load::<Unambiguous>(&sim.save()).unwrap().save(),
        sim.save()
    );
}
