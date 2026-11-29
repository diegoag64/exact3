use super::*;

impl Resume {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        let after = self.after;
        let words = [
            self.column,
            self.start.raw() as u32,
            u32::from(after.is_some()),
            after.map_or(0, |at| at.owner.index),
            after.map_or(0, |at| at.owner.generation),
            after.map_or(0, |at| at.ordinal),
            after.map_or(0, |at| u32::from(at.forced)),
        ];
        let open = self
            .open
            .iter()
            .flat_map(|(node, index)| [node.index, node.generation, *index]);
        for word in words.into_iter().chain(open) {
            bytes.extend(word.to_le_bytes());
        }
        bytes
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() % 4 != 0 {
            return None;
        }
        let words: Vec<u32> = bytes
            .chunks(4)
            .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
            .collect();
        let [column, start, has_after, index, generation, ordinal, forced, open @ ..] =
            words.as_slice()
        else {
            return None;
        };
        if open.len() % 3 != 0 {
            return None;
        }
        Some(Self {
            column: *column,
            start: U::from_raw(*start as i32),
            after: (*has_after != 0).then_some(Break {
                owner: NodeKey {
                    index: *index,
                    generation: *generation,
                },
                ordinal: *ordinal,
                forced: *forced != 0,
            }),
            open: open
                .chunks(3)
                .map(|e| {
                    let node = NodeKey {
                        index: e[0],
                        generation: e[1],
                    };
                    (node, e[2])
                })
                .collect(),
        })
    }

    /// This continuation moved by `delta` in block offset, with top-level
    /// children renumbered by `shift` (`root` is the content's node).
    pub fn moved(&self, delta: U, root: NodeKey, shift: i64) -> Resume {
        let after = self.after.map(|at| Break {
            ordinal: if at.owner == root {
                (i64::from(at.ordinal) + shift) as u32
            } else {
                at.ordinal
            },
            ..at
        });
        Resume {
            column: self.column,
            start: self.start + delta,
            after,
            open: self.open.clone(),
        }
    }

    /// Whether this continuation is `old` moved by `delta` in block offset,
    /// with the top-level children after the change renumbered by `shift`
    /// (`root` is the content's node): the columns after both are the same.
    pub fn moved_from(&self, old: &Resume, delta: U, root: NodeKey, shift: i64) -> bool {
        let after = match (self.after, old.after) {
            (Some(new), Some(old)) => {
                let ordinal = if new.owner == root {
                    i64::from(old.ordinal) + shift
                } else {
                    i64::from(old.ordinal)
                };
                new.owner == old.owner
                    && new.forced == old.forced
                    && i64::from(new.ordinal) == ordinal
            }
            (None, None) => true,
            _ => false,
        };
        after && self.start == old.start + delta && self.open == old.open
    }

    /// The block offset in the unbroken content where the column starts.
    pub fn start(&self) -> U {
        self.start
    }

    /// The first column of the run of top-level children that starts at
    /// `index`, after a column spanner: like a forced break, it keeps the
    /// child's block-start margin.
    pub fn segment(
        ctx: &StepContext<'_>,
        content: &Fragment,
        index: usize,
    ) -> Result<Self, LayoutRefusal> {
        let Some(c) = content.children.get(index) else {
            return Ok(Self::default());
        };
        let style = ctx.tree.style(ctx.arena.get(c.fragment).node);
        let margin = sides(
            style.margin,
            Some(content.size.width),
            ctx.tree.calc_table(),
        )
        .map_err(|_| refuse("margin across a break"))?;
        Ok(Self {
            column: 0,
            start: c.offset.y - margin.top.max(Z),
            after: Some(Break {
                owner: content.node,
                ordinal: index as u32,
                forced: true,
            }),
            open: Vec::new(),
        })
    }
}
