//! Sequences of holes (LLP 1183.004 K17, K32; §8 lane 2b): a hole's bytes are
//! not in its row, so a sequence of references or parameters is its count and
//! whatever literals stand beside them. Each case is checked, baked, resolved
//! under the build that baked it (the walk that reads) and under one that
//! reorders or adds fields (the walk that writes), assembled with a distinct
//! value at each hole, and decoded as the Rust type, wherever the sequence
//! stands in its row.

#![cfg(not(target_arch = "wasm32"))]
use crate::common;

use common::baked;
use exact_game_core::authoring::Authored;
use exact_game_core::data::{self, encode, fnv1a, Data, Seq, Writer};
use exact_game_core::{Entity, Game};
use exact_game_scene::{Scenes, Source};

macro_rules! build {
    ($m:ident { $($def:item)* }) => {
        pub mod $m {
            #![allow(dead_code)]
            use exact_game_core::authoring::{self, Listing};
            use exact_game_core::data::Seq;
            use exact_game_core::{components, Data, Entity, Game, Input, Registration, World};
            use exact_game_scene::Scenes;
            #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
            #[data(name = "holes.Ps")]
            pub struct Ps { pub a: u32, pub b: u32, pub c: u32 }
            #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
            #[data(name = "holes.Mark")]
            pub struct Mark {}
            #[derive(Clone, Copy, Debug, PartialEq, Data)]
            #[data(name = "holes.Nums")]
            pub struct Nums { pub xs: Seq<u32, 4> }
            #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
            #[data(name = "holes.Tagged")]
            pub struct Tagged { pub e: Entity, pub n: u32 }
            #[derive(Clone, Copy, Debug, PartialEq, Data)]
            #[data(name = "holes.Mixed")]
            pub struct Mixed { pub xs: Seq<Tagged, 4> }
            #[derive(Clone, Copy, Debug, PartialEq, Data)]
            #[data(name = "holes.Maybe")]
            pub struct Maybe { pub xs: Option<Seq<Entity, 4>> }
            $($def)*
            components! { saved: [Refs, Lead, Maybe, Pairs, Nums, Mixed, Marks], }
            pub struct Authored;
            impl authoring::Authored for Authored {
                fn list(to: &mut impl Listing) {
                    to.params(Ps::default);
                }
            }
            pub struct G;
            impl Game for G {
                type Args = ();
                fn registration() -> Registration {
                    Registration::new()
                        .list(list())
                        .list(exact_game_scene::list())
                        .supplied::<Scenes>(exact_game_scene::resolve::<Authored>)
                }
                fn setup(_: &mut World, _: &()) {}
                fn tick(_: &mut World, _: &Input, _: &()) {}
            }
        }
    };
}

build!(one {
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "holes.Refs")]
    pub struct Refs { pub xs: Seq<Entity, 4> }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "holes.Lead")]
    pub struct Lead { pub xs: Seq<Entity, 4>, pub n: u8 }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "holes.Pair")]
    pub struct Pair { pub a: Entity, pub b: Entity }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "holes.Pairs")]
    pub struct Pairs { pub xs: Seq<Pair, 4> }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "holes.Marks")]
    pub struct Marks { pub xs: Seq<Mark, 8> }
});

// `Refs` with a defaulted field after its sequence, `Lead` reordered with a defaulted field added beside its sequence, `Pair`
// reordered under the sequence that holds it, and `Marks` holding fewer.
build!(two {
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "holes.Refs")]
    pub struct Refs { pub xs: Seq<Entity, 4>, #[data(default)] pub extra: u16 }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "holes.Lead")]
    pub struct Lead {
        #[data(tag = 1)] pub n: u8,
        #[data(tag = 2, default)] pub extra: u16,
        #[data(tag = 0)] pub xs: Seq<Entity, 4>,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "holes.Pair")]
    pub struct Pair { #[data(tag = 1)] pub b: Entity, #[data(tag = 0)] pub a: Entity }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "holes.Pairs")]
    pub struct Pairs { pub xs: Seq<Pair, 4> }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "holes.Marks")]
    pub struct Marks { pub xs: Seq<Mark, 4> }
});

