//! Every property the core admits, on every node kind it admits, under every parent
//! kind, run through both engines.
//!
//! Node kinds come from the kernel's node enum and style properties from the kernel's
//! style table (`kernel/tables/schema.json`), each kept where the core admits its key;
//! the value forms come from the property's codec. Each case compares the applied scene,
//! every frame, the scroll range moved by `End` and `Offset`, and the recorded turns of a
//! computed edit and of a repeated equal store. A case is equal, unit, or refused by key. An
//! admitted case that differs, or that neither engine opens, fails.
use super::*;
use exact_kernel::NodeType;
use serde_json::Value;

/// A value as written in source: a bare number or a quoted string.
#[derive(Clone)]
enum Form {
    Num(&'static str),
    Str(String),
}

impl Form {
    fn source(&self) -> String {
        match self {
            Form::Num(n) => (*n).to_owned(),
            Form::Str(s) => format!("{s:?}"),
        }
    }
}

/// Where a declaration is written: an attribute of the node or of one of its parts.
#[derive(Clone)]
enum Site {
    /// No declaration: the node kind under each parent as it stands.
    Bare,
    Attribute(String),
    Part(&'static str, &'static str),
}

#[derive(Clone)]
struct Property {
    /// The plan key the census uses for it.
    key: String,
    site: Site,
    forms: Vec<Form>,
    /// Written beside the declaration in a second set of cases (a border's style).
    paired: Option<String>,
}

fn schema() -> Value {
    serde_json::from_str(include_str!("../../../../kernel/tables/schema.json")).unwrap()
}

/// The source attribute of a kernel style field.
fn attribute(field: &str) -> String {
    match field {
        "text_color" => "color".into(),
        "position_type" => "position".into(),
        f if f.starts_with("border_style_") => {
            format!("border-{}-style", &f["border_style_".len()..])
        }
        f => match f.strip_prefix("border_width_") {
            Some(edge) => format!("border-{edge}-width"),
            None => f.replace('_', "-"),
        },
    }
}

/// The value forms of a codec: valid, signed, percentage and keyword forms.
fn forms(style: &Value, enums: &Value) -> Option<Vec<Form>> {
    use Form::{Num, Str};
    let s = |v: &str| Str(v.to_owned());
    let codec = style["codec"].as_str()?;
    Some(match codec {
        "dimension" => {
            let mut forms = vec![Num("12"), Num("-7"), s("25%")];
            if style["admitsAuto"] == true {
                forms.push(s("auto"));
            }
            forms
        }
        "f32" => vec![Num("0"), Num("2.5")],
        "u16" => vec![Num("700")],
        "color" => vec![s("#336699"), s("light-dark(#111111, #eeeeee)")],
        "box-shadow" => vec![s("none"), s("0 1px 2px #000000")],
        enumeration => {
            let name = enumeration.strip_prefix("enum:")?;
            let values = enums[name]["values"].as_array()?;
            values.iter().map(|v| s(v.as_str().unwrap())).collect()
        }
    })
}

/// The source forms of each node kind; an admitted kind without one is a failure. A
/// case is labelled by the kind its target compiles to.
fn tags(kind: NodeType) -> &'static [&'static str] {
    match kind.name() {
        "View" => &["view"],
        "Text" => &["text \"label\""],
        "ScrollView" => &["scroll"],
        "Pressable" => &["link"],
        "Control" => &[
            "button \"Go\"",
            "input type=\"checkbox\" aria-label=\"Check\"",
        ],
        "TextInput" => &["input aria-label=\"Name\""],
        "Image" => &["image \"/first.svg\" alt=\"Picture\""],
        _ => &[],
    }
}

/// What a container child holds, so that its box has content and a scroll a range.
fn content(kind: NodeType) -> &'static str {
    match kind.name() {
        "View" => "text \"inner\"",
        "Pressable" => "text \"Go\"",
        "ScrollView" => "view height=120",
        _ => "",
    }
}

const PARENTS: [(&str, &str); 5] = [
    ("block", "view"),
    ("row", "row"),
    ("column", "column"),
    ("scroll", "scroll testId=\"port\""),
    ("chain", "view"),
];
const BOXES: [&str; 3] = ["", " padding=3", " border-width=2"];
const SIZES: [&str; 3] = [" width=200 height=60", "", " width=\"50%\" height=\"50%\""];

