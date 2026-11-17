//! Native presentation shape and invoker destinations are resolved on the scene's walk.
use crate::walk::{row, Sink};
use crate::*;
use exact_kernel::{ControlKind, Kernel, NodeRef, NodeType, PropId};
fn dialog(n: &NodeRef<'_>) -> bool {
    n.props.str(PropId::SemanticTag) == Some("dialog")
        || n.props.contains(PropId::Popover)
        || n.props.str(PropId::AccessibilityRole) == Some("alertdialog")
}
pub(crate) fn record<S: Sink>(
    kernel: &Kernel,
    n: &NodeRef<'_>,
    facts: &Facts,
    sink: &mut S,
) -> Refusal {
    if n.props.contains(PropId::Popover)
        || n.props.contains(PropId::Popovertarget)
        || n.props
            .str(PropId::Command)
            .is_some_and(|c| c.to_ascii_lowercase().ends_with("-popover"))
    {
        return Err(
            "popover commands are not presented by UIKit; use a dialog with show-modal or close"
                .into(),
        );
    }
    if let Some(name) =
        n.props.str(PropId::Commandfor).or_else(|| n.props.str(PropId::Popovertarget))
    {
        let target = exact_kernel::invocation::element(kernel, name).ok_or_else(|| {
            format!("commandfor `{name}` has no target; give the dialog or popover that id")
        })?;
        let explicit = n.props.str(PropId::Commandfor).is_some();
        let command = if explicit {
            n.props.str(PropId::Command).unwrap_or("")
        } else {
            match n.props.str(PropId::Popovertargetaction).unwrap_or("toggle") {
                "show" => "show-popover",
                "hide" => "hide-popover",
                _ => "toggle-popover",
            }
        };
        row(
            sink,
            Invocation::new(
                n.id,
                kernel
                    .node_by_key(target)
                    .ok_or("invoker target disappeared; publish after the commit")?
                    .id,
                native_command(command)?,
            ),
            String::new,
        )?;
    }
    if !dialog(n) {
        return Ok(());
    }
    let role = n.props.str(PropId::AccessibilityRole);
    let commanded =
        n.props.str(PropId::SemanticTag) == Some("dialog") || n.props.contains(PropId::Popover);
    let closedby = match n.props.str(PropId::Closedby).unwrap_or("closerequest") {
        "none" => 0,
        "closerequest" => 1,
        "any" => 2,
        other => {
            return Err(format!(
                "closedby `{other}` has no UIKit meaning; use none, closerequest or any"
            ))
        }
    };
    let kind = if role == Some("alertdialog") {
        if closedby == 2 {
            2
        } else {
            0
        }
    } else if n.props.contains(PropId::Popover) {
        3
    } else {
        1
    };
    let mut stack: Vec<_> = n.children().into_iter().rev().collect();
    let mut lines = vec![];
    let mut parts = vec![];
    while let Some(id) = stack.pop() {
        let child = kernel.node(id).ok_or("dialog child disappeared; publish after a commit")?;
        if dialog(&child) {
            continue;
        }
        let button = kind_of(child.node_type, ControlKind::of(child.node_type, &child.props))
            == Some(Kind::Button);
        if button {
            let pressed = facts.pressed.is_some_and(|f| f(id));
            let closes = child.props.str(PropId::Command) == Some("close")
                && child.props.str(PropId::Commandfor) == n.props.str(PropId::Id);
            let style = if child.props.bool(PropId::Destructive) == Some(true) {
                2
            } else if closes && !pressed {
                1
            } else {
                0
            };
            parts.push(DialogPart::new(id, n.id, 4, style));
        } else {
            if child.node_type == NodeType::Text {
                let text = child.text_runs().iter().map(|r| r.text.as_ref()).collect::<String>();
                if !text.is_empty() {
                    lines.push((id, text));
                }
            }
            stack.extend(child.children().into_iter().rev());
        }
        if let Some(part) = child.props.str(PropId::AlertPart) {
            let part = match part {
                "title" => 1,
                "message" => 2,
                "actions" => 3,
                other => {
                    return Err(format!(
                        "alertPart `{other}` is unknown; use the compiler's alert parts"
                    ))
                }
            };
            if !button {
                parts.push(DialogPart::new(id, n.id, part, 0));
            }
        }
    }
    let texts: Vec<_> = lines.iter().map(|(_, t)| t.clone()).collect();
    let label = n.props.str(PropId::AccessibilityLabel);
    let (title, _) = exact_kernel::confirmation::alert_text(label, &texts);
    for (i, (id, _)) in lines.iter().enumerate() {
        if !parts.iter().any(|p| p.node == *id) {
            parts.push(DialogPart::new(
                *id,
                n.id,
                if label.is_none() && i == 0 { 1 } else { 2 },
                0,
            ));
        }
    }
    row(sink, Dialog::new(n.id, kind, commanded.into(), closedby), || title.unwrap_or_default())?;
    for part in parts {
        row(sink, part, String::new)?;
    }
    Ok(())
}
