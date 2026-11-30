mod support;
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use syn::{fold::Fold, visit::Visit};
type Sources = Vec<(&'static str, String)>;
fn sources() -> Sources {
    vec![
        ("api", include_str!("../../api/src/lib.rs").into()),
        (
            "model",
            include_str!("../../../model/src/protocol.rs").into(),
        ),
        (
            "location",
            include_str!("../../../location/src/model.rs").into(),
        ),
        ("model", include_str!("../../../model/src/engine.rs").into()),
        ("model", include_str!("../../../model/src/record.rs").into()),
        (
            "model",
            include_str!("../../../model/src/checkpoint.rs").into(),
        ),
    ]
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Door {
    Default,
    CanvasDraw,
}

impl Door {
    fn includes(self, attrs: &[syn::Attribute]) -> bool {
        attrs
            .iter()
            .filter(|attr| attr.path().is_ident("cfg"))
            .all(|attr| {
                let predicate = attr.parse_args::<syn::Meta>().unwrap();
                // The wire description already records native events as a guarded shape.
                // Only the Canvas 2D selection changes which description is in force.
                if predicate.path().is_ident("exact_canvas_draw") {
                    self == Self::CanvasDraw
                } else if let syn::Meta::List(list) = predicate {
                    if list.path.is_ident("not") && list.tokens.to_string() == "exact_canvas_draw" {
                        return self == Self::Default;
                    }
                    assert!(
                        !list.tokens.to_string().contains("exact_canvas_draw"),
                        "declare how the door inventory selects this Canvas 2D predicate"
                    );
                    true
                } else {
                    true
                }
            })
    }
}
struct StripDocs;
impl Fold for StripDocs {
    fn fold_attributes(&mut self, attrs: Vec<syn::Attribute>) -> Vec<syn::Attribute> {
        attrs
            .into_iter()
            .filter(|a| !a.path().is_ident("doc"))
            .collect()
    }
}
#[derive(Default)]
struct Paths {
    names: Vec<Vec<String>>,
    generics: BTreeSet<String>,
}
impl<'a> Visit<'a> for Paths {
    fn visit_type_param(&mut self, p: &'a syn::TypeParam) {
        self.generics.insert(p.ident.to_string());
        syn::visit::visit_type_param(self, p);
    }
    fn visit_trait_bound(&mut self, bound: &'a syn::TraitBound) {
        self.names.push(
            bound
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect(),
        );
        syn::visit::visit_trait_bound(self, bound);
    }
    fn visit_type_path(&mut self, path: &'a syn::TypePath) {
        self.names.push(
            path.path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect(),
        );
        syn::visit::visit_type_path(self, path);
    }
}
fn imports(tree: &syn::UseTree, prefix: Vec<String>, out: &mut BTreeMap<String, Vec<String>>) {
    match tree {
        syn::UseTree::Path(p) => {
            let mut prefix = prefix;
            prefix.push(p.ident.to_string());
            imports(&p.tree, prefix, out);
        }
        syn::UseTree::Name(n) => {
            let mut path = prefix;
            path.push(n.ident.to_string());
            out.insert(n.ident.to_string(), path);
        }
        syn::UseTree::Rename(n) => {
            let mut path = prefix;
            path.push(n.ident.to_string());
            out.insert(n.rename.to_string(), path);
        }
        syn::UseTree::Group(g) => {
            for t in &g.items {
                imports(t, prefix.clone(), out);
            }
        }
        syn::UseTree::Glob(_) => {}
    }
}
#[derive(Debug)]
struct Declaration {
    shape: String,
    refs: BTreeSet<String>,
    exported: bool,
}
fn declarations(sources: &Sources, door: Door) -> BTreeMap<String, Declaration> {
    let mut raw = Vec::new();
    for (scope, source) in sources {
        let mut parsed = syn::parse_file(source).unwrap();
        parsed.items.retain(|item| {
            let attrs = match item {
                syn::Item::Mod(item) => &item.attrs,
                syn::Item::Use(item) => &item.attrs,
                syn::Item::Enum(item) => &item.attrs,
                syn::Item::Struct(item) => &item.attrs,
                syn::Item::Type(item) => &item.attrs,
                syn::Item::Trait(item) => &item.attrs,
                syn::Item::Impl(item) => &item.attrs,
                syn::Item::Macro(item) => &item.attrs,
                _ => return true,
            };
            door.includes(attrs)
        });
        let mut uses = BTreeMap::new();
        for item in &parsed.items {
            if let syn::Item::Use(u) = item {
                imports(&u.tree, vec![], &mut uses);
            }
        }
        let macros: BTreeMap<_, _> = parsed
            .items
            .iter()
            .filter_map(|i| match i {
                syn::Item::Macro(m) => m
                    .ident
                    .as_ref()
                    .map(|n| (n.to_string(), m.mac.tokens.to_string())),
                _ => None,
            })
            .collect();
        let mut exports = 0;
        for mut item in parsed.items {
            if let syn::Item::Enum(item) = &mut item {
                item.variants = std::mem::take(&mut item.variants)
                    .into_pairs()
                    .filter(|pair| door.includes(&pair.value().attrs))
                    .collect();
            }
            if let syn::Item::Struct(model) = &mut item {
                if model.ident == "Model" {
                    model.fields = match model.fields.clone() {
                        syn::Fields::Named(mut f) => {
                            f.named = f
                                .named
                                .into_iter()
                                .filter(|f| {
                                    f.ident.as_ref().is_some_and(|n| {
                                        ["next_ticket", "generation", "suspended"]
                                            .iter()
                                            .any(|k| n == k)
                                    })
                                })
                                .collect();
                            assert_eq!(
                                f.named.len(),
                                3,
                                "model identity projection needs three fields"
                            );
                            syn::Fields::Named(f)
                        }
                        _ => panic!("model identity needs named fields"),
                    };
                }
            }
            let (name, public) = match &item {
                syn::Item::Mod(m) => (
                    m.ident.to_string(),
                    matches!(m.vis, syn::Visibility::Public(_)),
                ),
                syn::Item::Use(u) if matches!(u.vis, syn::Visibility::Public(_)) => {
                    exports += 1;
                    (format!("export#{exports}"), true)
                }
                syn::Item::Struct(s) => (
                    s.ident.to_string(),
                    matches!(s.vis, syn::Visibility::Public(_)),
                ),
                syn::Item::Enum(e) => (
                    e.ident.to_string(),
                    matches!(e.vis, syn::Visibility::Public(_)),
                ),
                syn::Item::Trait(t) => (
                    t.ident.to_string(),
                    matches!(t.vis, syn::Visibility::Public(_)),
                ),
                syn::Item::Type(t) => (
                    t.ident.to_string(),
                    matches!(t.vis, syn::Visibility::Public(_)),
                ),
                syn::Item::Macro(m)
                    if macros.contains_key(&m.mac.path.to_token_stream().to_string()) =>
                {
                    let body = &macros[&m.mac.path.to_token_stream().to_string()];
                    let tokens: Vec<_> = body.split_whitespace().collect();
                    let names: Vec<_> = tokens
                        .windows(3)
                        .filter(|w| {
                            w[0] == "pub" && ["enum", "struct", "type", "trait"].contains(&w[1])
                        })
                        .map(|w| w[2])
                        .collect();
                    for name in names {
                        raw.push((
                            scope.to_string(),
                            name.into(),
                            format!("{};{}", body, m.to_token_stream()),
                            Vec::new(),
                            true,
                            BTreeSet::new(),
                            uses.clone(),
                        ));
                    }
                    continue;
                }
                syn::Item::Impl(i) if i.self_ty.to_token_stream().to_string() == "DurableState" => {
                    ("DurableStateCodec".into(), true)
                }
                _ => continue,
            };
            let item = StripDocs.fold_item(item);
            let mut paths = Paths::default();
            paths.visit_item(&item);
            raw.push((
                scope.to_string(),
                name,
                item.to_token_stream().to_string(),
                paths.names,
                public,
                paths.generics,
                uses.clone(),
            ));
        }
    }
    let names: BTreeSet<_> = raw
        .iter()
        .map(|(scope, name, ..)| format!("{scope}::{name}"))
        .collect();
    raw.into_iter()
        .map(|(scope, name, shape, paths, exported, generics, uses)| {
            let refs = paths
                .into_iter()
                .filter_map(|mut path| {
                    if let Some(import) = uses.get(&path[0]) {
                        let mut expanded = import.clone();
                        expanded.extend(path.into_iter().skip(1));
                        path = expanded;
                    }
                    let local = format!("{scope}::{}", path[0]);
                    if names.contains(&local) {
                        return Some(local);
                    }
                    let other = match path[0].as_str() {
                        "exact_model" => "model",
                        "exact_location" => "location",
                        "crate" | "self" | "super" => &scope,
                        _ => {
                            if generics.contains(&path[0])
                                || [
                                    "Fn",
                                    "FnMut",
                                    "FnOnce",
                                    "Self",
                                    "std",
                                    "core",
                                    "alloc",
                                    "serde",
                                    "exact_scene",
                                    "u8",
                                    "u16",
                                    "u32",
                                    "u64",
                                    "usize",
                                    "i32",
                                    "i64",
                                    "f32",
                                    "f64",
                                    "bool",
                                    "str",
                                    "String",
                                    "Vec",
                                    "Option",
                                    "Result",
                                    "Box",
                                    "Clone",
                                    "Debug",
                                    "Serialize",
                                    "Deserialize",
                                    "BTreeMap",
                                    "BTreeSet",
                                    "VecDeque",
                                ]
                                .contains(&path[0].as_str())
                            {
                                return None;
                            }
                            return Some(format!("unresolved::{}", path.join("::")));
                        }
                    };
                    let resolved = format!("{other}::{}", path.last().unwrap());
                    Some(if names.contains(&resolved) {
                        resolved
                    } else {
                        format!("unresolved::{resolved}")
                    })
                })
                .collect();
            (
                format!("{scope}::{name}"),
                Declaration {
                    shape,
                    refs,
                    exported,
                },
            )
        })
        .collect()
}
fn inventory(
    sources: &Sources,
    table: &toml::Value,
    door: Door,
) -> (BTreeMap<String, String>, Vec<String>) {
    let all = declarations(sources, door);
    let excludes = table["door_excluded"].as_table().unwrap();
    let mut roots = vec![
        "api::Call",
        "api::Reply",
        "model::Capability",
        "model::CapabilityInfo",
        "model::Verdict",
        "location::Refusal",
        "model::Model",
    ];
    if door == Door::CanvasDraw {
        roots.extend([
            "api::drawing",
            "api::Draws",
            "api::DrawSession",
            "api::DrawIncarnation",
        ]);
    }
    let mut selected: BTreeSet<String> = roots.iter().map(|s| s.to_string()).collect();
    selected.extend(all.keys().filter(|n| n.contains("::export#")).cloned());
    loop {
        let before = selected.len();
        for (name, d) in &all {
            if excludes.contains_key(name) {
                continue;
            }
            if selected.contains(name) || d.exported && d.refs.iter().any(|r| selected.contains(r))
            {
                selected.insert(name.clone());
                selected.extend(
                    d.refs
                        .iter()
                        .filter(|r| !excludes.contains_key(*r))
                        .cloned(),
                );
            }
        }
        if before == selected.len() {
            break;
        }
    }
    let mut errors = Vec::new();
    for (name, reason) in excludes {
        if !all.contains_key(name)
            || reason.as_str().is_none_or(str::is_empty)
            || roots.contains(&name.as_str())
        {
            errors.push(format!(
                "{name}: exclusion needs an exported non-root declaration and a reason"
            ));
        }
    }
    let mut actual = BTreeMap::new();
    for (name, d) in all {
        if selected.contains(&name) {
            for reference in &d.refs {
                if reference.starts_with("unresolved::") {
                    errors.push(format!("{name}: referenced type {reference} does not resolve; include its declaration"));
                }
            }
        }
        if selected.contains(&name) {
            // Alias declarations and their resolved dependency declarations are both recorded.
            actual.insert(
                name,
                format!(
                    "{}; resolves:[{}]",
                    d.shape,
                    d.refs.into_iter().collect::<Vec<_>>().join(",")
                ),
            );
        } else if d.exported && !excludes.contains_key(&name) {
            errors.push(format!(
                "{name}: new public declaration needs correspondence or an explicit exclusion"
            ));
        }
    }
    (actual, errors)
}
fn differences(sources: &Sources, table: &toml::Value, door: Door) -> Vec<String> {
    let (actual, mut errors) = inventory(sources, table, door);
    let mut described = table["door_declaration"].as_table().unwrap().clone();
    if door == Door::CanvasDraw {
        described.extend(table["door_canvas_draw"].as_table().unwrap().clone());
    }
    for (name, shape) in &actual {
        if described.get(name).and_then(toml::Value::as_str) != Some(shape) {
            errors.push(format!(
                "{name}: declaration, attributes, bounds or resolved types differ"
            ));
        }
    }
    for name in described.keys().filter(|n| !actual.contains_key(*n)) {
        errors.push(format!("{name}: described but not reachable"));
    }
    errors
}
fn canvas_sources() -> Sources {
    let mut sources = sources();
    sources.push(("api", include_str!("../../api/src/drawing.rs").into()));
    sources
}

#[test]
fn door_fields_match_description() {
    let table: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    for (door, sources) in [
        (Door::Default, sources()),
        (Door::CanvasDraw, canvas_sources()),
    ] {
        let errors = differences(&sources, &table, door);
        if !errors.is_empty() {
            let (mut actual, _) = inventory(&sources, &table, door);
            if door == Door::CanvasDraw {
                let base = table["door_declaration"].as_table().unwrap();
                actual.retain(|name, shape| {
                    base.get(name).and_then(toml::Value::as_str) != Some(shape)
                });
            }
            eprintln!(
                "INVENTORY_BEGIN\n{}\nINVENTORY_END",
                toml::to_string(&actual).unwrap()
            );
        }
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }
}

#[test]
fn delivery_verdict_bytes_keep_their_boundary_meaning() {
    use exact_engine_wire::{read, Message, Verdict, Work};
    use serde_json::json;

    let fixtures = [
        (
            [
                1, 0, 7, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 6, 17,
            ],
            Verdict::Malformed,
        ),
        (
            [
                1, 0, 7, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 6, 18,
            ],
            Verdict::ReplyRefused,
        ),
    ];
    let rows: Vec<_> = fixtures
        .iter()
        .map(|(bytes, _)| json!({"deliveryVerdict":bytes}))
        .collect();
    let page = support::page("delivery-verdict-bytes", &rows);
    let mut errors = Vec::new();
    for ((bytes, expected), js) in fixtures.into_iter().zip(page) {
        let name = format!("{expected:?}");
        let byte = bytes.last().unwrap();
        let message = read(&bytes, &mut Work::default()).unwrap().message;
        if message != (Message::Delivery { verdict: expected }) {
            errors.push(format!(
                "Rust byte {byte}: expected {name}, got {message:?}"
            ));
        }
        if js != json!(name) {
            errors.push(format!("JavaScript byte {byte}: expected {name}, got {js}"));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn seeded_canvas_draw_changes_are_refused_in_the_selected_door() {
    let table: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    let mut sources = canvas_sources();
    let draw = &mut sources.last_mut().unwrap().1;
    *draw = support_replace(draw, "pub wants_frame: bool,", "pub wants_frame: u64,");
    let errors = differences(&sources, &table, Door::CanvasDraw);
    assert_eq!(
        errors,
        ["api::DrawList: declaration, attributes, bounds or resolved types differ"]
    );
    eprintln!("refused selected door seed: {}", errors.join("; "));

    let mut sources = self::sources();
    let api = &mut sources[0].1;
    *api = support_replace(api, "    #[cfg(exact_canvas_draw)]\n    Drawn", "    Drawn");
    let errors = differences(&sources, &table, Door::Default);
    assert!(
        errors
            .iter()
            .any(|e| e.starts_with("api::Reply: declaration")),
        "{errors:?}"
    );
    eprintln!("refused default door seed: {}", errors.join("; "));
}

#[test]
fn declarations_themselves_cannot_escape_the_door_check() {
    let table: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    let original = sources();
    assert!(differences(&original, &table, Door::Default).is_empty());
    let mut mutations = vec![
        (
            0,
            original[0].1.clone()
                + "\npub mod nested {pub struct Extra {pub call:super::Call<()>}}\n",
        ),
        (
            0,
            original[0].1.clone() + "\npub use exact_model::Owner as NewPublic;\n",
        ),
        (
            0,
            original[0].1.clone() + "\npub struct AddedBesideCall {pub call:Call<()>}\n",
        ),
        (
            0,
            original[0].1.clone() + "\npub struct UnrelatedPublic {pub value:u64}\n",
        ),
    ];
    for (old, new) in [
        ("pub struct Call<C>", "pub struct Call<C: Clone>"),
        ("pub struct Call<C>", "pub struct Call<C=u64>"),
        (
            "    Called(Result<",
            "    #[serde(rename=\"answer\")] Called(Result<",
        ),
        ("pub struct Call<C>", "pub struct Call<C> where C: Clone"),
    ] {
        assert_eq!(original[0].1.matches(old).count(), 1);
        mutations.push((0, original[0].1.replace(old, new)));
    }
    for (old,new) in [("pub target: String,","pub target: u64,"),
        ("    pub target: String,\n",""),
        ("pub struct Call<C> {","pub struct Call<C> {pub extra:u64,"),
        ("    pub source: String,\n    /// The arguments, as one list value in the plan's value encoding.\n    pub args: Vec<u8>,","    pub args: Vec<u8>,\n    pub source: String,")]
    {let source=&original[0].1;let start=source.find("pub struct Call<C>").unwrap();let end=start+source[start..].find('}').unwrap()+1;let body=support_replace(&source[start..end],old,new);mutations.push((0,format!("{}{}{}",&source[..start],body,&source[end..])));}
    mutations.push((
        1,
        original[1]
            .1
            .replace("pub type Ticket = u64;", "pub type Ticket = u32;"),
    ));
    mutations.push((
        1,
        original[1]
            .1
            .replace("pub enum Recovery {", "pub enum Recovery { Added,"),
    ));
    mutations.push((
        1,
        original[1].1.replace(
            "pub type Ticket = u64;",
            "pub type Ticket = Number;\npub type Number = u32;",
        ),
    ));
    for (i, mutant) in mutations {
        let mut sources = original.clone();
        sources[i].1 = mutant;
        let errors = differences(&sources, &table, Door::Default);
        assert!(!errors.is_empty(), "Rust declaration mutation escaped");
        eprintln!("refused declaration seed: {}", errors.join("; "));
    }
}

#[test]
fn seeded_macro_unresolved_checkpoint_and_model_identity_changes_are_refused() {
    let table: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    let original = sources();
    let mut mutations = Vec::new();
    for (i, old, new) in [
        (
            1,
            "synchronous_calls!(Boot, PlanSwap, Resize, Agent, Press);",
            "synchronous_calls!(Boot, PlanSwap, Resize, Agent, Press, Added);",
        ),
        (
            0,
            "pub struct Call<C> {",
            "pub struct Call<C> {pub unresolved: UnknownRecord,",
        ),
        (3, "    next_ticket: u64,", "    next_ticket: u32,"),
        (3, "    generation: u64,", "    generation: u32,"),
        (3, "    suspended: bool,", "    suspended: u8,"),
    ] {
        mutations.push((i, support_replace(&original[i].1, old, new)));
    }
    // The codec is an input of the inventory, including its deterministic identity encoding.
    if let Some(i) = original
        .iter()
        .position(|(_, s)| s.contains("exact-durable 2"))
    {
        mutations.push((
            i,
            support_replace(&original[i].1, "exact-durable 2 {}", "exact-durable 3 {}"),
        ));
    } else {
        panic!("checkpoint codec is absent from the door inputs");
    }
    for (i, mutation) in mutations {
        let mut changed = original.clone();
        changed[i].1 = mutation;
        let errors = differences(&changed, &table, Door::Default);
        assert!(!errors.is_empty(), "door declaration seed escaped");
        eprintln!("refused door seed: {}", errors.join("; "));
    }
    let mut changed = original;
    changed[0].1 = support_replace(
        &changed[0].1,
        "pub struct Call<C> {",
        "pub struct Call<C> {pub unresolved: UnknownRecord,",
    );
    let (actual, _) = inventory(&changed, &table, Door::Default);
    let mut rerecorded = table.clone();
    rerecorded["door_declaration"] = toml::Value::try_from(actual).unwrap();
    let errors = differences(&changed, &rerecorded, Door::Default);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("unresolved::UnknownRecord") && e.contains("does not resolve")),
        "an updated shape must not hide an unresolved type: {errors:?}"
    );
}
fn support_replace(source: &str, anchor: &str, replacement: &str) -> String {
    assert_eq!(
        source.matches(anchor).count(),
        1,
        "seed must change exactly one field"
    );
    source.replace(anchor, replacement)
}