/// The properties newly admitted on this path that are props rather than styles.
const PROPS: [(&str, &[&str]); 3] = [
    ("href", &["", "/a", "https://example.org/"]),
    ("placeholder", &["Name"]),
    ("value", &["typed"]),
];

fn missing(source: &str) -> Option<Vec<String>> {
    let plan = contract::compile(source).ok()?;
    Some(match exact_core_link::admit(&plan) {
        Ok(a) => a.missing.keys().cloned().collect(),
        Err(e) => vec![e],
    })
}

/// The node kinds whose key the core admits, by retyping a probe plan's node.
fn admitted_kinds() -> Vec<NodeType> {
    let base = contract::compile("component App\n  view\n    view\n      view\n").unwrap();
    let last = base.nodes.len() - 1;
    NodeType::ALL
        .into_iter()
        .filter(|&kind| {
            let mut plan = base.clone();
            plan.nodes.to_mut()[last].node_type = kind as u8;
            let key = format!("node.{}", kind.name());
            exact_core_link::admit(&plan).is_ok_and(|a| !a.missing.contains_key(&key))
        })
        .collect()
}

/// The style rows of the kernel's table whose key the core admits on some form, and the
/// listed props.
fn admitted_properties() -> (Vec<Property>, Vec<String>) {
    let schema = schema();
    let mut kept = vec![Property {
        key: "bare".into(),
        site: Site::Bare,
        forms: vec![Form::Num("0")],
        paired: None,
    }];
    let mut unwritten = Vec::new();
    for style in schema["styles"].as_array().unwrap() {
        let field = style["field"].as_str().unwrap();
        let Some(forms) = forms(style, &schema["enums"]) else {
            continue;
        };
        let key = format!("style.{field}");
        let site = if field == "placeholder_color" {
            Site::Part("::placeholder", "color")
        } else {
            Site::Attribute(attribute(field))
        };
        let probe = |form: &Form| {
            match &site {
            Site::Bare => unreachable!(),
            Site::Attribute(a) => format!("component App\n  view\n    view {a}={}\n", form.source()),
            Site::Part(part, a) => format!(
                "component App\n  view\n    input aria-label=\"Name\"\n      {part}\n        {a}={}\n",
                form.source()
            ),
        }
        };
        let found: Vec<_> = forms.iter().filter_map(|f| missing(&probe(f))).collect();
        if found.is_empty() {
            unwritten.push(key);
            continue;
        }
        if found.iter().all(|m| m.contains(&key)) {
            continue;
        }
        let paired = match field {
            "top" | "right" | "bottom" | "left" => Some(" position=\"relative\"".to_owned()),
            f => f
                .strip_prefix("border_width_")
                .map(|edge| format!(" border-{edge}-style=\"solid\"")),
        };
        kept.push(Property {
            key,
            site,
            forms,
            paired,
        });
    }
    for (name, values) in PROPS {
        kept.push(Property {
            key: format!("prop.{name}"),
            site: Site::Attribute(name.into()),
            forms: values.iter().map(|v| Form::Str((*v).into())).collect(),
            paired: None,
        });
    }
    (kept, unwritten)
}

/// The kind the node with test id `target` compiled to.
fn compiled_kind(source: &str) -> String {
    let Ok(p) = contract::compile(source) else {
        return "uncompiled".into();
    };
    for n in p.nodes.iter() {
        for b in n.bindings.iter().map(|id| p.binding(id)) {
            let target = b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_kernel::PropId::TestId as u16
                && exact_core_plan::direct(p.code(b.expr), exact_plan::Opcode::Str)
                    .is_some_and(|s| p.str(exact_plan::StrId(s)) == "target");
            if target {
                return NodeType::from_wire(n.node_type)
                    .map_or("unknown".into(), |k| k.name().into());
            }
        }
    }
    "missing".into()
}

struct Case {
    name: String,
    property: String,
    parent: &'static str,
    witness: String,
    shape: u64,
    source: String,
    edits: usize,
    ports: Vec<&'static str>,
}

