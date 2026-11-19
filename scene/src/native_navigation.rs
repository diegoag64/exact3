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
        let mut stack = n.children();
        let mut found = vec![];
        while let Some(id) = stack.pop() {
            let child =
                kernel.node(id).ok_or("navigation child disappeared; publish after the commit")?;
            if child.props.str(PropId::Id) == Some(name) {
                found.push(id);
            }
            stack.extend(child.children());
        }
        if found.len() != 1 {
            return Err(format!("navigationScroll `{name}` names {} nodes in its route; give exactly one scroll node that id",found.len()));
        }
        scroll = found[0];
        let child = kernel.node(scroll).unwrap();
        if kind_of(child.node_type, exact_kernel::ControlKind::of(child.node_type, &child.props))
            .is_none_or(|k| k.flags() & flag::SCROLLS == 0)
        {
            return Err(format!("navigationScroll `{name}` is not a scroll node; name a scroll"));
        }
    }
    let large = shape.as_ref().is_some_and(|s| s.level == 1);
    let title =
        shape.and_then(|s| s.heading).and_then(|id| kernel.bar_text(id)).unwrap_or_default();
    row(sink, Chrome::new(n.id, bar, mode, large.into(), scroll, header), || title)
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
