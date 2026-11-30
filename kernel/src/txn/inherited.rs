//! Inherited rows invalidate only the descendants they reach.
use super::*;

/// A tint-role `accent-color` passes through the enclosing authored accent,
/// so ancestor accent changes must continue past it.
pub(super) fn passes_accent(style: &crate::StyleProps) -> bool {
    style.mask.has(crate::StyleId::AccentColor)
        && matches!(
            style.accent_color,
            Some(crate::ColorValue::Role(id)) if crate::style::roles::is_tint_role(id)
        )
}

/// The enclosing authored `accent-color` above `slot` when `slot` passes
/// through a tint role, skipping any pass-through tint roles along the way.
pub(super) fn enclosing_accent(arena: &NodeArena, slot: u32) -> Option<Option<crate::ColorValue>> {
    if !passes_accent(arena.style(slot)) {
        return None;
    }
    let mut cur = arena.parent(slot);
    while let Some(s) = cur {
        let style = arena.style(s);
        if style.mask.has(crate::StyleId::AccentColor) && !passes_accent(style) {
            return Some(style.accent_color);
        }
        cur = arena.parent(s);
    }
    Some(None)
}

/// CSS inheritance: an inherited row that changed on `slot` changes the
/// computed value of every logical descendant that does not set the row
/// itself. Mark and touch them, stopping under a descendant that overrides
/// every changed row, so the receipt names what changed and no host has to
/// re-derive descendants per frame (LLP 1035.000 D4).
pub(super) fn propagate_inherited(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    changed: StyleMask,
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
) {
    let changed = changed.intersect(StyleMask::INHERITED);
    if changed.is_empty() {
        return;
    }
    let mut stack: Vec<(u32, StyleMask)> =
        arena.children(slot).iter().map(|c| (*c, changed)).collect();
    while let Some((s, rows)) = stack.pop() {
        let stopped = arena
            .style_starts(s)
            .fold(StyleMask::EMPTY, |rows, start| rows.union(start.mask))
            .minus(arena.style(s).written);
        if rows.has(crate::StyleId::FontSize)
            && matches!(
                arena.style(s).relative.get(crate::StyleId::FontSize),
                Some((crate::style::relative::Unit::Em, _))
            )
        {
            arena.relative.invalidate(s);
        }
        let mut own = arena.style(s).mask;
        if rows.has(crate::StyleId::AccentColor) && passes_accent(arena.style(s)) {
            own = own.minus(StyleMask::of(crate::StyleId::AccentColor));
        }
        let pass = rows.minus(own).minus(stopped);
        if pass.is_empty() {
            continue;
        }
        inherited_changed(arena, layout, s, pass, receipt);
        touched.push(arena.key(s));
        stack.extend(arena.children(s).iter().map(|c| (*c, pass)));
    }
}

/// What a changed inherited value does at a node: text rows remeasure its
/// paragraph (the nearest measure owner); layout rows such as direction
/// also rederive the engine style of containers.
pub(super) fn inherited_changed(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    rows: StyleMask,
    receipt: &mut CommitReceipt,
) {
    if rows.has(crate::StyleId::FontSize) {
        arena.relative.invalidate(slot);
    }
    if rows.intersects(StyleMask::LAYOUT) {
        if let Some(node) = arena.taffy(slot) {
            layout.restyle(arena, slot, node);
        }
        receipt.layout_invalidated = true;
    }
    if rows.intersects(StyleMask::TEXT)
        && matches!(arena.node_type(slot), NodeType::Text | NodeType::TextInput)
    {
        invalidate_text(arena, layout, slot);
        receipt.layout_invalidated = true;
    }
    symbol_font_changed(arena, slot, rows, receipt);
    if !rows.minus(StyleMask::TEXT).is_empty() {
        arena.mark_export_dirty(slot, NodeFlags::PAINT_DIRTY);
        if !rows.intersects(StyleMask::TEXT) {
            arena.revise_text(slot, false);
        }
    }
}
