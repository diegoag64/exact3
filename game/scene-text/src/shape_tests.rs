//! Generates every constructor nesting through three containers, counting the row.
//! The manifest is an independent value recipe consumed by the real session tests.
use crate::Desc;
use exact_game_core::authoring::{Description, Form, Member, Node, Role, Tool, FORMAT};
use std::fmt::Write;

fn member(name: &str, node: u32, tag: u32) -> Member {
    Member {
        name: name.into(),
        node,
        tag,
        ..Member::default()
    }
}

fn record(nodes: &mut Vec<Node>, form: Form, fields: Vec<Member>) -> u32 {
    let at = nodes.len() as u32;
    nodes.push(Node::Record(
        at as u64 + 1,
        vec![format!("N{at}"); 2],
        form,
        fields,
    ));
    at
}

fn push(nodes: &mut Vec<Node>, node: Node) -> u32 {
    let at = nodes.len() as u32;
    nodes.push(node);
    at
}

fn make(recipe: &[usize]) -> Description {
    let mut nodes = Vec::new();
    let mut at = match recipe[0] {
        k @ 0..=10 => push(&mut nodes, Node::Leaf(k as u8)),
        11 | 16 => push(&mut nodes, Node::Str(Some(32))),
        17 => push(&mut nodes, Node::Leaf(8)),
        18 | 19 => push(&mut nodes, Node::Leaf(3)),
        12 => {
            let unit = record(&mut nodes, Form::Unit, vec![]);
            push(
                &mut nodes,
                Node::Enum(
                    99,
                    vec!["Choice".into(); 2],
                    vec![member("Off", unit, 0), member("On", unit, 1)],
                ),
            )
        }
        13..=15 => record(
            &mut nodes,
            [Form::Unit, Form::Named, Form::Positional][recipe[0] - 13],
            vec![],
        ),
        _ => unreachable!(),
    };
    for &kind in &recipe[1..] {
        at = match kind {
            0 => push(&mut nodes, Node::Array { item: at, n: 2 }),
            1 => push(
                &mut nodes,
                Node::Seq {
                    item: at,
                    cap: Some(4),
                },
            ),
            2 => record(
                &mut nodes,
                Form::Named,
                vec![member("a", at, 0), member("b", at, 1)],
            ),
            3 => record(
                &mut nodes,
                Form::Positional,
                vec![member("0", at, 0), member("1", at, 1)],
            ),
            4 => record(&mut nodes, Form::Positional, vec![member("0", at, 0)]),
            5..=7 => {
                let (form, fields) = match kind {
                    5 => (Form::Positional, vec![member("0", at, 0)]),
                    6 => (
                        Form::Positional,
                        vec![member("0", at, 0), member("1", at, 1)],
                    ),
                    _ => (Form::Named, vec![member("a", at, 0), member("b", at, 1)]),
                };
                let payload = record(&mut nodes, form, fields);
                let id = nodes.len() as u64 + 1;
                push(
                    &mut nodes,
                    Node::Enum(
                        id,
                        vec!["Choice".into(); 2],
                        vec![member("One", payload, 0)],
                    ),
                )
            }
            8 => push(&mut nodes, Node::Option(at)),
            9 | 10 => {
                let string = push(&mut nodes, Node::Str(Some(32)));
                let mut fields = vec![member("a", at, 0), member("b", string, 1)];
                if kind == 10 {
                    let flag = push(&mut nodes, Node::Leaf(0));
                    fields.push(member("c", flag, 2));
                }
                record(&mut nodes, Form::Named, fields)
            }
            _ => unreachable!(),
        };
    }
    let guard = push(&mut nodes, Node::Leaf(3));
    let row = record(
        &mut nodes,
        Form::Named,
        vec![member("guard", guard, 0), member("p", at, 1)],
    );
    if let Node::Record(_, names, _, _) = &mut nodes[row as usize] {
        *names = vec!["Row".into(); 2];
    }
    Description {
        format: FORMAT,
        hz: 60,
        chance: 0,
        lists: vec![],
        columns: vec![],
        tools: vec![Tool {
            role: Role::Row,
            node: row,
            path: "Row".into(),
        }],
        nodes,
        assets: vec![],
    }
}

