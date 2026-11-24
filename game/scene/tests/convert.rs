//! Conversion and validation (LLP 1183.004 K32; §8 lane 2b), each case the
//! smallest a review found: a parameter of a refined type, a field added with no
//! default wholly under a hole, two adjacent holes whose fields were reordered,
//! a type that is both a saved column and a listed row type, and a row whose
//! bytes are not canonical. Each `seeded_` test is a resolve broken on purpose
//! that a case here refuses.

mod common;

use common::{baked, resolver};
use exact_game_core::data::{self, encode, fnv1a, DecodeError, Named, Reader, Shape, Writer};
use exact_game_core::{Data, Entity, Game};
use exact_game_scene::{Bundle, Scenes, Source};

/// A count that refuses zero: its shape is a `u32`'s, and its decoder refuses
/// what a `u32` holds and it does not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Positive(pub u32);

impl Default for Positive {
    fn default() -> Positive {
        Positive(1)
    }
}

impl Data for Positive {
    fn encode(&self, w: &mut Writer) {
        w.u32(self.0);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        let at = r.position();
        match r.u32()? {
            0 => Err(DecodeError::Invalid {
                at,
                what: "a count above zero",
            }),
            n => Ok(Positive(n)),
        }
    }
    fn shape() -> Shape {
        Shape::U32
    }
}

impl data::SavedField for Positive {
    const INLINE: bool = true;
}

macro_rules! build {
    ($m:ident { $($def:item)* }) => {
        pub mod $m {
            #![allow(dead_code)]
            use super::Positive;
            use exact_game_core::authoring::{self, Listing};
            use exact_game_core::{components, Data, Entity, Game, Input, Registration, World};
            use exact_game_scene::Scenes;
            #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
            #[data(name = "convert.Gp")]
            pub struct Gp { pub level: Positive }
            #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
            #[data(name = "convert.Config")]
            pub struct Config { pub scale: f32 }
            $($def)*
            components! { saved: [Gauge, Link, Config], }
            pub struct Authored;
            impl authoring::Authored for Authored {
                fn list(to: &mut impl Listing) {
                    to.params(Gp::default);
                    to.rows::<Config>();
                }
            }
            pub struct G<const SEED: u8 = 0>;
            impl<const SEED: u8> Game for G<SEED> {
                type Args = ();
                fn registration() -> Registration {
                    Registration::new()
                        .list(list())
                        .list(exact_game_scene::list())
                        .supplied::<Scenes>(super::resolver::<Authored, SEED>())
                }
                fn setup(_: &mut World, _: &()) {}
                fn tick(_: &mut World, _: &Input, _: &()) {}
            }
        }
    };
}

build!(one {
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "convert.Gauge")]
    pub struct Gauge { pub level: Positive, pub size: u8 }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "convert.Link")]
    pub struct Link { pub a: Entity, pub b: Entity }
});

// A defaulted field added to `Gauge`, and `Link`'s two fields reordered with
// their tags kept.
build!(two {
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "convert.Gauge")]
    pub struct Gauge { pub level: Positive, pub size: u8, #[data(default)] pub extra: u16 }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "convert.Link")]
    pub struct Link { #[data(tag = 1)] pub b: Entity, #[data(tag = 0)] pub a: Entity }
});

type Resolve = fn(
    Scenes,
    &exact_game_core::Registration,
) -> Result<Scenes, exact_game_core::data::refusal::Fragment>;

fn under<G: Game>(bundle: &Bundle, resolve: Resolve) -> Result<Scenes, String> {
    resolve(Scenes::new(bundle.clone()), &G::registration()).map_err(|e| e.to_string())
}

fn entity(n: u32) -> Entity {
    Entity {
        index: 100 + n,
        generation: 7,
    }
}

/// A row of a part, its holes filled with each node's entity and the parameter
/// record's fields.
fn row(scenes: &Scenes, name: &str, row: usize, params: &[u8], spans: &[(u32, usize)]) -> Vec<u8> {
    let part = scenes.part(fnv1a(name.as_bytes())).expect("a part");
    let mut w = Writer::new();
    scenes.assemble(part, row, &mut w, |source, w| match source {
        Source::Node(n) => entity(n).encode(w),
        Source::Root => entity(999).encode(w),
        Source::Param(tag) => {
            let at = spans.iter().position(|s| s.0 == tag).expect("a field");
            let end = spans.get(at + 1).map_or(params.len(), |s| s.1);
            w.raw(&params[spans[at].1..end]);
        }
    });
    w.into_bytes()
}

const GAUGE: &str = "
prefab gauge(Gp)
  entity
    Gauge { level: $level, size: 2 }
";

fn refined(resolve: Resolve) {
    let bundle = baked::<one::G, one::Authored>(GAUGE);
    let scenes = under::<two::G>(&bundle, resolve).expect("a refined parameter resolves");
    let params = encode(&one::Gp { level: Positive(5) });
    let expected = two::Gauge {
        level: Positive(5),
        size: 2,
        extra: 0,
    };
    assert_eq!(
        row(&scenes, "gauge", 0, &params, &[(0, 0)]),
        encode(&expected)
    );
}

#[test]
fn a_parameter_of_a_refined_type_resolves_without_its_least_value() {
    refined(exact_game_scene::resolve::<two::Authored>);
}

/// Seed: each parameter hole filled with zeros, the least value of its shape.
#[cfg(debug_assertions)]
#[test]
fn seeded_a_hole_filled_with_its_least_value_is_refused() {
    let refused = std::panic::catch_unwind(|| refined(resolver::<two::Authored, 7>()));
    assert!(refused.is_err());
}

/// The probe build's prefab with `Inner` wholly under a hole, resolved where
/// `Inner` gained a field with no default.
const INNER: &str = "
prefab lamp(Lit)
  entity
    Spot { inner: $inner, level: 1, target: none }