fn source(
    (kind, tag): (NodeType, &str),
    property: &Property,
    value: &str,
    paired: &str,
    edit: Option<&Form>,
    (parent, boxing, size): (usize, &str, &str),
) -> String {
    let mut s = String::from("component App\n");
    let written = match edit {
        Some(edit) => {
            s += &format!(
                "  state v = {value}\n  action go(value: string)\n    v = {}\n",
                edit.source()
            );
            "v".to_owned()
        }
        None => value.to_owned(),
    };
    // A scroll container needs a bounded height to compile.
    let size = match (PARENTS[parent].0, size) {
        ("scroll", "") => " height=60".to_owned(),
        ("scroll", s) => s.replace("height=\"50%\"", "height=60"),
        (_, s) => s.to_owned(),
    };
    // A computed case holds its edit label beside the parent, under one root column.
    let mut root = s + "  view\n";
    if edit.is_some() {
        root += "    column\n";
    }
    let mut s = format!("    {}{size}{boxing}\n", PARENTS[parent].1);
    let chain = PARENTS[parent].0 == "chain";
    let pad = if chain {
        s += "      view\n        view\n";
        " ".repeat(10)
    } else {
        " ".repeat(6)
    };
    let declaration = match &property.site {
        Site::Attribute(a) => format!(" {a}={written}"),
        Site::Part(..) | Site::Bare => String::new(),
    };
    // A scroll child is bounded unless its own height is the declaration.
    let bound = match &property.site {
        Site::Attribute(a) if a == "height" => "",
        _ if kind == NodeType::ScrollView => " height=40",
        _ => "",
    };
    s += &format!("{pad}{tag}{bound}{declaration}{paired} testId=\"target\"\n");
    if let Site::Part(part, a) = &property.site {
        s += &format!("{pad}  {part}\n{pad}    {a}={written}\n");
    }
    if !content(kind).is_empty() {
        s += &format!("{pad}  {}\n", content(kind));
    }
    if !chain {
        s += "      text \"after\"\n";
    }
    if edit.is_some() {
        s += "    text \"edit\" input=go testId=\"label\"\n";
    }
    let indent = if edit.is_some() { "  " } else { "" };
    for line in s.lines() {
        root += &format!("{indent}{line}\n");
    }
    root
}

fn cases(kinds: &[NodeType], properties: &[Property]) -> Vec<Case> {
    let mut cases = Vec::new();
    for (kind, tag) in kinds
        .iter()
        .flat_map(|&k| tags(k).iter().map(move |t| (k, *t)))
    {
        for property in properties {
            let pairs = std::iter::once("").chain(property.paired.as_deref());
            for paired in pairs {
                for (i, form) in property.forms.iter().enumerate() {
                    let value = form.source();
                    let edit = &property.forms[(i + 1) % property.forms.len()];
                    for parent in 0..PARENTS.len() {
                        let bare = matches!(property.site, Site::Bare);
                        let mut ports = vec!["port"];
                        if kind == NodeType::ScrollView {
                            ports.push("target");
                        }
                        // The static form under every box and size; the computed form
                        // with each parent's plain automatic box.
                        let mut shapes: Vec<_> = BOXES
                            .iter()
                            .flat_map(|b| SIZES.iter().map(move |s| (*b, *s, None)))
                            .collect();
                        if !bare {
                            shapes.push(("", "", Some(edit)));
                        }
                        for (boxing, size, edit) in shapes {
                            let mode = if edit.is_some() { "computed" } else { "static" };
                            cases.push(Case {
                                witness: format!(
                                    "{tag}\t{}{paired}\t{value}\t{mode}",
                                    property.key
                                ),
                                shape: 1
                                    << (parent * 9
                                        + BOXES.iter().position(|&b| b == boxing).unwrap() * 3
                                        + SIZES.iter().position(|&s| s == size).unwrap()),
                                name: format!(
                                    "{}{paired}\t{value}\t{mode}\t{}{size}{boxing}",
                                    property.key, PARENTS[parent].0
                                ),
                                property: property.key.clone(),
                                parent: PARENTS[parent].0,
                                source: source(
                                    (kind, tag),
                                    property,
                                    &value,
                                    paired,
                                    edit,
                                    (parent, boxing, size),
                                ),
                                edits: if edit.is_some() { 2 } else { 0 },
                                ports: ports.clone(),
                            });
                        }
                    }
                }
            }
        }
    }
    cases
}

