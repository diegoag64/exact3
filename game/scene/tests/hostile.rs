//! A bundle's bytes are hostile until checked (LLP 1183.004 K19, K32): each
//! index, count and order a resolve uses is checked before it is used as a
//! depth, a count, an index or a loop bound. One test a field: the smallest
//! bundle that violates it, from one a bake wrote, is refused by name (where a
//! hole is moved, its row's bytes no longer read as a value), resolved
//! on a thread with a small stack; and the reviewers' three large cases (a
//! shape a million options deep, 65,536 nodes each claiming 65,535 rows, and a
//! sequence of zero-width items counting `u32::MAX`) are refused before any
//! work in proportion to what they claim.

#![cfg(not(target_arch = "wasm32"))]
use crate::common;

use common::{a, baked};
use exact_game_core::data::{encode, fnv1a, Reader, Seq};
#[cfg(debug_assertions)]
use exact_game_core::data::{Bytes, CodecFault, DecodeError, Hole};
use exact_game_core::{Data, Game};
use exact_game_scene::{Bundle, KeyPath, Node, Scenes, Source};

const TEXT: &str = "
prefab lamp(Lit)
  entity
    Spot { inner: $inner, level: 3, target: some(some(@)) }
    Tags { xs: $tags }
    entity glow
      Spot { inner: { x: 1, y: 2 }, level: 1, target: some(some(@)) }

scene s
  entity a
    Spot { inner: { x: 1, y: 2 }, level: 1, target: none }
  entity b
    Spot { inner: { x: 3, y: 4 }, level: 2, target: some(some(@a)) }