// Exhaustive over the interface: a new constructor or form must get a value recipe.
fn bytes(nodes: &[Node], at: u32, scalar: usize) -> Vec<u8> {
    if at == 0 {
        match scalar {
            16 => {
                let text = b"x//\"\n";
                return [(text.len() as u32).to_le_bytes().as_slice(), text].concat();
            }
            17 => return (-1i64).to_le_bytes().to_vec(),
            18 => return 16u32.to_le_bytes().to_vec(),
            19 => return 1000u32.to_le_bytes().to_vec(),
            _ => {}
        }
    }
    match &nodes[at as usize] {
        Node::Hint { node, .. } => bytes(nodes, *node, scalar),
        Node::Leaf(k) => match k {
            0 => vec![0],
            1..=8 => 1u64.to_le_bytes()[..[1, 1, 2, 4, 8, 1, 2, 4, 8][*k as usize]].to_vec(),
            9 => 1f32.to_le_bytes().to_vec(),
            10 => 1f64.to_le_bytes().to_vec(),
            _ => unreachable!(),
        },
        Node::Str(_) => [1u32.to_le_bytes().as_slice(), b"x"].concat(),
        Node::Array { item, n } => bytes(nodes, *item, scalar).repeat(*n as usize),
        Node::Seq { item, .. } => [
            2u32.to_le_bytes().to_vec(),
            bytes(nodes, *item, scalar).repeat(2),
        ]
        .concat(),
        Node::Option(item) => [vec![1], bytes(nodes, *item, scalar)].concat(),
        Node::Record(_, _, form, members) => {
            match form {
                Form::Named | Form::Positional | Form::Unit => {}
            }
            members
                .iter()
                .flat_map(|m| bytes(nodes, m.node, scalar))
                .collect()
        }
        Node::Enum(_, _, variants) => [
            variants[0].tag.to_le_bytes().to_vec(),
            bytes(nodes, variants[0].node, scalar),
        ]
        .concat(),
    }
}

#[test]
fn generated_row_descriptions() {
    let mut recipes = Vec::new();
    for scalar in 0..20 {
        recipes.push(vec![scalar]);
        for a in 0..11 {
            recipes.push(vec![scalar, a]);
            for b in 0..11 {
                recipes.push(vec![scalar, a, b]);
            }
        }
    }
    let mut manifest = String::new();
    for (i, recipe) in recipes.iter().enumerate() {
        let mut d = make(recipe);
        if std::env::var_os("TUNE_LOOK_BLOCKS").is_some() {
            d.tools[0].role = Role::Look;
        }
        for mode in ["required", "default"] {
            if mode == "default" {
                let row = d.tools[0].node as usize;
                let Node::Record(_, _, _, members) = &d.nodes[row] else {
                    unreachable!()
                };
                let default = bytes(&d.nodes, members[1].node, recipe[0]);
                let Node::Record(_, _, _, members) = &mut d.nodes[row] else {
                    unreachable!()
                };
                members[1].defaulted = true;
                members[1].default = default;
            }
            let exported = d.export();
            Desc::read(&exported).unwrap();
            if recipe == &[9] && mode == "default" {
                let mut collapsed = d.clone();
                let Node::Record(_, _, _, fields) = collapsed.nodes.last_mut().unwrap() else {
                    unreachable!()
                };
                fields[1].default = 2f32.to_le_bytes().to_vec();
                if let Ok(dir) = std::env::var("TUNE_SHAPES") {
                    std::fs::write(format!("{dir}/collapsed"), collapsed.export()).unwrap();
                }
            }
            if let Ok(dir) = std::env::var("TUNE_SHAPES") {
                std::fs::write(format!("{dir}/{i}-{mode}"), exported).unwrap();
            }
        }
        let row = d.tools[0].node as usize;
        let Node::Record(_, _, _, members) = &mut d.nodes[row] else {
            unreachable!()
        };
        members.pop();
        if let Ok(dir) = std::env::var("TUNE_SHAPES") {
            std::fs::write(format!("{dir}/{i}-removed"), d.export()).unwrap();
        }
        writeln!(manifest, "{{\"id\":{i},\"recipe\":{recipe:?}}}").unwrap();
    }
    if let Ok(dir) = std::env::var("TUNE_SHAPES") {
        std::fs::write(format!("{dir}/manifest"), manifest).unwrap();
    }
    assert_eq!(recipes.len(), 2660);
}

