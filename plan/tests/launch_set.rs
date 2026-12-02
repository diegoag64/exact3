//! The launch set over plans built as the compiler writes Notes (LLP 1162.000 D3): the rows
//! and refusals it derives, each seed a set the check refuses, and its cost law. The
//! equality with what `Open` asks is `exact-loader`'s `launch` test, over compiled apps.
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::launch_set::{Launch, LaunchRow, LaunchSet, LAUNCH_ROWS};
use exact_plan::{Opcode, Plan, SlotsId, Stdlib, TypeKind, Value};

type Set = LaunchSet<String>;

fn literal(v: Value) -> Launch {
    Launch::Literal(v)
}

fn text(s: &str) -> Launch {
    literal(Value::str(s))
}

/// What Notes' plan holds, as the compiler wrote it: `isOpen`, `openId`, `list`, `detail`,
/// and `rename` (`PATCH`, a JSON body) for `extra` to ask from a resource; then `extra`
/// adds rows given the router slot.
fn notes(extra: impl FnOnce(&mut PlanBuilder, SlotsId)) -> Plan {
    let mut b = PlanBuilder::new(0, 1);
    let (string, boolean) = (b.primitive(TypeKind::String), b.primitive(TypeKind::Bool));
    let unit = b.constant(&Value::Unit);
    let router = b.record("Router", &[("tab", string)]);
    let nav = b.slot("nav", router, unit);
    b.set_router(nav);
    let notes = b.route("notes", "/", None, false, false);
    b.route("note", "/notes/:id", Some(notes), false, false);
    b.route("notfound", "", None, false, true);
    let (note, empty) = (b.str("note"), b.str(""));
    let mut a = Asm::new();
    let (no, end) = (a.label(), a.label());
    a.load_slot(nav).call(Stdlib::Top).field(1).str(note);
    a.simple(Opcode::Eq)
        .bind_local()
        .load_local(0)
        .jump_if_false(no)
        .drop_local();
    a.load_slot(nav)
        .call(Stdlib::Top)
        .field(4)
        .field(0)
        .str(empty)
        .simple(Opcode::Ne);
    a.jump(end).place(no).load_local(0).drop_local().place(end);
    let is_open = b.code(a);
    let is_open = b.derive("isOpen", boolean, is_open);
    let mut a = Asm::new();
    a.load_slot(nav).call(Stdlib::Top).field(4).field(0);
    let open_id = b.code(a);
    let open_id = b.derive("openId", string, open_id);
    for (name, params, method, url, body) in [
        (
            "allNotes",
            &[][..],
            "GET",
            "https://notes.example/notes",
            "",
        ),
        (
            "oneNote",
            &["id"][..],
            "GET",
            "https://notes.example/notes/{id}",
            "",
        ),
        (
            "rename",
            &["id"][..],
            "PATCH",
            "https://notes.example/notes/{id}",
            "json",
        ),
    ] {
        let source = b.source(name, &vec![string; params.len()], string);
        let origin = "https://notes.example";
        b.fetch(source, method, url, origin, params, &[], body, "", "");
    }
    b.resource("list", "allNotes", &[], string, None);
    let mut a = Asm::new();
    a.load_derive(open_id);
    let arg = b.code(a);
    let detail = b.resource("detail", "oneNote", &[arg], string, None);
    let mut a = Asm::new();
    a.load_derive(is_open);
    let gate = b.code(a);
    b.set_resource_gate(detail, gate);
    extra(&mut b, nav);
    b.finish().unwrap()
}

/// The check: the set holds rows for exactly `rows`, each a `GET`, and refuses exactly
/// `refused`, each with its reason.
fn holds(set: &Set, rows: &[&str], refused: &[(&str, &str)]) -> Result<(), String> {
    let names: Vec<_> = set.rows.iter().map(|r| r.resource.as_str()).collect();
    let why: Vec<_> = set.refused.iter().map(|(n, w)| (n.as_str(), *w)).collect();
    if names != rows || why != refused {
        return Err(format!("rows {names:?}, refused {why:?}"));
    }
    match set.rows.iter().find(|r| r.method != "GET") {
        Some(r) => Err(format!("{} sends {}", r.resource, r.method)),
        None => Ok(()),
    }
}

