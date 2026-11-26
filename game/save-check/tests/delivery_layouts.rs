use exact_game_core::*;

mod stable {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    pub struct Pair {
        #[data(tag = 0)]
        pub x: u8,
        #[data(tag = 1)]
        pub y: u8,
    }
}
mod configured {
    use super::*;
    #[cfg(debug_assertions)]
    #[derive(Clone, Copy, Default, Data)]
    pub struct Pair {
        #[data(tag = 0)]
        pub x: u8,
        #[data(tag = 1)]
        pub y: u8,
    }
    #[cfg(not(debug_assertions))]
    #[derive(Clone, Copy, Default, Data)]
    pub struct Pair {
        #[data(tag = 1)]
        pub y: u8,
        #[data(tag = 0)]
        pub x: u8,
    }
}
#[derive(Clone, Copy, Default, Data)]
struct Args {
    left: stable::Pair,
    right: configured::Pair,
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
fn a_native_description_checks_the_layouts_of_its_configuration() {
    let description = std::panic::catch_unwind(Sim::describe::<Build>);
    assert_eq!(
        description.is_ok(),
        cfg!(debug_assertions),
        "a delivery-only conflicting layout escaped the native description"
    );
}
