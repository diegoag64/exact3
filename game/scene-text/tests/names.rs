//! Names a bundle looks up by id: two with one id are refused in each place one
//! is looked up; a reference names something a spawn makes; and a listed type's
//! short name names one type (LLP 1183.004 K4, K7, K8, K13, K21).

mod common;

use common::*;
use exact_game_core::data::fnv1a;
#[cfg(debug_assertions)]
use exact_game_scene_text::Seed;

#[test]
fn the_pair_has_one_id() {
    let [a, b] = COLLIDING.map(|c| fnv1a(c.as_bytes()));
    assert_eq!((a, b), (0x32bb_e697_57f0_e641, 0x32bb_e697_57f0_e641));
}

/// Item 2: two row keys of one table with one id are refused.
fn two_row_keys_with_one_id_are_refused(by: By) {
    let [a, b] = COLLIDING;
    let text = format!("table of Row\n  {a} {{ n: 1, tags: [] }}\n  {b} {{ n: 2, tags: [] }}\n");
    let v = by.one(&probe(), "t.scene", &text);
    assert_eq!(ids(&v), ["K-key-id"], "{}", v.report());
    assert_eq!(v.diagnostics[0].pos.line, 3);
}

/// Item 2: two scenes, two prefabs, or a scene and a prefab, whose names have one
/// id are refused; so are two tables whose row types have one id.
fn two_parts_with_one_id_are_refused(by: By) {
    let [a, b] = COLLIDING;
    for (x, y) in [
        ("scene", "scene"),
        ("prefab", "prefab"),
        ("scene", "prefab"),
    ] {
        let text = format!("{x} {a}\n  entity\n{y} {b}\n  entity\n");
        let v = by.one(&probe(), "p.scene", &text);
        assert_eq!(ids(&v), ["K-key-id"], "{x} {y}: {}", v.report());
    }
    let desc = probe_with::<TwoRows<RowA, RowB>>();
    let text = "table of RowA\n  a { n: 1 }\ntable of RowB\n  a { n: 1 }\n";
    let v = by.one(&desc, "t.scene", text);
    assert_eq!(ids(&v), ["K-table"], "{}", v.report());
}

const SCENE_INCLUDE: &str = "scene a
  entity light
  entity
    entity lamp
scene b
  use a i
  entity
    Aim { at: @i }
";

/// Item 3: an include of a scene makes no entity at its key, so a reference to
/// it is refused, naming the paths under it.
fn a_reference_to_a_scene_include_is_refused(by: By) {
    let v = by.one(&probe(), "r.scene", SCENE_INCLUDE);
    assert_eq!(ids(&v), ["K-ref"], "{}", v.report());
    assert_eq!(
        v.diagnostics[0].fault.expected,
        "one of `i/light`, `i/lamp`"
    );
    let under = SCENE_INCLUDE.replace("@i }", "@i/lamp }");
    assert_eq!(by.one(&probe(), "r.scene", &under).report(), "");
    let prefab = SCENE_INCLUDE.replace("scene a", "prefab a").replace(
        "  entity light\n  entity\n    entity lamp",
        "  entity\n    entity lamp",
    );
    assert_eq!(by.one(&probe(), "r.scene", &prefab).report(), "");
}

/// Item 9: two listed types with one short name are ambiguous; a qualified
/// spelling names one.
fn two_listed_types_with_one_short_name_are_ambiguous(by: By) {
    let desc = probe_with::<TwoRows<Row, other::Row>>();
    let v = by.one(&desc, "t.scene", "table of Row\n  a { n: 1, tags: [] }\n");
    assert_eq!(ids(&v), ["K-type-ambiguous"], "{}", v.report());
    let fix = &v.diagnostics[0].fault.fix;
    assert!(fix.contains("common::other::Row"), "{fix}");
    assert!(fix.contains("common::Row"), "{fix}");
    let v = by.one(&desc, "t.scene", "table of other::Row\n  a { k: 1 }\n");
    assert_eq!(v.report(), "");
    let v = by.one(
        &desc,
        "t.scene",
        "table of common::Row\n  a { n: 1, tags: [] }\n",
    );
    assert_eq!(v.report(), "");
}

