//! Origin collections' row shapes and authored write status sites (LLP 1172.026.006).

use super::{err, infer, records, Scope, Shapes, StatusRef, Ty, TypeError};
use contract_syntax::{
    CollectionDecl, CollectionOp, CollectionWrite, Expanded, Expr, File, Instance, Node, Span,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default)]
pub(super) struct Collections {
    declarations: Vec<CollectionDecl>,
    pub(super) writes: BTreeMap<Span, CollectionWrite>,
    owners: BTreeMap<(u32, u32), Span>,
    results: BTreeMap<Span, BTreeMap<String, Span>>,
    pub(super) reads: BTreeSet<Span>,
    pub(super) names: BTreeMap<Span, Span>,
    component_spans: BTreeMap<String, Span>,
}

impl Collections {
    pub(super) fn collection(&self, name: &str, span: Span) -> Option<&CollectionDecl> {
        self.declarations
            .iter()
            .find(|decl| decl.span.source_id == span.source_id && decl.name == name)
    }

    pub(super) fn status(&self, name: &str, span: Span) -> Option<StatusRef> {
        if let Some(decl) = self.collection(name, span) {
            return Some(StatusRef::Collection(decl.span));
        }
        self.result(name, span)
            .filter(|site| site.source_id == span.source_id)
            .map(StatusRef::Write)
    }

    fn result(&self, name: &str, span: Span) -> Option<Span> {
        let (_, owner) = self
            .owners
            .range((span.source_id, 0)..=(span.source_id, span.line))
            .next_back()?;
        self.results.get(owner)?.get(name).copied()
    }

    pub(super) fn foreign_result(&self, component: &str, name: &str, span: Span) -> bool {
        self.component_spans
            .get(component)
            .and_then(|owner| self.results.get(owner))
            .and_then(|results| results.get(name))
            .is_some_and(|site| site.source_id != span.source_id)
    }

    pub(super) fn later_binding(&self, name: &str, at: Span) -> Option<TypeError> {
        let site = self.result(name, at)?;
        (site.source_id == at.source_id && (site.line, site.col) < (at.line, at.col)).then(|| {
            TypeError {
                id: "type-write-result-name",
                message: format!(
                    "`{name}` already names a write at {site}; choose a distinct local name"
                ),
                span: at,
            }
        })
    }
}

pub(super) fn declare(file: &File, shapes: &Shapes) -> Result<Option<Box<Collections>>, TypeError> {
    let mut writes = file.names.collection_writes().peekable();
    if file.collections().is_empty() && writes.peek().is_none() {
        return Ok(None);
    }
    let mut checked = Collections {
        declarations: file.collections().to_vec(),
        reads: file.names.collection_reads().iter().copied().collect(),
        names: file.names.names.clone(),
        ..Collections::default()
    };
    for decl in &checked.declarations {
        if !shapes.declared.contains(&decl.shape) {
            return err(
                "type-collection-shape",
                format!(
                    "`{}` needs a declared row shape; declare `shape {}`",
                    decl.name, decl.shape
                ),
                decl.shape_span,
            );
        }
        if !matches!(shapes.field(&decl.shape, &decl.key), Some((_, Ty::String))) {
            return err(
                "type-collection-key",
                format!(
                    "give shape `{}` the key field `{}: string`",
                    decl.shape, decl.key
                ),
                decl.key_span,
            );
        }
    }
    if !checked.reads.is_empty() {
        checked.check_windows(file)?;
    }
    let mut actions = BTreeMap::new();
    for component in &file.components {
        let at = component.span;
        checked.owners.insert((at.source_id, at.line), at);
        checked.component_spans.insert(component.name.clone(), at);
        for action in &component.actions {
            let site = action.span;
            checked.owners.insert((site.source_id, site.line), at);
            actions.insert(site, at);
        }
    }
    for (&site, write) in writes {
        let Some(owner) = actions.get(&write.action) else {
            continue;
        };
        if let Some((name, at)) = &write.result {
            let results = checked.results.entry(*owner).or_default();
            if let Some(first) = results.insert(name.clone(), site) {
                return err(
                    "type-write-result-name",
                    format!(
                        "`{name}` already names a write at {first}; choose a distinct result name"
                    ),
                    *at,
                );
            }
        }
        checked.writes.insert(site, write.clone());
    }
    if !checked.results.is_empty() {
        for node in file
            .components
            .iter()
            .flat_map(|component| Node::walk(&component.view))
        {
            if let Node::Each {
                var, index, span, ..
            } = node
            {
                let at = file.names.name(*span);
                let item = if index.is_some() {
                    file.names.name(at)
                } else {
                    at
                };
                if let Some(error) = checked
                    .later_binding(var, item)
                    .or_else(|| checked.later_binding(index.as_deref()?, at))
                {
                    return Err(error);
                }
            }
        }
    }
    Ok(Some(Box::new(checked)))
}