table of Row
  a { xs: [\"ab\"] }
  b { xs: [] }
";

fn base() -> Bundle {
    baked::<a::G, a::Authored>(TEXT)
}

fn at(b: &Bundle, name: &str) -> usize {
    let id = fnv1a(name.as_bytes());
    b.parts.iter().position(|p| p.id == id).expect("a part")
}

/// The stack a hostile bundle is resolved on: a sixteenth of a thread's usual.
const STACK: usize = 128 * 1024;

/// What resolving `bundle` under the probe build says, on a small stack.
fn resolved(bundle: Bundle) -> Result<(), String> {
    let run = move || {
        let resolve = exact_game_scene::resolve::<a::Authored>;
        let resolved = resolve(Scenes::new(bundle), &a::G::<0>::registration());
        resolved.map(drop).map_err(|e| e.to_string())
    };
    let thread = std::thread::Builder::new().stack_size(STACK).spawn(run);
    thread.expect("a thread").join().expect("no panic")
}

#[test]
fn the_bundle_each_case_breaks_resolves() {
    let b = base();
    let lamp = &b.parts[at(&b, "lamp")];
    assert_eq!(
        (lamp.paths.len(), lamp.holes.len(), b.tables[0].keys.len()),
        (1, 4, 2)
    );
    assert_eq!(resolved(b), Ok(()));
}

macro_rules! refused {
    ($($name:ident: |$b:ident| $break:expr => $says:literal;)*) => {$(
        #[test]
        fn $name() {
            let mut $b = base();
            $break;
            let message = resolved($b).expect_err("a hostile bundle refused");
            assert!(message.contains($says), "{message}");
        }
    )*};
}

refused! {
    schemas_sorted_by_id: |b| b.schemas.swap(0, 1) => "schemas sorted by id";
    a_schema_a_shape: |b| b.schemas[0].shape.push(0) => "not one a bake writes: a schema";
    parts_sorted_by_id: |b| b.parts.swap(0, 1) => "parts sorted by id";
    tables_sorted_by_row_type: |b| b.tables.push(b.tables[0].clone()) => "tables sorted by row type";
    table_at_from_zero: |b| b.tables[0].at[0] = 1 => "a table's keys sorted, its rows in order";
    table_at_within_rows: |b| b.tables[0].at[1] = 1_000 => "a table's keys sorted, its rows in order";
    table_at_one_a_key: |b| b.tables[0].at.push(0) => "a table's keys sorted, its rows in order";
    table_order_one_a_key: |b| b.tables[0].order.pop() => "a table's keys sorted, its rows in order";
    table_order_within_keys: |b| b.tables[0].order[0] = 2 => "a table's keys sorted, its rows in order";
    table_order_each_once: |b| b.tables[0].order = vec![1, 1] => "a table's keys sorted, its rows in order";
    table_keys_sorted: |b| b.tables[0].keys.swap(0, 1) => "a table's keys sorted, its rows in order";
    table_row_type_listed: |b| b.tables[0].row = 7 => "has no saved column, parameter record or row type";
    hole_row_within_rows: |b| { let p = at(&b, "lamp"); b.parts[p].holes[3].row = 9 } => "has a row of column";
    holes_sorted_by_row: |b| { let p = at(&b, "lamp"); b.parts[p].holes.swap(1, 2) } => "has a row of column";
    holes_sorted_by_place: |b| { let p = at(&b, "lamp"); b.parts[p].holes.swap(0, 1) } => "holes sorted by row, then by place";
    hole_path_a_place: |b| { let p = at(&b, "lamp"); valued(&mut b.parts[p]); b.parts[p].holes[0].path = vec![9] } => "names a place this build's value does not have";
    hole_path_within_the_shape: |b| { let p = at(&b, "lamp"); valued(&mut b.parts[p]); b.parts[p].holes[0].path = vec![0; 1_000_000] } => "names a place this build's value does not have";
    hole_one_a_place: |b| { let p = at(&b, "lamp"); let h = b.parts[p].holes[0].clone(); b.parts[p].holes.insert(0, h) } => "names a place this build's value does not have";
    hole_under_no_hole: |b| { let p = at(&b, "lamp"); let mut h = b.parts[p].holes[0].clone(); h.path.push(0); b.parts[p].holes.insert(1, h) } => "names a place this build's value does not have";
    hole_source_a_node: |b| { let p = at(&b, "s"); b.parts[p].holes[0].source = Source::Node(9) } => "names a node the part lacks";
    hole_source_a_field: |b| { let p = at(&b, "lamp"); b.parts[p].holes[0].source = Source::Param(9) } => "names a parameter field this build's record lacks";
    node_parent_before_it: |b| { let p = at(&b, "lamp"); b.parts[p].nodes[1].parent = 1 } => "nodes in creation order";
    node_first_after_the_last: |b| { let p = at(&b, "lamp"); b.parts[p].nodes[1].first += 1 } => "nodes in creation order";
    node_count_within_rows: |b| { let p = at(&b, "lamp"); b.parts[p].nodes[1].count = u16::MAX } => "nodes in creation order";
    node_counts_every_row: |b| { let p = at(&b, "lamp"); b.parts[p].nodes[1].count = 0 } => "every row a node's";
    key_path_a_node: |b| { let p = at(&b, "lamp"); b.parts[p].paths[0].node = 9 } => "key paths by node";
    key_paths_by_node: |b| { let p = at(&b, "lamp"); let k = b.parts[p].paths[0].clone(); b.parts[p].paths.push(k) } => "key paths by node";
    prefab_a_root: |b| { let i = at(&b, "lamp"); let p = &mut b.parts[i]; p.nodes.clear(); p.paths.clear(); p.rows.clear(); p.holes.clear() } => "a prefab of one root at node zero";
    prefab_one_root: |b| { let p = at(&b, "lamp"); b.parts[p].nodes[1].parent = u32::MAX } => "a prefab of one root at node zero";
    key_path_below_the_root: |b| { let p = at(&b, "lamp"); b.parts[p].paths[0].node = 0 } => "a prefab of one root at node zero";
    row_column_a_schema: |b| { let p = at(&b, "s"); b.parts[p].rows[0].column = 99 } => "a row's column a saved column";
    row_column_a_saved_column: |b| { let p = at(&b, "s"); b.parts[p].rows[0].column = lit(&b) } => "a row's column a saved column";
    scene_takes_no_params: |b| { let p = at(&b, "s"); b.parts[p].params = fnv1a(<a::Lit as exact_game_core::data::Named>::NAME.as_bytes()) } => "a scene takes no parameters";
    part_params_listed: |b| { let p = at(&b, "lamp"); b.parts[p].params = 7 } => "takes the parameter record 0x0000000000000007";
    sequence_count_within_the_bytes: |b| { let p = at(&b, "lamp"); b.parts[p].rows[1].bytes = u32::MAX.to_le_bytes().to_vec() } => "its bytes are not a value";
    format_one_a_bake_writes: |b| b.format = 9 => "has format 9";
    rate_the_builds: |b| b.hz = 9 => "baked at 9 ticks a second";
}

/// The lamp's first row with its first hole's value, `inner`, written into it:
/// a hole then moved leaves bytes that read as a value.
fn valued(part: &mut exact_game_scene::Part) {
    assert_eq!(part.holes[0].path, [0]);
    part.rows[0].bytes.splice(0..0, [0u8; 8]);
}

/// The index of the schema the parameter record `Lit` is carried as.
fn lit(b: &Bundle) -> u16 {
    let id = fnv1a(<a::Lit as exact_game_core::data::Named>::NAME.as_bytes());
    b.schemas.iter().position(|s| s.id == id).expect("carried") as u16
}

#[test]
fn a_carried_shape_a_million_options_deep_is_refused_before_it_is_read() {
    let mut b = base();
    let mut shape = vec![14u8; 1_000_000];
    shape.push(0);
    b.schemas[0].shape = shape;
    let message = resolved(b).expect_err("refused");
    assert!(
        message.contains("not one a bake writes: a schema"),
        "{message}"
    );
}

#[test]
fn nodes_claiming_more_rows_than_the_part_holds_are_refused_before_any_is_taken() {
    let mut b = base();
    let p = at(&b, "s");
    let part = &mut b.parts[p];
    part.rows.clear();
    part.holes.clear();
    part.nodes = (0..65_536u32)
        .map(|i| Node {
            key: None,
            parent: u32::MAX,
            first: i.wrapping_mul(65_535),
            count: u16::MAX,
        })
        .collect();
    let message = resolved(b).expect_err("refused");
    assert!(message.contains("nodes in creation order"), "{message}");
}

/// A component of zero-width items, a sequence of empty records; one of
/// references; and a table row of growing sequences of them.
mod hollow {
    #![allow(dead_code)]
    use exact_game_core::authoring::{self, Listing};
    use exact_game_core::data::Seq;
    use exact_game_core::{components, Data, Entity, Game, Input, Registration, World};
    use exact_game_scene::Scenes;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "hostile.Empty")]
    pub struct Empty {}
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "hostile.Hollow")]
    pub struct Hollow {
        pub xs: Seq<Empty, 4>,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "hostile.Many")]
    pub struct Many {
        pub xs: Seq<Empty, 65_536>,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "hostile.Refs")]
    pub struct Refs {
        pub xs: Seq<Entity, 4>,
    }
    components! { saved: [Hollow, Refs], }
    pub struct Authored;
    impl authoring::Authored for Authored {
        fn list(_: &mut impl Listing) {}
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

/// `text` baked under the hollow build, broken by `edit`, and resolved on the
/// small stack: what the resolve says.
fn hollow(text: &str, edit: impl FnOnce(&mut Bundle) + Send + 'static) -> Result<(), String> {
    let mut b = baked::<hollow::G, hollow::Authored>(text);
    let run = move || {
        edit(&mut b);
        let resolve = exact_game_scene::resolve::<hollow::Authored>;
        resolve(Scenes::new(b), &hollow::G::registration())
            .map(drop)
            .map_err(|e| e.to_string())
    };
    let thread = std::thread::Builder::new().stack_size(STACK).spawn(run);
    thread.expect("a thread").join().expect("no panic")
}

#[test]
fn a_count_of_zero_width_items_over_the_capacity_is_refused_before_it_is_walked() {
    let text = "scene s\n  entity\n    Hollow { xs: [{}, {}] }\n";
    assert_eq!(hollow(text, |_| ()), Ok(()));
    let message = hollow(text, |b| {
        assert_eq!(b.parts[0].rows[0].bytes, 2u32.to_le_bytes());
        b.parts[0].rows[0].bytes = u32::MAX.to_le_bytes().to_vec();
    });
    let message = message.expect_err("refused");
    assert!(message.contains("over its capacity"), "{message}");
    let _ = Seq::<hollow::Empty, 4>::new;
}

#[test]
fn a_count_over_items_whose_holes_are_not_listed_is_refused() {
    let text = "scene s\n  entity l\n  entity\n    Refs { xs: [@l, @l] }\n";
    assert_eq!(hollow(text, |_| ()), Ok(()));
    let message = hollow(text, |b| {
        assert_eq!(b.parts[0].rows[0].bytes, 2u32.to_le_bytes());
        b.parts[0].rows[0].bytes = u32::MAX.to_le_bytes().to_vec();
    });
    let message = message.expect_err("refused");
    assert!(message.contains("its bytes are not a value"), "{message}");
}

/// A growing list of values that hold nothing is no type a build has: its shape
/// is refused where it is made, so no text states one and no count of one is a
/// valid value the bound on counts could refuse.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "at least one byte")]
fn a_growing_list_of_values_that_hold_nothing_is_refused_where_its_shape_is_made() {
    let _ = <Vec<hollow::Empty> as Data>::shape();
}

/// Its items may themselves be lists: a count is at least four bytes.
#[test]
fn a_growing_list_of_lists_of_values_that_hold_nothing_is_a_type() {
    let _ = <Vec<Seq<hollow::Empty, 4>> as Data>::shape();
}

/// The values a conversion of `bytes` under `T`'s shape, around holes at
/// `holes`, visits on the small stack with `fault` seeded, and what it says.
#[cfg(debug_assertions)]
fn walk<T: Data>(bytes: Vec<u8>, holes: &'static [&'static [u32]], fault: CodecFault) -> Walked {
    let run = move || {
        let (shape, mut r) = (T::shape(), Reader::new(&bytes));
        r.set_fault(fault);
        let paths: Vec<Hole> = holes.iter().copied().zip(0..).collect();
        let said = shape.convert(&shape, &mut r, &paths, &mut Bytes::Locate, &mut Vec::new());
        (r.steps(), said)
    };
    let thread = std::thread::Builder::new().stack_size(STACK).spawn(run);
    thread.expect("a thread").join().expect("no panic")
}

