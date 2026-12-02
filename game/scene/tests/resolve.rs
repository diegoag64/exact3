//! A bundle resolved against a build (LLP 1183.004 K16, K32; §8 lane 2b): each
//! row converted to the build's layout by the rule a load follows, each hole's
//! offset found by its path, and every row decoded with its holes filled before
//! the value is installed. Each `seeded_` test is a resolve broken on purpose
//! that a case here refuses.

#![cfg(not(target_arch = "wasm32"))]
use crate::common;

use common::*;
use exact_game_core::data::{encode, Named, Seq, Str, Writer};
use exact_game_core::{Entity, Game};
use exact_game_scene::{resolve, Scenes, Source};

fn entity(n: u32) -> Entity {
    Entity {
        index: 100 + n,
        generation: 7,
    }
}

/// A part's row assembled with each node's entity, the root's, and the parameter
/// fields spliced from `params`, encoded by Rust in the build's layout.
fn assembled(
    scenes: &Scenes,
    part: usize,
    row: usize,
    params: &[u8],
    fields: &[(u32, usize, usize)],
) -> Vec<u8> {
    let mut w = Writer::new();
    scenes.assemble(part, row, &mut w, |source, w| match source {
        Source::Node(n) => entity(n).encode(w),
        Source::Root => entity(999).encode(w),
        Source::Param(tag) => {
            let (_, a, b) = fields
                .iter()
                .find(|f| f.0 == tag)
                .expect("a parameter field");
            w.raw(&params[*a..*b]);
        }
    });
    w.into_bytes()
}

use exact_game_core::Data;

fn cd() -> Seq<Str<2>, 1> {
    let mut tags = Seq::new();
    tags.push(Str::new("cd").unwrap()).unwrap();
    tags
}

fn resolved<G: Game>(
    bundle: &exact_game_scene::Bundle,
    resolve: fn(
        Scenes,
        &exact_game_core::Registration,
    ) -> Result<Scenes, exact_game_core::data::refusal::Fragment>,
) -> Result<Scenes, exact_game_core::data::refusal::Fragment> {
    resolve(Scenes::new(bundle.clone()), &G::registration())
}

fn baked_a() -> exact_game_scene::Bundle {
    baked::<a::G, a::Authored>(PROBE)
}

#[test]
fn none_some_none_and_some_some_bake_three_values() {
    let scenes = resolved::<a::G>(&baked_a(), resolve::<a::Authored>).expect("its own build");
    let s = part(&scenes, "s");
    let rows: Vec<Vec<u8>> = (0..3).map(|r| assembled(&scenes, s, r, &[], &[])).collect();
    let spot = |x, y, level, target| a::Spot {
        inner: a::Inner { x, y },
        level,
        target,
    };
    assert_eq!(rows[0], encode(&spot(1.0, 2.0, 1, None)));
    assert_eq!(rows[1], encode(&spot(3.0, 4.0, 2, Some(None))));
    assert_eq!(rows[2], encode(&spot(5.0, 6.0, 3, Some(Some(entity(0))))));
}

/// Cases: a prefab whose parameter is a nested record assembles each row equal
/// to Rust's encoding of the component built from the same values, in a build
/// that added a defaulted field (`added`), and in one that reordered two fields
/// with their tags kept (`reordered`); a scene's rows likewise.
/// Each parameter field's tag and span in a record's encoding.
fn spans(shape: &exact_game_core::data::Shape, probe: &[u8]) -> Vec<(u32, usize, usize)> {
    let exact_game_core::data::Shape::Record(r) = shape else {
        panic!("a record")
    };
    let mut reader = exact_game_core::data::Reader::new(probe);
    let mut out = Vec::new();
    for f in &r.fields {
        let a = reader.position();
        f.shape.skip(&mut reader).unwrap();
        out.push((f.tag, a, reader.position()));
    }
    out
}

fn added_case(seed: u8) {
    let bundle = baked_a();
    let field = spans;
    let scenes = match seed {
        0 => resolved::<added::G>(&bundle, resolve::<added::Authored>),
        s => resolved_seeded::<added::Authored>(&bundle, s, &added::G::<0>::registration()),
    }
    .expect("an added defaulted field resolves");
    let inner = added::Inner {
        x: 7.0,
        y: 8.0,
        z: 9.0,
    };
    let params = added::Lit { inner, tags: cd() };
    let bytes = encode(&params);
    let fields = field(&added::Lit::shape(), &bytes);
    let lamp = part(&scenes, "lamp");
    let expected = added::Spot {
        extra: 0,
        inner,
        level: 3,
        target: Some(Some(entity(999))),
    };
    assert_eq!(
        assembled(&scenes, lamp, 0, &bytes, &fields),
        encode(&expected),
        "added: the prefab's row"
    );
    let s = part(&scenes, "s");
    let c = added::Spot {
        extra: 0,
        inner: added::Inner {
            x: 5.0,
            y: 6.0,
            z: 0.0,
        },
        level: 3,
        target: Some(Some(entity(0))),
    };
    assert_eq!(
        assembled(&scenes, s, 2, &[], &[]),
        encode(&c),
        "added: the scene's row"
    );
}