/// Two row types of one shape, ordinarily derived, in modules of their own: their
/// descriptions are one node.
pub mod twin_a {
    use exact_game_core::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    pub struct Row {
        pub n: u8,
    }
}

pub mod twin_b {
    use exact_game_core::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    pub struct Row {
        pub n: u8,
    }
}

/// A row type whose Rust path another's ends with.
pub mod mycrate {
    use exact_game_core::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "mycrate.row")]
    pub struct Row {
        pub n: u8,
    }
    pub mod names {
        pub mod mycrate {
            use exact_game_core::*;
            #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
            #[data(name = "nested.row")]
            pub struct Row {
                pub k: u8,
            }
        }
    }
}

/// Item 3: two listed types of one shape are two types, known by role and path:
/// `Row` names both, each path names its own, and two tables of them have one id.
/// A path written whole names its type, though another's path ends with it.
fn two_listed_types_of_one_shape_are_two(by: By) {
    let desc = probe_with::<TwoRows<twin_a::Row, twin_b::Row>>();
    let v = by.one(&desc, "t.scene", "table of Row\n  a { n: 1 }\n");
    assert_eq!(ids(&v), ["K-type-ambiguous"], "{}", v.report());
    let fix = &v.diagnostics[0].fault.fix;
    assert!(
        fix.contains("names::twin_a::Row") && fix.contains("names::twin_b::Row"),
        "{fix}"
    );
    for written in ["twin_a::Row", "twin_b::Row", "names::twin_b::Row"] {
        let text = format!("table of {written}\n  a {{ n: 1 }}\n");
        assert_eq!(by.one(&desc, "t.scene", &text).report(), "", "{written}");
    }
    let both = "table of twin_a::Row\n  a { n: 1 }\ntable of twin_b::Row\n  a { n: 1 }\n";
    let v = by.one(&desc, "t.scene", both);
    assert_eq!(ids(&v), ["K-table"], "{}", v.report());
    assert_eq!(v.diagnostics[0].pos.line, 3);
    let desc = probe_with::<TwoRows<mycrate::Row, mycrate::names::mycrate::Row>>();
    let v = by.one(
        &desc,
        "t.scene",
        "table of names::mycrate::Row\n  a { n: 1 }\n",
    );
    assert_eq!(v.report(), "");
    let v = by.one(&desc, "t.scene", "table of mycrate::Row\n  a { n: 1 }\n");
    assert_eq!(ids(&v), ["K-type-ambiguous"], "{}", v.report());
}

#[test]
fn two_listed_types_of_one_shape_are_two_plain() {
    two_listed_types_of_one_shape_are_two(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_3_listed_by_node_is_refused() {
    refuses(Seed::ListedByNode, two_listed_types_of_one_shape_are_two);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_3_ending_before_path_is_refused() {
    refuses(
        Seed::EndingBeforePath,
        two_listed_types_of_one_shape_are_two,
    );
}

#[test]
fn two_row_keys_with_one_id_are_refused_plain() {
    two_row_keys_with_one_id_are_refused(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_2_ids_in_scenes_alone_in_two_row_is_refused() {
    refuses(Seed::IdsInScenesAlone, two_row_keys_with_one_id_are_refused);
}

#[test]
fn two_parts_with_one_id_are_refused_plain() {
    two_parts_with_one_id_are_refused(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_2_ids_in_scenes_alone_in_two_parts_is_refused() {
    refuses(Seed::IdsInScenesAlone, two_parts_with_one_id_are_refused);
}

#[test]
fn a_reference_to_a_scene_include_is_refused_plain() {
    a_reference_to_a_scene_include_is_refused(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_3_scene_include_root_in_a_reference_is_refused() {
    refuses(
        Seed::SceneIncludeRoot,
        a_reference_to_a_scene_include_is_refused,
    );
}

#[test]
fn two_listed_types_with_one_short_name_are_ambiguous_plain() {
    two_listed_types_with_one_short_name_are_ambiguous(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_9_first_listed_in_two_listed_is_refused() {
    refuses(
        Seed::FirstListed,
        two_listed_types_with_one_short_name_are_ambiguous,
    );
}

exact_game_core::authored! { MoreTableRows { params: [], tables: [other::Row, twin_a::Row, twin_b::Row, mycrate::Row, mycrate::names::mycrate::Row], looks: [] } }