fn entity(n: u32) -> Entity {
    Entity {
        index: 100 + n,
        generation: 7,
    }
}

fn seq<T: Copy + Default, const N: usize>(items: &[T]) -> Seq<T, N> {
    let mut out = Seq::new();
    items
        .iter()
        .for_each(|i| out.push(*i).expect("within capacity"));
    out
}

/// The parameters each prefab is used with: distinct from every literal.
const PS: one::Ps = one::Ps {
    a: 11,
    b: 22,
    c: 33,
};

/// `text` baked under `one` and resolved under `G`: each row of part `name`
/// assembled with each node's entity and [`PS`]'s fields at its holes.
fn assembled<G: Game, A: Authored>(text: &str, name: &str) -> Result<Vec<Vec<u8>>, String> {
    assembled_by::<G>(text, name, exact_game_scene::resolve::<A>)
}

type Resolve = fn(
    Scenes,
    &exact_game_core::Registration,
) -> Result<Scenes, exact_game_core::data::refusal::Fragment>;

fn assembled_by<G: Game>(text: &str, name: &str, resolve: Resolve) -> Result<Vec<Vec<u8>>, String> {
    let bundle = baked::<one::G, one::Authored>(text);
    let scenes = Scenes::new(bundle.clone());
    let scenes = resolve(scenes, &G::registration());
    let scenes = scenes.map_err(|e| e.to_string())?;
    let part = scenes.part(fnv1a(name.as_bytes())).expect("a part");
    let params = encode(&PS);
    let fill = |source, w: &mut Writer| match source {
        Source::Node(n) => entity(n).encode(w),
        Source::Root => entity(999).encode(w),
        Source::Param(tag) => w.raw(&params[tag as usize * 4..][..4]),
    };
    let rows = (0..bundle.parts[part].rows.len()).map(|row| {
        let mut w = Writer::new();
        scenes.assemble(part, row, &mut w, fill);
        w.into_bytes()
    });
    Ok(rows.collect())
}

/// [`assembled`]'s rows, each decoded as a `T`.
fn rows<G: Game, A: Authored, T: Data>(text: &str, name: &str) -> Result<Vec<T>, String> {
    let rows = assembled::<G, A>(text, name)?;
    let decoded = rows
        .iter()
        .map(|r| data::decode::<T>(r).expect("a row decodes"));
    Ok(decoded.collect())
}

const REFS: &str = "
scene s
  entity left
  entity right
  entity
    Refs { xs: [@left, @right] }
  entity
    Refs { xs: [@right] }
";

/// Check 1: a sequence of holes last in its row, read where the build's
/// schema is the bundle's and written where it added a field after it.
#[test]
fn a_sequence_of_holes_last_in_its_row_resolves() {
    let (both, right) = (seq(&[entity(0), entity(1)]), seq(&[entity(1)]));
    let one = rows::<one::G, one::Authored, one::Refs>(REFS, "s");
    let refs = |xs| one::Refs { xs };
    assert_eq!(one, Ok(vec![refs(both), refs(right)]));
    let two = rows::<two::G, two::Authored, two::Refs>(REFS, "s");
    let refs = |xs| two::Refs { xs, extra: 0 };
    assert_eq!(two, Ok(vec![refs(both), refs(right)]));
}

/// Seed: a count compared with the bytes that remain, its holes not.
#[cfg(debug_assertions)]
#[test]
fn seeded_a_count_bounded_by_its_bytes_alone_is_refused() {
    let seeded = common::resolver::<one::Authored, 12>();
    let message = assembled_by::<one::G>(REFS, "s", seeded).expect_err("refused");
    assert!(message.contains("its bytes are not a value"), "{message}");
}

const LEAD: &str = "
scene s
  entity left
  entity right
  entity
    Lead { xs: [@right, @left], n: 5 }
";

