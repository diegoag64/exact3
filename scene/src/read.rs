//! What a consumer may ask of the last revision it applied. Each answer is derived here from
//! the records, once, so no host decides it again.
use crate::*;

/// Each scroller's live offset, which the platform owns while it scrolls.
pub type Offset<'a> = &'a dyn Fn(u32) -> (f32, f32);

pub(crate) fn input_read<T>(facts: Option<&Facts>, read: impl FnOnce() -> T) -> T {
    if let Some(facts) = facts {
        facts.count_input();
    }
    read()
}

impl Snapshot {
    pub fn item(&self, node: u32) -> Option<&Item> {
        self.items.get(&node)
    }

    /// The node's parent; none for a root.
    pub fn parent(&self, node: u32) -> Option<u32> {
        self.parents.get(&node).copied()
    }

    /// A node's row in a side table.
    pub fn row<R: Side>(&self, node: u32) -> Option<&(R, String)> {
        R::of(&self.sides).get(&u64::from(node))
    }

    /// The navigation entries, each with its URL, in the router's order.
    pub fn entries(&self) -> Vec<&(Entry, String)> {
        let mut entries: Vec<_> = self.sides.entries.values().collect();
        entries.sort_by_key(|(e, _)| if cfg!(exact_native) { e.stack_order() } else { e.order });
        entries
    }

    /// The applied tables, in preorder, as a fresh walk would make them.
    pub fn tables(&self) -> Tables {
        let ids = self.roots.iter().flat_map(|&r| self.preorder(r, false));
        let items = ids.map(|n| self.items[&n].clone()).collect();
        Tables { roots: self.roots.clone(), items, sides: self.sides.clone() }
    }

    /// The authored role, else the kind's.
    pub fn role(&self, node: u32) -> Option<Role> {
        let authored = self.row::<Authored>(node).and_then(|(r, _)| Role::of(r.role));
        Some(authored.unwrap_or(Kind::of(self.items.get(&node)?.node.kind)?.role()))
    }

    /// The object `host` makes for the node: its kind's tier, raised by its rows in the tables
    /// that raise one.
    pub fn tier(&self, node: u32, host: Host) -> Option<Tier> {
        let n = self.items.get(&node)?.node;
        Some(self.sides.tier(node, host, Kind::of(n.kind)?.tier(host, n.flags)))
    }

    /// The accessible name: the authored label, else, for a role named by its content, its
    /// text or the texts below it in reading order, joined by spaces.
    pub fn name(&self, node: u32) -> Option<String> {
        self.name_in(node, true)
    }

    /// The content name for inspection, including covered entry roots and descendants.
    pub fn content_name(&self, node: u32) -> Option<String> {
        self.name_in(node, false)
    }

    fn name_in(&self, node: u32, live: bool) -> Option<String> {
        if let Some((_, label)) = self.row::<Label>(node) {
            return Some(label.clone());
        }
        let content = self.role(node)?.from_content().then(|| self.preorder(node, live));
        let texts = content.into_iter().flatten().filter_map(|n| self.row::<Text>(n));
        Some(texts.map(|(_, t)| t.as_str()).collect::<Vec<_>>().join(" "))
    }

    /// Whether the node is inside a covered entry's content: shown, but taking no input and
    /// not read.
    pub fn inert(&self, node: u32) -> bool {
        self.inert_reading(node, None)
    }

    fn inert_reading(&self, node: u32, facts: Option<&Facts>) -> bool {
        let uncovered = self.covered.is_empty();
        #[cfg(exact_native)]
        let uncovered = uncovered && Covered::of(&self.sides).is_empty();
        if uncovered {
            return false;
        }
        let mut at = Some(node);
        while let Some(id) = at {
            #[cfg(exact_native)]
            {
                if input_read(facts, || self.row::<Covered>(id)).is_some_and(|(r, _)| r.whole != 0)
                {
                    return true;
                }
            }
            if input_read(facts, || self.covered.contains(&id)) {
                return true;
            }
            at = input_read(facts, || self.parent(id));
        }
        false
    }

    /// The subtree under `node` in preorder, without inert subtrees when `live`.
    fn preorder(&self, node: u32, live: bool) -> Vec<u32> {
        self.preorder_visiting(node, live, &mut || {})
    }

    fn preorder_visiting(&self, node: u32, live: bool, visit: &mut impl FnMut()) -> Vec<u32> {
        let (mut out, mut stack) = (vec![], vec![node]);
        while let Some(id) = stack.pop() {
            visit();
            if let Some(item) = self.items.get(&id).filter(|_| !live || !self.covered.contains(&id))
            {
                stack.extend(item.children.iter().rev());
                out.push(id);
            }
        }
        out
    }