fn reordered_case(seed: u8) {
    let bundle = baked_a();
    let field = spans;
    let scenes = match seed {
        0 => resolved::<reordered::G>(&bundle, resolve::<reordered::Authored>),
        s => resolved_seeded::<reordered::Authored>(&bundle, s, &reordered::G::<0>::registration()),
    }
    .expect("fields reordered with their tags kept resolve");
    let inner = reordered::Inner { x: 7.0, y: 8.0 };
    let params = reordered::Lit { inner, tags: cd() };
    let bytes = encode(&params);
    let fields = field(&reordered::Lit::shape(), &bytes);
    let lamp = part(&scenes, "lamp");
    let expected = reordered::Spot {
        inner,
        level: 3,
        target: Some(Some(entity(999))),
    };
    assert_eq!(
        assembled(&scenes, lamp, 0, &bytes, &fields),
        encode(&expected),
        "reordered: the prefab's row"
    );
    let s = part(&scenes, "s");
    let c = reordered::Spot {
        inner: reordered::Inner { x: 5.0, y: 6.0 },
        level: 3,
        target: Some(Some(entity(0))),
    };
    let row = assembled(&scenes, s, 2, &[], &[]);
    assert_eq!(
        exact_game_core::data::decode::<reordered::Spot>(&row),
        Ok(c),
        "reordered: the scene's row as a spawn reads it"
    );
}

fn resolved_seeded<A: exact_game_core::authoring::Authored>(
    bundle: &exact_game_scene::Bundle,
    seed: u8,
    reg: &exact_game_core::Registration,
) -> Result<Scenes, exact_game_core::data::refusal::Fragment> {
    let resolve = match seed {
        1 => resolver::<A, 1>(),
        2 => resolver::<A, 2>(),
        _ => resolver::<A, 3>(),
    };
    resolve(Scenes::new(bundle.clone()), reg)
}

#[test]
fn a_nested_parameter_record_assembles_rusts_rows_after_a_defaulted_field_is_added() {
    added_case(0);
}

#[test]
fn a_nested_parameter_record_assembles_rusts_rows_after_two_fields_are_reordered() {
    reordered_case(0);
}

/// Seed: parameters spliced into the baked layout, decoded under the old wire.
#[cfg(debug_assertions)]
#[test]
fn seeded_rows_left_in_the_baked_layout_are_refused() {
    let refused = std::panic::catch_unwind(|| reordered_case(1));
    assert!(refused.is_err());
}

/// Seed: rows converted, each hole left at its baked offset.
#[cfg(debug_assertions)]
#[test]
fn seeded_holes_at_their_baked_offsets_are_refused() {
    let refused = std::panic::catch_unwind(|| added_case(2));
    assert!(refused.is_err());
}

#[test]
fn a_field_removed_or_added_with_no_default_is_refused_by_name() {
    let bundle = baked_a();
    let spot = exact_game_core::data::fnv1a(a::Spot::NAME.as_bytes());
    let removed = refused(resolved::<removed::G>(
        &bundle,
        resolve::<removed::Authored>,
    ));
    assert!(
        removed.contains(&format!("schema of {spot:#018x} does not evolve")),
        "{removed}"
    );
    assert!(
        removed.contains("a field it holds was removed"),
        "{removed}"
    );
    let added = refused(resolved::<undefaulted::G>(
        &bundle,
        resolve::<undefaulted::Authored>,
    ));
    assert!(
        added.contains("a field added since has no default"),
        "{added}"
    );
}