fn class(outcome: &generated::Outcome) -> usize {
    match outcome {
        generated::Outcome::Uncompiled => 4,
        generated::Outcome::Refused(_) => 3,
        generated::Outcome::Ran(run) if run.refused => 2,
        generated::Outcome::Ran(run) => run.class(),
    }
}

/// The matrix's cases on the default catalogue: equal, within the unit, and differing
/// (each differing case a row of the work list).
const MATRIX: (usize, usize, usize) = (6120, 34504, 2202);

#[test]
fn every_admitted_property_on_every_node_kind_and_parent_matches_the_current_engine() {
    let kinds = admitted_kinds();
    let mut failures: Vec<String> = kinds
        .iter()
        .filter(|k| tags(**k).is_empty())
        .map(|k| format!("admitted node kind {} has no source form", k.name()))
        .collect();
    let kinds: Vec<_> = kinds.into_iter().filter(|k| !tags(*k).is_empty()).collect();
    let (properties, unwritten) = admitted_properties();
    let all = cases(&kinds, &properties);
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(12);
    let results: Vec<(usize, String, generated::Outcome)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|t| {
                let all = &all;
                std::thread::Builder::new()
                    .stack_size(16 << 20)
                    .spawn_scoped(scope, move || {
                        (t..all.len())
                            .step_by(threads)
                            .map(|i| {
                                let c = &all[i];
                                let kind = compiled_kind(&c.source);
                                (i, kind, generated::scrolled(&c.source, c.edits, &c.ports))
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap()
            })
            .collect();
        let mut out: Vec<_> = workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect();
        out.sort_by_key(|r| r.0);
        out
    });
    // The cases equal on main, by witness, with a mask of parent shapes per catalogue.
    let column = generated::catalogue_column();
    let mut expected: BTreeMap<_, _> = include_str!("../equal-matrix.tsv")
        .lines()
        .map(|line| {
            let (name, mask) = line.rsplit_once('\t').unwrap();
            (
                name,
                u64::from_str_radix(mask.split_whitespace().nth(column).unwrap(), 16).unwrap(),
            )
        })
        .collect();
    let mut tally = Tally::default();
    let mut grid: BTreeMap<(String, &str), [usize; 5]> = BTreeMap::new();
    let mut compiled: BTreeMap<String, usize> = BTreeMap::new();
    for (i, kind, outcome) in results {
        let case = &all[i];
        let c = class(&outcome);
        // A shape equal on main still runs: its frames agree, or the work list names it.
        if c <= 2 {
            if let Some(mask) = expected.get_mut(case.witness.as_str()) {
                *mask &= !case.shape;
            }
        }
        grid.entry((case.property.clone(), case.parent))
            .or_default()[c] += 1;
        *compiled.entry(case.property.clone()).or_default() += usize::from(c != 4);
        tally.note(&format!("{kind}\t{}", case.name), outcome);
    }
    println!(
        "node kinds: {:?}",
        kinds.iter().map(|k| k.name()).collect::<Vec<_>>()
    );
    println!("style rows with no source form: {unwritten:?}");
    println!("property\tparent\tequal\tunit\tdiffers\trefused\tuncompiled");
    for ((property, parent), [e, unit, d, r, u]) in &grid {
        println!("{property}\t{parent}\t{e}\t{unit}\t{d}\t{r}\t{u}");
    }
    for (property, n) in compiled {
        if n == 0 {
            failures.push(format!("{property}: no case compiled"));
        }
    }
    for (name, mask) in expected.into_iter().filter(|(_, mask)| *mask != 0) {
        failures.push(format!(
            "{name}: parent shapes {mask:x} were equal on main and are refused now"
        ));
    }
    // The counts LLP 1190 states for the default catalogue.
    let counts = (tally.equal, tally.unit, tally.differ.len());
    if exact_core_plan::CATALOGUE.is_empty() && counts != MATRIX {
        failures.push(format!(
            "matrix: {counts:?} equal, unit and differing, against {MATRIX:?}"
        ));
    }
    failures.extend(tally.check(
        "matrix",
        if exact_core_plan::CATALOGUE.is_empty() {
            7516
        } else {
            5000
        },
    ));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