#[test]
fn notes_derives_its_list_and_its_gated_detail() {
    let set = Set::derive(&notes(|_, _| {}));
    holds(&set, &["list", "detail"], &[]).unwrap();
    let name = Launch::Eq(Box::new(Launch::RouteName), Box::new(text("note")));
    let id = Launch::Eq(Box::new(Launch::Param(0)), Box::new(text("")));
    let gate = Launch::If(
        Box::new(name.clone()),
        Box::new(Launch::Not(Box::new(id))),
        Box::new(name),
    );
    let accept = vec![("Accept".to_string(), "application/json".to_string())];
    let detail = LaunchRow {
        resource: "detail".to_string(),
        source: "oneNote".into(),
        method: "GET".into(),
        url: "https://notes.example/notes/{id}".into(),
        origin: "https://notes.example".into(),
        headers: accept,
        gate,
        args: vec![("id".into(), Launch::Param(0))],
    };
    assert_eq!(set.rows[1], detail);
    assert_eq!(set.rows[0].gate, literal(Value::Bool(true)));
}

/// A root resource over `rename` is refused as a `PATCH`; the seed is the row a derivation
/// that read no method would hold.
#[test]
fn a_patch_derives_no_row_and_the_seed_is_refused() {
    let plan = notes(|b, _| {
        let id = b.constant(&Value::str("7"));
        let string = b.primitive(TypeKind::String);
        b.resource("renamed", "rename", &[id], string, None);
    });
    let mut set = Set::derive(&plan);
    let refused = [("renamed", "not a GET")];
    holds(&set, &["list", "detail"], &refused).unwrap();
    let mut row = set.rows[1].clone();
    (row.resource, row.method) = ("renamed".into(), "PATCH".into());
    set.rows.push(row);
    set.refused.clear();
    let why = holds(&set, &["list", "detail"], &refused).unwrap_err();
    assert!(why.contains("renamed"), "{why}");
}

/// A gate over state derives no row; the seed is the row a derivation that ignored its gate
/// would hold.
#[test]
fn a_state_gate_derives_no_row_and_the_seed_is_refused() {
    let plan = notes(|b, _| {
        let boolean = b.primitive(TypeKind::Bool);
        let init = b.constant(&Value::Bool(false));
        let flag = b.slot("flag", boolean, init);
        let source = b.source("flagged", &[], boolean);
        b.fetch(
            source,
            "GET",
            "https://x.example/f",
            "https://x.example",
            &[],
            &[],
            "",
            "",
            "",
        );
        let r = b.resource("flagged", "flagged", &[], boolean, None);
        let mut a = Asm::new();
        a.load_slot(flag);
        let gate = b.code(a);
        b.set_resource_gate(r, gate);
    });
    let mut set = Set::derive(&plan);
    let refused = [("flagged", "reads state")];
    holds(&set, &["list", "detail"], &refused).unwrap();
    let mut row = set.rows[0].clone();
    row.resource = "flagged".into();
    set.rows.push(row);
    set.refused.clear();
    assert!(holds(&set, &["list", "detail"], &refused).is_err());
}

/// The row a declared `else source(args)` compiles to is asked only while nothing answers its
/// resource: it derives no row.
#[test]
fn a_placeholder_row_derives_no_row() {
    let plan = notes(|b, _| {
        let string = b.primitive(TypeKind::String);
        let shown = b.resource("shown", "allNotes", &[], string, None);
        let placeholder = b.resource("shown#else", "oneNote", &[], string, None);
        b.set_resource_placeholder(shown, placeholder);
    });
    let refused = [
        ("list", "another resource asks its source"),
        ("shown", "another resource asks its source"),
        ("detail", "another resource asks its source"),
        ("shown#else", "not a root resource"),
    ];
    let mut set = Set::derive(&plan);
    set.refused.sort();
    let mut expected = refused.to_vec();
    expected.sort();
    holds(&set, &[], &expected).unwrap();
}

/// A `GET` with a body is refused by name (the compiler refuses one at the source).
#[test]
fn a_get_with_a_body_derives_no_row() {
    let plan = notes(|b, _| {
        let string = b.primitive(TypeKind::String);
        let source = b.source("bodied", &[], string);
        b.fetch(
            source,
            "GET",
            "https://x.example/b",
            "https://x.example",
            &[],
            &[],
            "json",
            "",
            "",
        );
        b.resource("bodied", "bodied", &[], string, None);
    });
    let set = Set::derive(&plan);
    holds(&set, &["list", "detail"], &[("bodied", "sends a body")]).unwrap();
}

/// A plan of `n` independent root `GET`s.
fn flat(n: usize) -> Plan {
    let mut b = PlanBuilder::new(0, 1);
    let string = b.primitive(TypeKind::String);
    for i in 0..n {
        let name = format!("r{i}");
        let source = b.source(&name, &[], string);
        let url = format!("https://x.example/{i}");
        b.fetch(
            source,
            "GET",
            &url,
            "https://x.example",
            &[],
            &[],
            "",
            "",
            "",
        );
        b.resource(&name, &name, &[], string, None);
    }
    b.finish().unwrap()
}