/// The nested capacity shrink: a value that fit `Seq<Str<2>, 1>` and does not
/// fit `Seq<Str<1>, 1>`, whose wire schema is the same.
const TABLE: &str = "
table of Row
  a { xs: [\"ab\"] }
";
const LITERAL: &str = "
scene s
  entity a
    Tags { xs: [\"ab\"] }

table of Row
  a { xs: [] }
";
const PARAM: &str = "
prefab lamp(Lit)
  entity
    Tags { xs: $tags }

table of Row
  a { xs: [] }
";

fn shrink_refused(
    resolve: fn(
        Scenes,
        &exact_game_core::Registration,
    ) -> Result<Scenes, exact_game_core::data::refusal::Fragment>,
) {
    let tags = exact_game_core::data::fnv1a(a::Tags::NAME.as_bytes());
    let row = exact_game_core::data::fnv1a(a::Row::NAME.as_bytes());
    for (text, names) in [
        (
            TABLE,
            format!(
                "the row {:#018x} of the table of {row:#018x}",
                exact_game_core::data::fnv1a(b"a")
            ),
        ),
        (
            LITERAL,
            format!(
                "node 0 of part {:#018x} in the scene bundle has a row of column {tags:#018x}",
                exact_game_core::data::fnv1a(b"s")
            ),
        ),
        (
            PARAM,
            format!(
                "parameter field 1 of prefab {:#018x}",
                exact_game_core::data::fnv1a(b"lamp")
            ),
        ),
    ] {
        let bundle = baked::<a::G, a::Authored>(text);
        let message = refused(resolve(
            Scenes::new(bundle),
            &shrunk::G::<0>::registration(),
        ));
        assert!(message.contains(&names), "{message}");
    }
}

#[test]
fn a_capacity_shrunk_under_an_equal_wire_schema_is_refused_at_resolve() {
    shrink_refused(resolve::<shrunk::Authored>);
}

/// Seed: no row validated where the carried schema is the build's.
#[cfg(debug_assertions)]
#[test]
fn seeded_validation_skipped_under_an_equal_schema_is_refused() {
    let refused = std::panic::catch_unwind(|| shrink_refused(resolver::<shrunk::Authored, 3>()));
    assert!(refused.is_err());
}

/// Seed: no parameter field's capacities compared with its place's. The
/// shrunk build's validation passes [`PARAM`]: its probe's sequence is empty.
#[cfg(debug_assertions)]
#[test]
fn seeded_capacities_not_compared_resolve_a_parameter_over_its_place() {
    let reg = shrunk::G::<0>::registration();
    let run =
        |resolve: fn(_, &_) -> _| resolve(Scenes::new(baked::<a::G, a::Authored>(PARAM)), &reg);
    let message = refused(run(resolve::<shrunk::Authored>));
    assert!(
        message.contains("can hold more than the place"),
        "{message}"
    );
    assert!(run(resolver::<shrunk::Authored, 9>()).is_ok());
}

#[test]
fn under_its_own_schema_a_resolve_copies_no_byte_and_validates_every_row() {
    let bundle = baked_a();
    let scenes = resolved::<a::G>(&bundle, resolve::<a::Authored>).expect("its own build");
    #[cfg(debug_assertions)]
    {
        let work = scenes.work();
        assert_eq!((work.read, work.written), (0, 0));
        let rows: u64 = bundle
            .parts
            .iter()
            .flat_map(|p| &p.rows)
            .map(|r| r.bytes.len() as u64)
            .sum();
        let tables: u64 = bundle.tables.iter().map(|t| t.rows.len() as u64).sum();
        let holes: u64 = bundle
            .parts
            .iter()
            .flat_map(|p| &p.holes)
            .map(|h| match h.source {
                Source::Param(_) => 0,
                _ => 8,
            })
            .sum();
        // The probe record's fields fill the prefab's parameter holes: `inner`, eight bytes, and `tags`, four.
        assert_eq!(work.validated, rows + tables + holes + 8 + 4);
    }
    let _ = scenes;
}

#[test]
fn a_duplicate_saved_field_tag_is_refused_by_scene_conversion() {
    use exact_game_core::data::{Reader, Shape};

    let mut bundle = baked_a();
    resolved::<reordered::G>(&bundle, resolve::<reordered::Authored>)
        .expect("the original bundle converts");
    let schema = bundle
        .schemas
        .iter_mut()
        .find(|schema| {
            schema.id == exact_game_core::data::fnv1a(<a::Spot as Named>::NAME.as_bytes())
        })
        .expect("the saved component's shape");
    let Shape::Record(mut shape) = Shape::decode(&mut Reader::new(&schema.shape)).unwrap() else {
        panic!("the saved component is a record")
    };
    shape.fields[1].tag = shape.fields[0].tag;
    let mut bytes = Writer::new();
    Shape::Record(shape).encode(&mut bytes);
    schema.shape = bytes.into_bytes();
    let error = resolved::<reordered::G>(&bundle, resolve::<reordered::Authored>)
        .err()
        .expect("a bundle with duplicate field tags must not resolve");
    assert_eq!(error.data.code, "E0709");
    assert!(error.to_string().contains("a schema"), "{error}");
}
