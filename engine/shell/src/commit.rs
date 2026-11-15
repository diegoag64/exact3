use crate::*;
use exact_kernel::{export, Op};
impl Shell {
    /// Apply the checked candidate through the retained kernel, preserving its generations.
    pub(crate) fn commit_kernel(
        &mut self,
        candidate: &Kernel,
        mut ops: Vec<Op>,
    ) -> Result<(), String> {
        let read = |k: &Kernel| {
            export::decode(&k.export(None).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
        };
        let old = read(&self.kernel)?;
        let new = read(candidate)?;
        let index = |s: &export::Snapshot| {
            s.rows
                .iter()
                .enumerate()
                .map(|(i, r)| (r.id, i))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let (before, after) = (index(&old), index(&new));
        let mut clear = vec![];
        for (&id, &a) in &before {
            let Some(&b) = after.get(&id) else {
                continue;
            };
            for (prop, _) in old.props[a].iter() {
                if !new.props[b].iter().any(|(p, _)| p == prop) {
                    clear.push(Op::ClearProp { id, prop });
                }
            }
            let mut mask = old.styles[a].mask;
            for (m, n) in mask.words.iter_mut().zip(new.styles[b].mask.words) {
                *m &= !n;
            }
            if mask != exact_kernel::StyleMask::EMPTY {
                clear.push(Op::ClearStyle {
                    id,
                    mask,
                    written: false,
                });
            }
        }
        ops.retain(|op| {
            let id = op.target();
            let Some((&a, &b)) = before.get(&id).zip(after.get(&id)) else {
                return true;
            };
            match op {
                Op::CreateView { .. } => false,
                Op::SetStyle { .. } => old.styles[a] != new.styles[b],
                Op::SetProp { prop, value, .. } => {
                    !old.props[a].iter().any(|(p, v)| p == *prop && v == value)
                }
                Op::SetChildren { children, .. } => self
                    .kernel
                    .node(id)
                    .is_none_or(|n| n.children() != *children),
                Op::AttachRoot { .. } => !self.kernel.roots().contains(&id),
                _ => true,
            }
        });
        clear.append(&mut ops);
        for row in &old.rows {
            if !after.contains_key(&row.id) && row.parent.is_none_or(|p| after.contains_key(&p)) {
                clear.push(Op::DestroyView { id: row.id });
            }
        }
        self.kernel
            .set_root_font_size(self.viewport.font)
            .map_err(|e| e.to_string())?;
        self.kernel
            .apply(0, self.turns.len() as u64 + 1, &clear)
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}
