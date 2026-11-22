//! Link destinations, native bar intent and viewport policy are scene facts.
use crate::walk::{row, Sink};
use crate::*;
use exact_kernel::{Kernel, NodeRef, PropId};
pub(crate) fn record<S: Sink>(
    kernel: &Kernel,
    n: &NodeRef<'_>,
    facts: &Facts,
    sink: &mut S,
) -> Refusal {
    if let Some(href) = n.props.link() {
        let external = !href.starts_with('/') || href.starts_with("//");
        if external
            && !href.split_once(':').is_some_and(|(scheme, _)| {
                !scheme.is_empty()
                    && scheme.chars().enumerate().all(|(i, c)| {
                        c.is_ascii_alphabetic()
                            || (i > 0 && (c.is_ascii_digit() || "+-.".contains(c)))
                    })
            })
        {
            return Err(format!("href `{href}` needs an absolute app path or URL; write a path starting / or include the URL scheme"));
        }
        row(sink, Href::new(n.id, external.into()), || href.into())?;
    }
    if let Some(value) = n.props.str(PropId::ViewportFit) {
        let cover = match value {
            "cover" => 1,
            "auto" | "contain" => 0,
            other => {
                return Err(format!(
                    "viewport-fit `{other}` is unknown; use auto, contain or cover"
                ))
            }
        };
        row(sink, ViewportFit::new(n.id, cover), String::new)?;
    }
    if !n.props.contains(PropId::NavigationKey)
        && !n.props.contains(PropId::NavigationBar)
        && !n.props.contains(PropId::NavigationScroll)
    {
        return Ok(());
    }
    let mode = match n.props.str(PropId::NavigationBar).unwrap_or("auto") {
        "auto" => 0,
        "none" => 1,
        "transparent" => 2,
        other => {
            return Err(format!(
                "navigationBar `{other}` is unknown; use auto, none or transparent"
            ))
        }
    };
    let pressed = |id| facts.pressed.is_some_and(|f| f(id));
    let shape = kernel.header_shape(n.id, n.props.str(PropId::NavigationBack), true, &pressed);
    let pushed =
        n.props.str(PropId::NavigationKey).and_then(|k| k.parse::<u64>().ok()).is_some_and(|key| {
            facts.visits.iter().position(|(v, _)| *v == key).is_some_and(|order| {
                facts.presented.map_or(order > 0, |selection| !selection.roots.contains(&key))
            })
        });
    let bar = exact_kernel::bars::Bar::of(mode == 1, shape.is_some(), pushed, true) as u32;
    let header = shape.as_ref().map_or(0, |s| s.header);
    if header != 0 && bar != 2 {
        row(sink, Covered::new(header, 1), String::new)?;
    }
    let mut scroll = 0;
    if let Some(name) = n.props.str(PropId::NavigationScroll) {
        if let Some(child) = scroll_match(kernel, n.id, name, || {})? {
            if kind_of(
                child.node_type,
                exact_kernel::ControlKind::of(child.node_type, &child.props),
            )
            .is_none_or(|k| k.flags() & flag::SCROLLS == 0)
            {
                return Err(format!(
                    "navigationScroll `{name}` is not a scroll node; name a scroll"
                ));
            }
            scroll = child.id;
        }
    }
    let large = shape.as_ref().is_some_and(|s| s.level == 1);
    let title =
        shape.and_then(|s| s.heading).and_then(|id| kernel.bar_text(id)).unwrap_or_default();
    row(sink, Chrome::new(n.id, bar, mode, large.into(), scroll, header), || title)
}

fn scroll_match<'a>(
    kernel: &'a Kernel,
    route: u32,
    name: &str,
    mut visit: impl FnMut(),
) -> Refused<Option<NodeRef<'a>>> {
    let mut found = None;
    let mut count = 0;
    for key in kernel.find_by_id(name) {
        let node =
            kernel.node_by_key(key).ok_or("navigation id disappeared; publish after the commit")?;
        let mut at = Some(node.id);
        while let Some(id) = at {
            visit();
            if id == route {
                count += 1;
                found = Some(node);
                break;
            }
            at = kernel.node(id).and_then(|parent| parent.parent);
        }
    }
    if count > 1 {
        return Err(format!("navigationScroll `{name}` names {count} nodes in its route; give exactly one scroll node that id"));
    }
    Ok(found)
}

#[cfg(exact_scene_admission)]
pub(crate) fn metadata<S: Sink>(n: &NodeRef<'_>, sink: &mut S) -> Refused<Item> {
    // The Head row's native metadata rule projects the title alone.
    if let Some(title) = n.props.str(PropId::HeadTitle) {
        row(sink, DocumentTitle::new(n.id), || title.to_owned())?;
    }
    let node = Node::new(n.id, n.key.generation, Kind::Head as u32, 0, 0., 0., 0., 0.);
    Ok(Item { node, children: Vec::new() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipts::dirty_scroll_routes;
    use exact_kernel::{NodeType, Op};
    use std::time::Instant;

    #[test]
    fn navigation_scroll_work_excludes_unrelated_routes_and_nodes() {
        // A changed leaf reads at most H ancestors. A selected route reads at most
        // M * (H + 1) nodes for M indexed matches. This path has H = 2 and M = 1.
        let within_bound = |ancestors, matches| ancestors <= 2 && matches <= 3;
        for retained in [8, 64] {
            let mut kernel = Kernel::with_monospace();
            let mut ops = Vec::new();
            for id in 1..=retained {
                ops.push(Op::CreateView { id, node_type: NodeType::View });
            }
            ops.extend([
                Op::AttachRoot { id: 1 },
                Op::SetChildren { id: 1, children: (3..=retained).collect() },
                Op::SetChildren { id: 3, children: vec![2] },
            ]);
            for (id, prop, value) in
                [(2, PropId::Id, "body"), (3, PropId::NavigationScroll, "body")]
            {
                ops.push(Op::SetProp { id, prop, value: value.into() });
            }
            for id in 4..=retained {
                ops.push(Op::SetProp { id, prop: PropId::NavigationScroll, value: "idle".into() });
            }
            kernel.apply(0, 1, &ops).unwrap();
            let start = Instant::now();
            let mut dirty = Ids::new();
            let mut ancestors = 0;
            dirty_scroll_routes(&kernel, Some(3), &mut dirty, || ancestors += 1);
            assert_eq!(dirty, [3].into_iter().collect());
            let mut matches = 0;
            let found = scroll_match(&kernel, 3, "body", || matches += 1).unwrap().unwrap();
            assert_eq!(found.id, 2);
            eprintln!("retained={retained}: ancestor visits={ancestors}, match path visits={matches}, {:?}", start.elapsed());
            assert!(within_bound(ancestors, matches));
            for id in 4..=retained {
                dirty_scroll_routes(&kernel, Some(id), &mut dirty, || ancestors += 1);
                assert!(scroll_match(&kernel, id, "body", || matches += 1).unwrap().is_none());
            }
            assert!(!within_bound(ancestors, matches), "the all-routes seed must exceed the bound");
            eprintln!("all-routes seed: ancestor visits={ancestors}, match path visits={matches}");
        }
    }
}