    /// Reading order, which is also sequential focus order: the child lists in preorder,
    /// without inert entries.
    pub fn reading_order(&self) -> Vec<u32> {
        self.roots.iter().flat_map(|&r| self.preorder(r, true)).collect()
    }

    /// Reading order with one observation per traversal step, including covered roots.
    #[cfg(exact_scene_admission)]
    pub fn reading_order_visiting(&self, mut visit: impl FnMut()) -> Vec<u32> {
        self.roots.iter().flat_map(|&r| self.preorder_visiting(r, true, &mut visit)).collect()
    }

    /// All nodes in structural reading order, including covered entries for inspection.
    pub fn all_reading_order(&self) -> Vec<u32> {
        self.roots.iter().flat_map(|&r| self.preorder(r, false)).collect()
    }

    /// A frame in window coordinates before live scrolling or transforms.
    pub fn window_frame(&self, node: u32) -> Option<(f32, f32, f32, f32)> {
        let n = self.item(node)?.node;
        let (mut x, mut y, mut at) = (n.x, n.y, node);
        while let Some(p) = self.parent(at) {
            let n = self.item(p)?.node;
            (x, y, at) = (x + n.x, y + n.y, p);
        }
        Some((x, y, n.width, n.height))
    }

    /// The intersected scroll clips of ancestors, in window space at offset zero.
    /// A node clips descendants, never its own paint or a sibling's.
    pub fn scroll_clip(&self, node: u32) -> Option<(f32, f32, f32, f32)> {
        let (mut at, mut clip) = (self.parent(node), None::<(f32, f32, f32, f32)>);
        while let Some(id) = at {
            if let Some((r, _)) = self.row::<ClipRect>(id) {
                let (x, y, _, _) = self.window_frame(id)?;
                let rect = (x + r.x, y + r.y, r.width, r.height);
                clip = Some(match clip {
                    None => rect,
                    Some((a, b, w, h)) => {
                        let (left, top) = (a.max(rect.0), b.max(rect.1));
                        let right = (a + w).min(rect.0 + rect.2).max(left);
                        let bottom = (b + h).min(rect.1 + rect.3).max(top);
                        (left, top, right - left, bottom - top)
                    }
                });
            }
            at = self.parent(id);
        }
        clip
    }

    /// Input eligibility, including the covered-entry gate.
    #[cfg(exact_native)]
    fn native_pointer(&self, node: u32) -> bool {
        self.row::<Effect>(node).is_none_or(|(r, _)| r.interactive != 0)
    }
    pub fn takes_input(&self, node: u32) -> bool {
        #[cfg(exact_native)]
        if !self.native_pointer(node) {
            return false;
        }
        self.item(node).is_some_and(|i| takes(i.node.flags) && !self.inert(node))
    }

