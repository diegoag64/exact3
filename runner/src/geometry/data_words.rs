//! `querySelectorAll` over a declared data word (LLP 1075.003 §9.1): the
//! selector's one admitted form, and the nodes it lists.

use super::{inherited_hit_state, Scrolled};
use exact_kernel::{Display, Kernel, NodeFlags, PropId, ViewId};

pub(super) fn data_selector(selector: &str) -> Option<(&str, &str)> {
    let rest = selector.strip_prefix("[data-")?;
    let (word, value) = rest.split_once("~=\"")?;
    let value = value.strip_suffix("\"]")?;
    let valid = !word.is_empty()
        && word.split('-').all(|part| {
            let mut chars = part.chars();
            chars.next().is_some_and(|c| c.is_ascii_lowercase())
                && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        });
    (valid && !value.is_empty() && !value.chars().any(|c| matches!(c, '"' | '\\' | '\n' | '\r')))
        .then_some((word, value))
}

pub(super) fn data_matches(
    kernel: &Kernel,
    scrolled: &Scrolled,
    shown: fn(&Kernel, &Scrolled, ViewId, bool) -> bool,
    word: &str,
    value: &str,
) -> Vec<String> {
    let arena = kernel.arena();
    let mut stack: Vec<u32> = arena.roots().iter().rev().copied().collect();
    let mut out = Vec::new();
    let mut first = true;
    while let Some(slot) = stack.pop() {
        let props = arena.props(slot);
        let blocked =
            arena.style(slot).display == Display::None || arena.flags(slot).has(NodeFlags::HIDDEN);
        if blocked {
            continue;
        }
        if let (Some(id), Some(dataset)) = (props.str(PropId::Id), props.str(PropId::Dataset)) {
            if !id.is_empty()
                && crate::agent::field_str(dataset, word)
                    .is_some_and(|words| words.split_ascii_whitespace().any(|v| v == value))
                && props.bool(PropId::Inert) != Some(true)
                && inherited_hit_state(kernel, slot).is_some()
                && shown(
                    kernel,
                    scrolled,
                    arena.local_id(slot),
                    std::mem::replace(&mut first, false),
                )
            {
                out.push(id.to_owned());
            }
        }
        // An inert ancestor can contain a modal dialog that escapes it.
        stack.extend(arena.children(slot).iter().rev());
    }
    out
}