";

fn under_a_hole(resolve: Resolve) {
    use common::{a, undefaulted};
    let bundle = baked::<a::G, a::Authored>(INNER);
    let scenes = under::<undefaulted::G>(&bundle, resolve).expect("a field added under a hole");
    let inner = undefaulted::Inner {
        x: 1.0,
        y: 2.0,
        w: 3.0,
    };
    let params = encode(&undefaulted::Lit {
        inner,
        tags: Default::default(),
    });
    let expected = undefaulted::Spot {
        inner,
        level: 1,
        target: None,
    };
    assert_eq!(
        row(&scenes, "lamp", 0, &params, &[(0, 0), (1, 12)]),
        encode(&expected)
    );
}

#[test]
fn a_field_added_with_no_default_wholly_under_a_hole_resolves() {
    under_a_hole(exact_game_scene::resolve::<common::undefaulted::Authored>);
}

/// Seed: a field added with no default refused at its schema, wherever it stands.
#[cfg(debug_assertions)]
#[test]
fn seeded_a_missing_default_refused_under_a_hole_too_is_refused() {
    let seeded = resolver::<common::undefaulted::Authored, 8>();
    assert!(std::panic::catch_unwind(|| under_a_hole(seeded)).is_err());
}

const LINK: &str = "
scene s
  entity left
  entity right
  entity
    Link { a: @left, b: @right }
";

#[test]
fn two_adjacent_holes_whose_fields_were_reordered_keep_the_builds_order() {
    let bundle = baked::<one::G, one::Authored>(LINK);
    let resolve = exact_game_scene::resolve::<two::Authored>;
    let scenes = under::<two::G>(&bundle, resolve).expect("reordered fields resolve");
    let bytes = row(&scenes, "s", 0, &[], &[]);
    let link = two::Link {
        a: entity(0),
        b: entity(1),
    };
    assert_eq!(data::decode::<two::Link>(&bytes), Ok(link));
}

/// Seed: holes at one offset kept in the bundle's order. Validation fills each
/// entity hole with its own probe and finds each again at its path.
#[cfg(debug_assertions)]
#[test]
fn seeded_adjacent_holes_kept_in_the_bundles_order_are_refused_by_validation() {
    let bundle = baked::<one::G, one::Authored>(LINK);
    let message = common::refused(resolver::<two::Authored, 5>()(
        Scenes::new(bundle),
        &two::G::<0>::registration(),
    ));
    assert!(
        message.contains("is not filled at the place its path names"),
        "{message}"
    );
}

/// `Config` is a saved column and a listed row type: a scene writes it on an
/// entity, and a table holds it.
const CONFIG: &str = "
scene s
  entity
    Config { scale: 2 }

table of Config
  a { scale: 3 }
";

fn both_roles(resolve: Resolve) {
    let bundle = baked::<one::G, one::Authored>(CONFIG);
    let scenes = under::<one::G>(&bundle, resolve).expect("a column and a row type");
    assert_eq!(
        row(&scenes, "s", 0, &[], &[]),
        encode(&one::Config { scale: 2.0 })
    );
    let id = fnv1a(one::Config::NAME.as_bytes());
    let found = scenes.row(id, fnv1a(b"a")).map(<[u8]>::to_vec);
    assert_eq!(found, Some(encode(&one::Config { scale: 3.0 })));
}

#[test]
fn a_type_both_a_saved_column_and_a_listed_row_type_resolves_in_each_role() {
    both_roles(exact_game_scene::resolve::<one::Authored>);
}

/// Seed: a type listed for tools taken for no saved column.
#[cfg(debug_assertions)]
#[test]
fn seeded_a_listed_type_taken_for_no_column_is_refused() {
    let seeded = resolver::<one::Authored, 11>();
    assert!(std::panic::catch_unwind(|| both_roles(seeded)).is_err());
}

/// The bundle of [`CONFIG`] with its scene row's `f32` and its table row's
/// holding a NaN that is not the one quiet NaN the encoding writes.
fn uncanonical() -> [Bundle; 2] {
    let nan = 0x7fc0_0001u32.to_le_bytes();
    let bundle = baked::<one::G, one::Authored>(CONFIG);
    let (mut row, mut table) = (bundle.clone(), bundle);
    row.parts[0].rows[0].bytes.copy_from_slice(&nan);
    table.tables[0].rows.copy_from_slice(&nan);
    [row, table]
}

fn uncanonical_refused(resolve: Resolve) {
    let [row, table] = uncanonical();
    let column = fnv1a(one::Config::NAME.as_bytes());
    let row = under::<one::G>(&row, resolve).err().expect("a row refused");
    let names = format!("node 0 of part {:#018x}", fnv1a(b"s"));
    assert!(
        row.contains(&names) && row.contains(&format!("{column:#018x}")),
        "{row}"
    );
    assert!(row.contains("not its value's canonical encoding"), "{row}");
    let table = under::<one::G>(&table, resolve)
        .err()
        .expect("a table row refused");
    assert!(
        table.contains(&format!("the row {:#018x}", fnv1a(b"a"))),
        "{table}"
    );
    assert!(
        table.contains("not its value's canonical encoding"),
        "{table}"
    );
}

#[test]
fn a_row_whose_bytes_are_not_canonical_is_refused() {
    uncanonical_refused(exact_game_scene::resolve::<one::Authored>);
}

/// Seed: no row's encoding compared with its bytes.
#[cfg(debug_assertions)]
#[test]
fn seeded_validation_that_discards_its_encoding_is_refused() {
    let seeded = resolver::<one::Authored, 10>();
    assert!(std::panic::catch_unwind(|| uncanonical_refused(seeded)).is_err());
}
