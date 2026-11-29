use super::*;

/// The break property a box carries at its block-start (`side` 0) or
/// block-end edge, with what its first or last in-flow child carries there
/// (CSS Fragmentation 3 §3.1): a forced value wins, then avoid.
pub(super) fn edge_break(ctx: &StepContext<'_>, id: FragmentId, side: usize) -> ColumnBreak {
    let mut value = ColumnBreak::Auto;
    let mut frag = ctx.arena.get(id);
    let mut current = Some(frag.node);
    for _ in 0..MAX_DEPTH {
        let Some(node) = current else { break };
        let own = ctx.tree.style(node).column_style().breaks[side];
        value = match (value, own) {
            (ColumnBreak::Force, _) | (_, ColumnBreak::Force) => ColumnBreak::Force,
            (ColumnBreak::Avoid, _) | (_, ColumnBreak::Avoid) => ColumnBreak::Avoid,
            _ => ColumnBreak::Auto,
        };
        current = None;
        if frag.lines.is_some() || monolithic(ctx.tree, node) {
            break;
        }
        let edge = {
            let in_flow = |c: &&PlacedChild| {
                let style = ctx.tree.style(ctx.arena.get(c.fragment).node);
                style.float == FloatSide::None && !positioned(style)
            };
            let mut items = frag.children.iter().filter(in_flow);
            let edge = if side == 0 {
                items.next()
            } else {
                items.last()
            };
            if let Some(edge) = edge {
                let style = ctx.tree.style(node);
                if matches!(style.display, Display::Flex | Display::Grid) {
                    let one_row = style.display == Display::Flex
                        && matches!(
                            style.flex_direction,
                            FlexDirection::Row | FlexDirection::RowReverse
                        )
                        && style.flex_wrap == FlexWrap::Nowrap;
                    // A forced edge on any parallel item at this row edge
                    // is an edge of the row as a whole.
                    if ctx.tree.parent(node) == Some(ctx.node)
                        && frag.children.iter().filter(in_flow).any(|item| {
                            (one_row || item.offset.y == edge.offset.y)
                                && ctx
                                    .tree
                                    .style(ctx.arena.get(item.fragment).node)
                                    .column_style()
                                    .breaks[side]
                                    == ColumnBreak::Force
                        })
                    {
                        return ColumnBreak::Force;
                    }
                }
            }
            edge.map(|c| c.fragment)
        };
        if let Some(id) = edge {
            frag = ctx.arena.get(id);
            current = Some(frag.node);
        }
    }
    value
}

/// At a forced break the following box keeps the adjoining margins on
/// its side of the break. The preceding sibling's margin is discarded.
pub(super) fn following_margin(
    ctx: &StepContext<'_>,
    mut frag: std::rc::Rc<Fragment>,
    own: U,
) -> Result<U, LayoutRefusal> {
    let (mut positive, mut negative) = (own.max(Z), own.min(Z));
    for _ in 0..MAX_DEPTH {
        let style = ctx.tree.style(frag.node);
        if style.display != Display::Block
            || monolithic(ctx.tree, frag.node)
            || style.align_content != AlignContent::Normal
            || frag.padding.top != Z
            || frag.border.top != Z
            || frag.lines.is_some()
        {
            break;
        }
        let Some(c) = frag.children.iter().find(|c| {
            let s = ctx.tree.style(ctx.arena.get(c.fragment).node);
            !positioned(s) && s.float == FloatSide::None
        }) else {
            break;
        };
        if c.offset.y != Z {
            break;
        }
        let child = ctx.arena.get(c.fragment);
        let s = ctx.tree.style(child.node);
        let width = frag.size.width
            - frag.padding.left
            - frag.padding.right
            - frag.border.left
            - frag.border.right;
        let margin = resolve_length(s.margin[0], Some(width), ctx.tree.calc_table())
            .map_err(|_| refuse("margin across a break"))?
            .unwrap_or_default();
        positive = positive.max(margin);
        negative = negative.min(margin);
        frag = child;
    }
    Ok((positive + negative).max(Z))
}