#[test]
fn empty_defaults_round_trip() {
    for kind in 0..9 {
        let mut d = make(&[3]);
        let value = match kind {
            0..=2 => record(
                &mut d.nodes,
                [Form::Unit, Form::Named, Form::Positional][kind],
                vec![],
            ),
            3 => push(&mut d.nodes, Node::Array { item: 0, n: 0 }),
            4 => push(
                &mut d.nodes,
                Node::Seq {
                    item: 0,
                    cap: Some(4),
                },
            ),
            5 => push(&mut d.nodes, Node::Option(0)),
            _ => {
                let form = [Form::Unit, Form::Named, Form::Positional][kind - 6];
                let payload = record(&mut d.nodes, form, vec![]);
                push(
                    &mut d.nodes,
                    Node::Enum(
                        100,
                        vec!["Choice".into(); 2],
                        vec![member("Empty", payload, 0)],
                    ),
                )
            }
        };
        let default = match kind {
            4 | 6..=8 => vec![0; 4],
            5 => vec![0],
            _ => vec![],
        };
        let field = Member {
            defaulted: true,
            default,
            ..member("p", value, 0)
        };
        let row = record(&mut d.nodes, Form::Named, vec![field.clone()]);
        d.tools[0].node = row;
        d.tools[0].path = format!("N{row}");
        let desc = Desc::read(&d.export()).unwrap();
        let text = crate::describe::default_text(&desc, &field).unwrap();
        let absent = vec![(
            "row.scene".into(),
            format!("table of N{row}\n  clear {{}}\n"),
        )];
        let present = vec![(
            "row.scene".into(),
            format!("table of N{row}\n  clear {{ p: {text} }}\n"),
        )];
        assert!(
            crate::check(&desc, &present).diagnostics.is_empty(),
            "{kind}: {text}"
        );
        assert!(
            crate::inspect::same(&desc, &absent, &present),
            "{kind}: {text}"
        );
    }
}

#[test]
fn model_walk_descriptions() {
    let mut d = make(&[9, 2]);
    if std::env::var_os("TUNE_LOOK_BLOCKS").is_some() {
        d.tools[0].role = Role::Look;
    }
    let row = d.tools[0].node as usize;
    let Node::Record(_, _, _, fields) = &d.nodes[row] else {
        unreachable!()
    };
    let p = fields[1].node as usize;
    let Node::Record(_, _, _, fields) = &mut d.nodes[p] else {
        unreachable!()
    };
    for field in fields {
        field.defaulted = true;
        field.default = 1f32.to_le_bytes().to_vec();
    }
    let Node::Record(_, _, _, fields) = &mut d.nodes[row] else {
        unreachable!()
    };
    fields[1].defaulted = true;
    fields[1].default = 1f32.to_le_bytes().repeat(2);
    let mut extra = member("extra", 0, 2);
    extra.defaulted = true;
    extra.default = 5f32.to_le_bytes().to_vec();
    fields.push(extra);
    for mode in ["walk", "removed", "integer"] {
        let mut candidate = d.clone();
        if mode == "removed" {
            let Node::Record(_, _, _, fields) = &mut candidate.nodes[row] else {
                unreachable!()
            };
            fields.remove(1);
        }
        if mode == "integer" {
            candidate.nodes[0] = Node::Leaf(3);
            let Node::Record(_, _, _, fields) = &mut candidate.nodes[p] else {
                unreachable!()
            };
            for field in fields {
                field.default = 1u32.to_le_bytes().to_vec();
            }
            let Node::Record(_, _, _, fields) = &mut candidate.nodes[row] else {
                unreachable!()
            };
            fields[1].default = 1u32.to_le_bytes().repeat(2);
            fields[2].default = 5u32.to_le_bytes().to_vec();
        }
        let exported = candidate.export();
        Desc::read(&exported).unwrap();
        if let Ok(dir) = std::env::var("TUNE_WALKS") {
            std::fs::write(format!("{dir}/{mode}"), exported).unwrap();
        }
    }
}