/// Nine rows derive none; the seed is the nine a derivation without the cap would hold.
#[test]
fn nine_rows_derive_none_and_the_seed_is_refused() {
    let names: Vec<String> = (0..9).map(|i| format!("r{i}")).collect();
    let over: Vec<_> = names
        .iter()
        .map(|n| (n.as_str(), "over the launch set's cap"))
        .collect();
    let mut set = Set::derive(&flat(9));
    holds(&set, &[], &over).unwrap();
    holds(
        &Set::derive(&flat(LAUNCH_ROWS)),
        &names[..8].iter().map(String::as_str).collect::<Vec<_>>(),
        &[],
    )
    .unwrap();
    set.rows = (0..9).flat_map(|_| Set::derive(&flat(1)).rows).collect();
    set.refused.clear();
    assert!(holds(&set, &[], &over).is_err());
}

/// The cost law: deriving reads each resource and each declared source once, and each
/// instruction of a gate and its arguments and each term node a bounded number of times, so
/// every count at `n` rows is `n` times its count at one. Counted at 1 and 8 (eightfold
/// apart), with time beside the counts.
fn linear(derive: fn(&Plan) -> Set, plan: fn(usize) -> Plan) -> Result<(), String> {
    let at = |n| {
        let start = std::time::Instant::now();
        let set = derive(&plan(n));
        let us = start.elapsed().as_micros();
        println!(
            "LAUNCH_SET_WORK=rows:{n}, resources:{}, instructions:{}, nodes:{}, sources:{}, us:{us}",
            set.visits[0], set.visits[1], set.visits[2], set.visits[3]
        );
        (set.rows.len(), set.visits)
    };
    let (one, eight) = (at(1), at(8));
    match (one, eight) {
        ((1, counts), (8, at_eight)) if at_eight == counts.map(|c| 8 * c) => Ok(()),
        _ => Err(format!("at 1: {one:?}, at 8: {eight:?}")),
    }
}

/// [`flat`], each resource gated as Notes' detail is, on the route name, and asking with a
/// path parameter.
fn flat_gated(n: usize) -> Plan {
    let mut b = PlanBuilder::new(0, 1);
    let string = b.primitive(TypeKind::String);
    let unit = b.constant(&Value::Unit);
    let router = b.record("Router", &[("tab", string)]);
    let nav = b.slot("nav", router, unit);
    b.set_router(nav);
    b.route("note", "/notes/:id", None, false, false);
    let note = b.str("note");
    for i in 0..n {
        let name = format!("g{i}");
        let source = b.source(&name, &[string], string);
        let url = format!("https://x.example/{i}/{{id}}");
        b.fetch(
            source,
            "GET",
            &url,
            "https://x.example",
            &["id"],
            &[],
            "",
            "",
            "",
        );
        let mut a = Asm::new();
        a.load_slot(nav).call(Stdlib::Top).field(4).field(0);
        let arg = b.code(a);
        let r = b.resource(&name, &name, &[arg], string, None);
        let mut a = Asm::new();
        a.load_slot(nav)
            .call(Stdlib::Top)
            .field(1)
            .str(note)
            .simple(Opcode::Eq);
        let gate = b.code(a);
        b.set_resource_gate(r, gate);
    }
    b.finish().unwrap()
}

#[test]
fn deriving_is_linear_in_rows_and_the_quadratic_seed_is_refused() {
    // Each selection: gated on the route with a parameter argument, and ungated with none
    // on a plan with no router.
    for plan in [flat_gated, flat] {
        linear(Set::derive, plan).unwrap();
    }
    // The seed: a pass over every resource for each row.
    let quadratic = |plan: &Plan| {
        let mut set = Set::derive(plan);
        for _ in 0..set.rows.len() {
            set.visits[0] += Set::derive(plan).visits[0];
        }
        set
    };
    let why = linear(quadratic, flat_gated).unwrap_err();
    assert!(why.contains("[72, "), "{why}");
    // The seed: a scan of the declared sources from the first for each resource.
    let scanning = |plan: &Plan| {
        let mut set = Set::derive(plan);
        let name = |f: &exact_plan::FetchesRow| plan.str(plan.sources[f.source.0 as usize].name);
        set.visits[3] = (plan.resources.iter())
            .map(|r| {
                (plan
                    .fetches
                    .iter()
                    .position(|f| name(f) == plan.str(r.source)))
            })
            .map(|at| at.unwrap() as u32 + 1)
            .sum();
        set
    };
    let why = linear(scanning, flat).unwrap_err();
    assert!(why.contains("0, 36])"), "{why}");
}
