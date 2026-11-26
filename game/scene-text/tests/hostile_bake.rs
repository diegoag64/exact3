//! Hostile compact inputs finish before expanding work they cannot publish.

#![cfg(debug_assertions)]

mod common;

use common::{Listed, ProbeGame};
use exact_game_core::authoring::{describe, Form, Member, Node, Role, Tool};
use exact_game_core::data::fnv1a;
use exact_game_scene_text::{bake_counted, bake_schema_within, check, Desc};

/// `s0` is empty; each later scene includes its predecessor twice.
fn empty_chain(n: usize) -> String {
    let mut text = String::from("scene s0\n");
    for i in 1..=n {
        text += &format!("scene s{i}\n  use s{} a\n  use s{} b\n", i - 1, i - 1);
    }
    text
}

/// The stated bound is one bake instance per authored part when every part is
/// empty. Candidate include expansions are 8 and 64, eightfold apart.
fn empty_work(n: usize) -> u64 {
    let desc = common::probe();
    let verdict = check(&desc, &[("empty.scene".into(), empty_chain(n))]);
    assert_eq!(verdict.report(), "");
    let (bundle, work) = bake_counted(&desc, &verdict);
    let bundle = bundle.expect("an empty bake finishes");
    assert!(bundle.parts.iter().all(|part| part.nodes.is_empty()));
    assert!(
        work.instances <= (n + 1) as u64,
        "{} instances for {} authored parts",
        work.instances,
        n + 1
    );
    work.instances
}

#[test]
fn empty_include_expansion_is_bounded_before_it_is_built() {
    let counts = [3, 6].map(empty_work);
    println!("empty include instances: {counts:?}");
    assert_eq!(empty_work(31), 32);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_empty_include_trees_expanded_are_refused() {
    let desc = common::probe();
    let n = 6;
    let verdict = check(&desc, &[("empty.scene".into(), empty_chain(n))]);
    let (_, work) = exact_game_scene_text::bake_empty_expanded_counted(&desc, &verdict);
    assert!(
        work.instances > (n + 1) as u64,
        "the mutation did no excess work"
    );
}

/// A listed row `R0` is empty; each later record has two fields of the prior
/// record, so its wire shape is about twice as large at each level.
fn schemas(n: usize) -> Desc {
    let mut d = describe::<ProbeGame, Listed>().expect("described");
    let mut prior = None;
    for i in 0..n {
        let name = format!("R{i}");
        let members = prior.map_or_else(Vec::new, |node| {
            [1, 2]
                .map(|tag| Member {
                    tag,
                    name: format!("f{tag}"),
                    node,
                    ..Member::default()
                })
                .to_vec()
        });
        d.nodes.push(Node::Record(
            fnv1a(name.as_bytes()),
            vec![name.clone(), name.clone()],
            Form::Named,
            members,
        ));
        prior = Some(d.nodes.len() as u32 - 1);
    }
    let node = prior.expect("at least one schema");
    d.tools.push(Tool {
        role: Role::Row,
        node,
        path: format!("R{}", n - 1),
    });
    Desc::read(&d.export()).expect("the compact description reads")
}

fn table(n: usize) -> (Desc, exact_game_scene_text::Verdict) {
    let desc = schemas(n);
    let text = format!("table of R{}\n", n - 1);
    let verdict = check(&desc, &[("rows.scene".into(), text)]);
    assert_eq!(verdict.report(), "");
    (desc, verdict)
}

/// R7's encoded shape is 4,331 bytes; R10 is 34,795 bytes, more than eight
/// times R7 minus fixed framing. The larger is refused before it is expanded.
#[test]
fn expanded_schema_bytes_are_bounded_before_shape_construction() {
    let held = 4_331;
    let (small_desc, small) = table(8);
    bake_schema_within(&small_desc, &small, held).expect("at the schema ceiling");
    let (large_desc, large) = table(11);
    let refused = match bake_schema_within(&large_desc, &large, held) {
        Ok(_) => panic!("a shape past the ceiling baked"),
        Err(refused) => refused,
    };
    assert!(
        refused.contains("4,331") || refused.contains("4331"),
        "{refused}"
    );
}

/// Description sizes 4 and 32 are eightfold apart. Each description node is
/// counted at most once before the larger schema is refused.
#[test]
fn schema_admission_visits_each_description_node_once() {
    for n in [4, 32] {
        let (desc, verdict) = table(n);
        let (result, work) = bake_counted(&desc, &verdict);
        assert!(work.shape_nodes <= n as u64, "{n}: {work:?}");
        assert_eq!(result.is_ok(), n == 4);
    }
}

/// An enum whose variants all name one admitted record node, carried inside a
/// listed record so its complete wire shape is baked.
fn shared_variants(n: usize) -> (Desc, exact_game_scene_text::Verdict) {
    let mut d = describe::<ProbeGame, Listed>().expect("described");
    let leaf = d.nodes.len() as u32;
    d.nodes.push(Node::Leaf(1));
    let shared = d.nodes.len() as u32;
    d.nodes.push(Node::Record(
        fnv1a(b"SharedVariant"),
        vec!["SharedVariant".into(), "SharedVariant".into()],
        Form::Named,
        vec![Member {
            tag: 1,
            name: "value".into(),
            node: leaf,
            ..Member::default()
        }],
    ));
    let variants = (0..n)
        .map(|i| Member {
            tag: i as u32 + 1,
            name: format!("v{i}"),
            node: shared,
            ..Member::default()
        })
        .collect();
    let choice = d.nodes.len() as u32;
    d.nodes.push(Node::Enum(
        fnv1a(b"SharedChoice"),
        vec!["SharedChoice".into(), "SharedChoice".into()],
        variants,
    ));
    let row = d.nodes.len() as u32;
    d.nodes.push(Node::Record(
        fnv1a(b"SharedRow"),
        vec!["SharedRow".into(), "SharedRow".into()],
        Form::Named,
        vec![Member {
            tag: 1,
            name: "choice".into(),
            node: choice,
            ..Member::default()
        }],
    ));
    d.tools.push(Tool {
        role: Role::Row,
        node: row,
        path: "SharedRow".into(),
    });
    let desc = Desc::read(&d.export()).expect("the shared description reads");
    let verdict = check(
        &desc,
        &[("rows.scene".into(), "table of SharedRow\n".into())],
    );
    assert_eq!(verdict.report(), "");
    (desc, verdict)
}

#[test]
fn shared_variant_records_are_taken_from_the_shape_memo() {
    for n in [4, 32] {
        let (desc, verdict) = shared_variants(n);
        let (result, work) = bake_counted(&desc, &verdict);
        result.expect("the shared schema bakes");
        assert_eq!(work.shape_nodes, 4, "{n} variants: {work:?}");
    }
}

#[test]
fn seeded_shared_variant_records_scanned_each_time_are_refused() {
    let (desc, verdict) = shared_variants(32);
    let (result, work) = exact_game_scene_text::bake_variants_scanned_counted(&desc, &verdict);
    result.expect("the seeded schema still bakes");
    assert!(work.shape_nodes > 4, "the mutation did no excess work");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_schema_ceiling_skipped_is_refused() {
    let held = 4_331;
    let (desc, verdict) = table(11);
    assert!(
        exact_game_scene_text::bake_schema_unchecked(&desc, &verdict, held).is_ok(),
        "the unchecked mutation should construct the oversized shape"
    );
}
