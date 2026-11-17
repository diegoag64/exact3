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
    ]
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
struct Paths(Vec<Vec<String>>);
impl<'a> Visit<'a> for Paths {
    fn visit_trait_bound(&mut self, bound: &'a syn::TraitBound) {
        self.0.push(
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
        self.0.push(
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
fn declarations(sources: &Sources) -> BTreeMap<String, Declaration> {
    let mut raw = Vec::new();
    for (scope, source) in sources {
        let parsed = syn::parse_file(source).unwrap();
        let mut uses = BTreeMap::new();
        for item in &parsed.items {
            if let syn::Item::Use(u) = item {
                imports(&u.tree, vec![], &mut uses);
            }
        }
        let macro_body = parsed.items.iter().find_map(|i| match i {
            syn::Item::Macro(m) if m.ident.as_ref().is_some_and(|i| i == "verdicts") => {
                Some(m.mac.tokens.to_string())
            }
            _ => None,
        });
        let mut exports = 0;
        for item in parsed.items {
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
                syn::Item::Macro(m) if m.mac.path.is_ident("verdicts") => {
                    let shape = format!("{};{}", macro_body.as_ref().unwrap(), m.to_token_stream());
                    raw.push((
                        scope.to_string(),
                        "Verdict".into(),
                        shape,
                        Vec::new(),
                        true,
                        uses.clone(),
                    ));
                    continue;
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
                paths.0,
                public,
                uses.clone(),
            ));
        }
    }
    let names: BTreeSet<_> = raw
        .iter()
        .map(|(scope, name, ..)| format!("{scope}::{name}"))
        .collect();
    raw.into_iter()
        .map(|(scope, name, shape, paths, exported, uses)| {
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
                        _ => return None,
                    };
                    let resolved = format!("{other}::{}", path.last().unwrap());
                    names.contains(&resolved).then_some(resolved)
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
fn inventory(sources: &Sources, table: &toml::Value) -> (BTreeMap<String, String>, Vec<String>) {
    let all = declarations(sources);
    let excludes = table["door_excluded"].as_table().unwrap();
    let roots = [
        "api::Call",
        "api::Reply",
        "model::Capability",
        "model::CapabilityInfo",
        "model::Verdict",
        "location::Refusal",
    ];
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
fn differences(sources: &Sources, table: &toml::Value) -> Vec<String> {
    let (actual, mut errors) = inventory(sources, table);
    let described = table["door_declaration"].as_table().unwrap();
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
#[test]
fn door_fields_match_description() {
    let table: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    let errors = differences(&sources(), &table);
    if !errors.is_empty() {
        let (actual, _) = inventory(&sources(), &table);
        eprintln!(
            "INVENTORY_BEGIN\n{}\nINVENTORY_END",
            toml::to_string(&actual).unwrap()
        );
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
#[test]
fn declarations_themselves_cannot_escape_the_door_check() {
    let table: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    let original = sources();
    assert!(differences(&original, &table).is_empty());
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
    {assert!(original[0].1.contains(old));mutations.push((0,original[0].1.replace(old,new)));}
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
        let errors = differences(&sources, &table);
        assert!(!errors.is_empty(), "Rust declaration mutation escaped");
        eprintln!("refused declaration seed: {}", errors.join("; "));
    }
}