pub(super) fn window_error(name: &str, span: Span) -> TypeError {
    TypeError {
        id: "type-collection-window",
        message: format!(
            "read `{name}` in one windowed list: put `for row in {name}` directly under `list virtualized=true` with literal `height` and `estimated-item-height`, and omit `key=`"
        ),
        span,
    }
}

impl Collections {
    fn check_windows(&self, file: &File) -> Result<(), TypeError> {
        let mut direct = BTreeSet::new();
        let mut used = BTreeSet::new();
        for node in file.components.iter().flat_map(|c| Node::walk(&c.view)) {
            if let Node::Element {
                tag,
                attrs,
                children,
                ..
            } = node
            {
                let attr = |name| attrs.iter().find(|a| a.name == name).map(|a| &a.value);
                if tag == "list"
                    && matches!(attr("virtualized"), Some(Expr::Bool(true, _)))
                    && matches!(attr("height"), Some(Expr::Number(..)))
                    && matches!(attr("estimated-item-height"), Some(Expr::Number(..)))
                {
                    direct.extend(children.iter().map(Node::span));
                }
            }
            if let Node::Each {
                list: Expr::Ident(name, at),
                span,
                ..
            } = node
            {
                if self.reads.contains(at) {
                    let Some(decl) = self.collection(name, *at) else {
                        return Err(window_error(name, *at));
                    };
                    if !direct.contains(span) || !used.insert(decl.span) {
                        return Err(window_error(name, *at));
                    }
                }
            }
        }
        Ok(())
    }
}

pub(super) fn check_placements(
    collections: &Collections,
    expanded: &Expanded,
) -> Result<(), TypeError> {
    if collections.reads.is_empty() {
        return Ok(());
    }

    fn branch(
        nodes: &[Node],
        repeated: bool,
        collections: &Collections,
        expanded: &Expanded,
        seen: &mut BTreeMap<Span, u32>,
    ) -> Result<(), TypeError> {
        for node in nodes {
            let each = matches!(node, Node::Each { .. });
            if let Node::Each {
                tag,
                list: Expr::Ident(name, at),
                ..
            } = node
            {
                if let Some(decl) = collections
                    .collection(name, *at)
                    .filter(|_| collections.reads.contains(at))
                {
                    let instance = expanded.region_instances[tag];
                    let placement = |id| {
                        if id == 0 {
                            *at
                        } else {
                            expanded.instances[id as usize].span
                        }
                    };
                    if repeated {
                        return err(
                            "type-collection-window",
                            format!("move the window for `{name}` outside the enclosing repeat so it has one live instance"),
                            placement(instance),
                        );
                    }
                    if let Some(first) = seen.insert(decl.span, instance) {
                        let (first, second) =
                            distinct_placements(&expanded.instances, first, instance);
                        return err(
                            "type-collection-window",
                            format!(
                                "`{name}` has its one window at {}; remove this second placement",
                                placement(first)
                            ),
                            placement(second),
                        );
                    }
                }
            }
            for children in node.child_lists() {
                branch(children, repeated || each, collections, expanded, seen)?;
            }
        }
        Ok(())
    }

    branch(
        &expanded.root.view,
        false,
        collections,
        expanded,
        &mut BTreeMap::new(),
    )
}