#[cfg(debug_assertions)]
type Walked = (u64, Result<(), DecodeError>);

/// The cost law: each hostile count at two sizes eightfold apart is refused at
/// its count, and a count of zero-width items within capacity resolves, each
/// visiting at most four values at either size: the bound stated before the run.
#[cfg(debug_assertions)]
fn counts_cost_nothing_in_proportion(fault: CodecFault) {
    use hollow::*;
    for n in [1_000u32, 8_000] {
        let count = n.to_le_bytes().to_vec();
        let at_count = |w: &Walked| matches!(w.1, Err(DecodeError::Invalid { what, .. }) if what.starts_with("a count"));
        let over = walk::<Hollow>(count.clone(), &[], fault);
        assert!(
            matches!(over.1, Err(DecodeError::TooLong { .. })),
            "{n}: {over:?}"
        );
        let unlisted = walk::<Refs>(count.clone(), &[&[0, 0], &[0, 1]], fault);
        assert!(at_count(&unlisted), "{n}: {unlisted:?}");
        let many = walk::<Many>(count, &[], fault);
        assert_eq!(many.1, Ok(()));
        for w in [over, unlisted, many] {
            assert!(w.0 <= 4, "{n}: {w:?}");
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn a_hostile_count_costs_no_work_in_proportion_to_it() {
    counts_cost_nothing_in_proportion(CodecFault::None);
}

/// Seed: each item a count claims walked, the count unchecked.
#[cfg(debug_assertions)]
#[test]
fn seeded_counts_walked_unchecked_are_refused() {
    let unchecked = || counts_cost_nothing_in_proportion(CodecFault::CountUnbounded);
    assert!(std::panic::catch_unwind(unchecked).is_err());
}

#[test]
fn supplied_bytes_past_the_ceiling_are_refused_before_they_are_decoded() {
    let bytes = vec![0u8; exact_game_scene::HELD + 1];
    let refused = Scenes::decode(&mut Reader::new(&bytes));
    assert!(refused.is_err());
    let held = encode(&base());
    assert!(Scenes::decode(&mut Reader::new(&held)).is_ok());
    let _ = KeyPath::decode;
}