/// Check 1, first with a field after it; check 4, reordered with a defaulted
/// field added beside it.
#[test]
fn a_sequence_of_holes_first_in_its_row_resolves_and_is_reordered() {
    let xs = seq(&[entity(1), entity(0)]);
    let one = rows::<one::G, one::Authored, one::Lead>(LEAD, "s");
    assert_eq!(one, Ok(vec![one::Lead { xs, n: 5 }]));
    let two = rows::<two::G, two::Authored, two::Lead>(LEAD, "s");
    assert_eq!(two, Ok(vec![two::Lead { n: 5, extra: 0, xs }]));
}

const MAYBE: &str = "
scene s
  entity left
  entity right
  entity
    Maybe { xs: some([@left, @right]) }
";

/// Check 2: a sequence of holes inside an option.
#[test]
fn a_sequence_of_holes_inside_an_option_resolves() {
    let xs = Some(seq(&[entity(0), entity(1)]));
    assert_eq!(
        rows::<one::G, one::Authored, one::Maybe>(MAYBE, "s"),
        Ok(vec![one::Maybe { xs }])
    );
}

const PAIRS: &str = "
scene s
  entity left
  entity right
  entity
    Pairs { xs: [{ a: @left, b: @right }, { a: @right, b: @left }] }
";

/// Check 2: a sequence of records whose fields are all holes; check 4, the
/// record reordered under the sequence.
#[test]
fn a_sequence_of_records_wholly_holes_resolves_and_is_reordered() {
    let (l, r) = (entity(0), entity(1));
    let xs = seq(&[one::Pair { a: l, b: r }, one::Pair { a: r, b: l }]);
    let one = rows::<one::G, one::Authored, one::Pairs>(PAIRS, "s");
    assert_eq!(one, Ok(vec![one::Pairs { xs }]));
    let xs = seq(&[two::Pair { a: l, b: r }, two::Pair { a: r, b: l }]);
    let two = rows::<two::G, two::Authored, two::Pairs>(PAIRS, "s");
    assert_eq!(two, Ok(vec![two::Pairs { xs }]));
}

const PARAMS: &str = "
prefab p(Ps)
  entity
    Nums { xs: [$a, $b] }
    entity
      Nums { xs: [$a, 3, $c] }
    entity
      Mixed { xs: [{ e: @, n: $c }, { e: @, n: 4 }] }

scene s
  use p p.1 { a: 11, b: 22, c: 33 }
";

/// Check 3: parameters in a sequence, alone and beside a literal, and a
/// sequence of records mixing a reference, a parameter and a literal.
#[test]
fn a_sequence_of_parameters_and_literals_resolves() {
    let tagged = |n| one::Tagged { e: entity(999), n };
    let mixed = one::Mixed {
        xs: seq(&[tagged(33), tagged(4)]),
    };
    for found in [
        assembled::<one::G, one::Authored>(PARAMS, "p"),
        assembled::<two::G, two::Authored>(PARAMS, "p"),
    ] {
        let found = found.expect("parameters in a sequence resolve");
        let nums = |xs: &[u32]| encode(&one::Nums { xs: seq(xs) });
        assert_eq!(found, [nums(&[11, 22]), nums(&[11, 3, 33]), encode(&mixed)]);
    }
}

const MARKS: &str = "
scene s
  entity
    Marks { xs: [{}, {}, {}] }
";

/// Check 5: zero-width items at a row's end, within the build's capacity; and
/// more than it holds, refused by name.
#[test]
fn zero_width_items_resolve_within_capacity_and_are_refused_over_it() {
    let xs = seq(&[one::Mark {}; 3]);
    let one = rows::<one::G, one::Authored, one::Marks>(MARKS, "s");
    assert_eq!(one, Ok(vec![one::Marks { xs }]));
    let two = rows::<two::G, two::Authored, two::Marks>(MARKS, "s");
    assert_eq!(
        two,
        Ok(vec![two::Marks {
            xs: seq(&[two::Mark {}; 3])
        }])
    );
    let six = MARKS.replace("{}, {}, {}", "{}, {}, {}, {}, {}, {}");
    let message = rows::<two::G, two::Authored, two::Marks>(&six, "s").expect_err("over capacity");
    assert!(
        message.contains("a string or sequence is over its capacity"),
        "{message}"
    );
}