    /// Preorder with each sibling list stably sorted by the producer's stacking rank.
    pub fn paint_order(&self) -> Vec<u32> {
        let mut out = Vec::new();
        let mut stack: Vec<_> = self.roots.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            out.push(n);
            stack.extend(self.ordered_children(n).into_iter().rev());
        }
        out
    }

    fn ordered_children(&self, node: u32) -> Vec<u32> {
        let mut children = self.items[&node].children.clone();
        children.sort_by_key(|&c| self.row::<PaintOrder>(c).map_or(0, |(r, _)| r.rank));
        children
    }

    /// The topmost node that takes input whose hit region (its frame and slop) holds the
    /// point inside every ancestor's clip, given each scroller's live offset, which the
    /// platform owns while it scrolls.
    pub fn hit(&self, x: f32, y: f32, offset: Offset) -> Option<u32> {
        self.roots.iter().rev().find_map(|&r| self.hit_in(r, (0., 0.), (x, y), offset))
    }

    fn hit_in(&self, id: u32, origin: (f32, f32), at: (f32, f32), offset: Offset) -> Option<u32> {
        let item = self.items.get(&id).filter(|_| !self.covered.contains(&id))?;
        let (n, s) = (&item.node, self.row::<Slop>(id).map_or(Slop::default(), |(s, _)| *s));
        let (ox, oy) = (origin.0 + n.x, origin.1 + n.y);
        let within =
            |x: f32, y: f32, w: f32, h: f32| at.0 >= x && at.0 < x + w && at.1 >= y && at.1 < y + h;
        let scrolls = n.flags & flag::SCROLLS != 0;
        // A ClipRect bounds descendants only, in the owner's box before its own offset (R16).
        let open = |(c, _): &(ClipRect, String)| within(ox + c.x, oy + c.y, c.width, c.height);
        if self.row(id).is_none_or(open) && (!scrolls || within(ox, oy, n.width, n.height)) {
            let (sx, sy) = if scrolls { offset(id) } else { (0., 0.) };
            let mut hits = self
                .ordered_children(id)
                .into_iter()
                .rev()
                .filter_map(|c| self.hit_in(c, (ox - sx, oy - sy), at, offset));
            if let Some(hit) = hits.next() {
                return Some(hit);
            }
        }
        #[cfg(exact_native)]
        if !self.native_pointer(id) {
            return None;
        }
        let (w, h) = (n.width + s.left + s.right, n.height + s.top + s.bottom);
        (takes(n.flags) && within(ox - s.left, oy - s.top, w, h)).then_some(id)
    }

    /// The node an input names, if it is still what was shown: held at the generation the
    /// input saw, and not inert. A row rebound to another item since has another generation.
    pub fn resolve(&self, target: &Target) -> Refused<u32> {
        self.resolve_reading(target, None)
    }

    pub(crate) fn resolve_reading(&self, target: &Target, facts: Option<&Facts>) -> Refused<u32> {
        let (node, seen, held) =
            (target.node, target.generation, input_read(facts, || self.header.revision));
        if target.revision > held {
            return Err(format!(
                "input against revision {} is ahead of the held {held}; resolve it after that revision applies",
                target.revision
            ));
        }
        match input_read(facts, || self.items.get(&node)).map(|i| (i.node.generation, i.node.flags))
        {
            None => Err(format!("node {node} is gone; the input is dropped")),
            Some((g, _)) if g != seen => Err(format!(
                "node {node} generation {seen} is stale against the held {g}: it was rebound; the input is dropped"
            )),
            #[cfg(exact_native)]
            Some(_) if !input_read(facts, || self.native_pointer(node)) => {
                Err(format!("node {node} has pointer-events none; target an eligible descendant"))
            }
            Some(_) if self.inert_reading(node, facts) => Err(format!(
                "node {node} is covered by a later entry; only the top entry takes input"
            )),
            Some((_, flags)) if !takes(flags) => {
                Err(format!("node {node} takes no input; the input is dropped"))
            }
            Some(_) => Ok(node),
        }
    }
}
pub(crate) fn takes(flags: u32) -> bool {
    flags & (flag::PRESSABLE | flag::EDITABLE) != 0 && flags & flag::DISABLED == 0
}

#[cfg(exact_scene_admission)]
impl Snapshot {
    /// The deepest active title, with later document order winning a tie.
    pub fn document_title(&self, order: &[u32]) -> Option<&str> {
        let mut deepest = 0;
        let mut winners = Ids::new();
        for (row, _) in self.sides.titles.values() {
            if self.inert(row.node) {
                continue;
            }
            let depth = std::iter::successors(self.parent(row.node), |&id| self.parent(id)).count();
            if depth > deepest {
                deepest = depth;
                winners.clear();
            }
            if depth == deepest {
                winners.insert(row.node);
            }
        }
        let id = match winners.len() {
            0 => return None,
            1 => *winners.first()?,
            _ => *order.iter().rev().find(|id| winners.contains(id))?,
        };
        self.row::<DocumentTitle>(id).map(|(_, title)| title.as_str())
    }
}

#[cfg(exact_native)]
impl Snapshot {
    /// A posted input can arrive before the scene has published an earlier navigation turn.
    pub fn reader_visits_match(
        &self,
        kernel: &exact_kernel::Kernel,
        visits: &[(u64, String)],
        presented: Option<PresentedStack<'_>>,
    ) -> bool {
        visits.len() == self.sides.entries.len()
            && visits.iter().enumerate().all(|(order, (visit, _))| {
                self.sides.entries.get(visit).is_some_and(|(entry, _)| {
                    let Ok(expected) = crate::entry_order(order).and_then(|order| {
                        Entry::new(*visit, 0, 0, order, 0, 0).with_selection(presented)
                    }) else {
                        return false;
                    };
                    (entry.stack_order(), entry.presented_stack)
                        == (expected.stack_order(), expected.presented_stack)
                        && kernel.node(entry.node).is_some()
                        && crate::receipts::navigation_binding(kernel, entry.node).is_ok_and(
                            |binding| {
                                binding.is_some_and(|(id, outlet, _)| {
                                    (id, outlet) == (*visit, entry.outlet)
                                })
                            },
                        )
                })
            })
    }
}

impl Snapshot {
    /// The published entry for a visit.
    pub fn entry(&self, visit: u64) -> Option<&Entry> {
        self.sides.entries.get(&visit).map(|(entry, _)| entry)
    }

    /// Whether the published field has an enabled single-line submit handler.
    pub fn field_accepts_submit(&self, node: u32) -> bool {
        self.item(node).is_some_and(|item| item.node.flags & flag::FIELDSUBMIT != 0)
    }
}