// If a wrapper was placed twice, the inner use has the same authored range.
fn distinct_placements(instances: &[Instance], first: u32, second: u32) -> (u32, u32) {
    let path = |mut id| {
        let mut path = vec![id];
        while let Some(parent) = instances[id as usize].parent {
            path.push(parent);
            id = parent;
        }
        path
    };
    path(first)
        .iter()
        .rev()
        .zip(path(second).iter().rev())
        .find_map(|(&a, &b)| (a != b).then_some((a, b)))
        .unwrap_or((first, second))
}

pub(super) fn check_write(
    write: &CollectionWrite,
    args: &[Expr],
    scope: &Scope,
    shapes: &Shapes,
    site: Span,
    shadow: impl FnOnce(super::Ref) -> (&'static str, Span),
) -> Result<(), TypeError> {
    let collections = shapes.collections.as_ref().unwrap();
    let Some(decl) = collections.collection(&write.target, write.target_span) else {
        return err(
            "type-write-target",
            format!(
                "`{}` is not a collection here; declare the collection in the file that uses it",
                write.target
            ),
            write.target_span,
        );
    };
    if let Some((binding, _)) = scope.lookup(&write.target) {
        let (kind, declared) = shadow(binding);
        let name = &write.target;
        return err(
            "type-write-target",
            format!("the {kind} `{name}` at {declared} hides the collection `{name}`; rename the {kind}"),
            write.target_span,
        );
    }
    if let Some((name, at)) = &write.result {
        if scope.lookup(name).is_some()
            || collections.collection(name, *at).is_some()
            || shapes.fns.contains_key(name)
            || shapes.map.contains_key(name)
            || shapes.tagged_enums.contains_key(name)
            || shapes.effects.contains(name)
            || contract_syntax::HOST_COMMANDS.contains(&name.as_str())
            || contract_syntax::scope::STATUS_CALLS.contains(&name.as_str())
            || super::Stdlib::from_name(name).is_some()
        {
            return err(
                "type-write-result-name",
                format!("`{name}` is already visible here; choose a distinct write result name"),
                *at,
            );
        }
    }
    let [arg] = args else {
        return err(
            "type-write-argument",
            "give a collection write exactly one argument",
            site,
        );
    };
    if write.op == CollectionOp::Remove {
        let ty = infer(arg, scope, shapes)?;
        return if ty.is_string() {
            Ok(())
        } else {
            err(
                "type-write-remove-key",
                "give `remove` one string key",
                arg.span(),
            )
        };
    }
    let constructor = match arg {
        Expr::Call(shape, fields, at) if shape == &decl.shape => Some((shape, fields, at)),
        _ => None,
    };
    let base = constructor.and_then(|(_, fields, _)| records::base(fields));
    if write.op == CollectionOp::Add
        && (base.is_some()
            || constructor.is_none()
            || !records::is_record_call(&decl.shape, shapes))
    {
        return err(
            "type-write-add-key",
            format!("`add` generates `{}`; give it a `{}(…)` constructor without a key or base row, or use `put` with an explicit key", decl.key, decl.shape),
            base.unwrap_or(arg).span(),
        );
    }
    let Some((shape, fields, at)) = constructor.filter(|_| base.is_none()) else {
        return err(
            "type-write-record",
            format!(
                "give the write a `{}(field=value, …)` constructor",
                decl.shape
            ),
            arg.span(),
        );
    };
    let fields_mode = match write.op {
        CollectionOp::Add => records::Fields::Add(&decl.key),
        _ => records::Fields::Put,
    };
    records::infer_fields(shape, fields, *at, scope, shapes, fields_mode).map(|_| ())
}
