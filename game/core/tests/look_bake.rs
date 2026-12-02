//! A game's listing supplies its own bake, checked before any presentation.
// Every case builds an authoring description or lends rows from the host.
#![cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
use exact_game_core::{
    authoring::{self, Authored, Listing, LookBake},
    *,
};

macro_rules! picture {
    ($module:ident, $value:expr) => {
        mod $module {
            use super::*;
            #[derive(Clone, Copy, Data)]
            pub struct Style {
                pub value: u32,
            }
            #[derive(Clone, Copy, PartialEq)]
            pub struct Drawn(pub u32);
            components! { looks: [Drawn] }
            authored! { Types { params: [], tables: [], looks: [Style => &["clear"]] } }
            pub struct Listed;
            impl Authored for Listed {
                fn list(to: &mut impl Listing) {
                    Types::list(to);
                }
                fn bake() -> Option<LookBake> {
                    Some(LookBake::new(
                        authoring::describe::<Picture, Types>().unwrap().digest(),
                        Box::leak(
                            vec![(
                                data::fnv1a(b"Style"),
                                data::fnv1a(b"clear"),
                                &*Box::leak(
                                    data::encode(&Style { value: $value }).into_boxed_slice(),
                                ),
                            )]
                            .into_boxed_slice(),
                        ),
                    ))
                }
            }
            pub struct Picture;
            impl Game for Picture {
                type Args = ();
                fn registration() -> Registration {
                    Registration::new().list(list())
                }
                fn setup(_: &mut World, _: &()) {}
                fn tick(_: &mut World, _: &Input, _: &()) {}
                fn look_bake() -> Result<Option<LookBake>, data::refusal::Fragment> {
                    authoring::look_bake::<Self, Listed>()
                }
                fn present(_: &Read, p: &mut Present, _: &Settings) {
                    p.global(|out| {
                        let value = out.look_row::<Style>("clear").value;
                        out.instance("clear").look(Drawn(value));
                    });
                }
                fn view(_: &Read, view: &mut ViewTick) {
                    assert_eq!(view.look_row::<Style>("clear").value, $value);
                }
            }
        }
    };
}
picture!(first, 17);
picture!(second, 29);
#[test]
fn two_games_with_the_same_type_and_key_draw_their_own_rows() {
    let mut first = Sim::new::<first::Picture>((), 1, Identity::default()).unwrap();
    let mut second = Sim::new::<second::Picture>((), 1, Identity::default()).unwrap();
    first.present(&Settings::default());
    second.present(&Settings::default());
    for sim in [&first, &second] {
        let mut view = View::new(
            ViewId(0),
            Size {
                width: 80.0,
                height: 60.0,
            },
            1.0,
        );
        sim.view(&mut view, &Settings::default());
    }
    assert_eq!(
        first
            .looks()
            .instances::<first::Drawn>()
            .next()
            .unwrap()
            .1
             .0,
        17
    );
    assert_eq!(
        second
            .looks()
            .instances::<second::Drawn>()
            .next()
            .unwrap()
            .1
             .0,
        29
    );
}

#[derive(Clone, Copy, Data)]
struct Extra {
    value: u32,
}
authored! { Declared { params: [], tables: [], looks: [Extra => &["clear"]] } }
struct Undeclared;
impl Game for Undeclared {
    type Args = ();
    fn registration() -> Registration {
        first::Picture::registration()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, p: &mut Present, settings: &Settings) {
        p.global(|out| {
            out.instance("clear")
                .look(first::Drawn(if settings.dark { 99 } else { 77 }));
            let row = out.look_row::<Extra>(if settings.dark { "written" } else { "clear" });
            out.instance("other").look(first::Drawn(row.value));
        });
    }
}
#[test]
fn an_undeclared_written_key_is_a_typed_refusal_before_publication() {
    let mut sim = Sim::new::<Undeclared>((), 1, Identity::default()).unwrap();
    let mut rows = LookRows::default();
    rows.set("clear", Extra { value: 17 });
    rows.set("written", Extra { value: 29 });
    sim.lend_look_rows(std::rc::Rc::new(rows));
    sim.present(&Settings::default());
    let before = sim.looks().serial();
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sim.present(&Settings {
            dark: true,
            ..Settings::default()
        });
    }))
    .unwrap_err();
    let refused = failure
        .downcast_ref::<data::refusal::Fragment>()
        .expect("typed look refusal");
    assert_eq!(refused.data.code, "E0751");
    assert!(
        refused.to_string().contains("Extra")
            && refused.to_string().contains("written")
            && refused.to_string().contains("looks:")
    );
    assert_eq!(sim.looks().serial(), before, "no partial publication");
    assert_eq!(
        sim.looks()
            .instances::<first::Drawn>()
            .map(|(_, value)| value.0)
            .collect::<Vec<_>>(),
        [77, 17]
    );
    sim.present(&Settings::default());
}

struct Finalized;
fn with_asset(mut description: authoring::Description) -> authoring::Description {
    description.declare(&[authoring::Declared {
        name: "picture",
        kind: 1,
        code: false,
        path: "picture.png",
        facts: &[],
        file: "picture.rs",
        line: 1,
    }]);
    description
}
impl Authored for Finalized {
    fn list(_: &mut impl Listing) {}
    fn bake() -> Option<LookBake> {
        Some(LookBake::new(
            authoring::describe::<AssetGame, ()>().unwrap().digest(),
            &[],
        ))
    }
}
struct AssetGame;
impl Game for AssetGame {
    fn finalize_description(description: &mut authoring::Description) {
        *description = with_asset(description.clone());
    }
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn look_bake() -> Result<Option<LookBake>, data::refusal::Fragment> {
        authoring::look_bake::<Self, Finalized>()
    }
}
#[test]
fn finalized_assets_use_the_same_description_at_export_and_session_creation() {
    Sim::new::<AssetGame>((), 1, Identity::default()).unwrap();
}

#[test]
#[cfg(debug_assertions)]
fn seeded_asset_omitted_from_export_is_refused_at_session_creation() {
    struct MissingAsset;
    impl Game for MissingAsset {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn look_bake() -> Result<Option<LookBake>, data::refusal::Fragment> {
            authoring::look_bake::<Self, Finalized>()
        }
    }
    let error = Sim::new::<MissingAsset>((), 1, Identity::default())
        .err()
        .unwrap();
    let SimError::InitialContent(refusal) = error else {
        panic!("{error}")
    };
    assert_eq!(refusal.data.code, "E0752");
}
