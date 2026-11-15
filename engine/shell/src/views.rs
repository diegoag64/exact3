//! Preserve mounted identities when preparing a candidate tree from scratch.
use exact_kernel::Op;
use exact_runner::instance::{Ids, InstanceStep, Tree};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Default)]
pub(crate) struct Views {
    live: Vec<(exact_plan::NodesId, Vec<InstanceStep>, u32)>,
    map: BTreeMap<u32, u32>,
    next: u32,
}
impl Views {
    pub fn view(&self, raw: u32) -> u32 {
        self.map[&raw]
    }
    pub fn raw(&self, view: u32) -> Option<u32> {
        self.map
            .iter()
            .find_map(|(r, v)| (*v == view).then_some(*r))
    }
    pub fn prepare(&mut self, tree: &Tree, ids: &Ids, ops: &mut [Op]) -> Result<(), String> {
        let mut live = vec![];
        self.map.clear();
        let mut sites: Vec<_> = ids.sites().collect();
        sites.sort_unstable();
        for (raw, _) in sites {
            let (site, path) = tree
                .site(raw)
                .ok_or("candidate node has no instance identity")?;
            let prior = self
                .live
                .iter()
                .position(|(s, p, _)| *s == site && *p == path);
            let view = if let Some(i) = prior {
                self.live.remove(i).2
            } else {
                self.next = self
                    .next
                    .checked_add(1)
                    .ok_or("view identities exhausted; restart the session")?;
                self.next
            };
            self.map.insert(raw, view);
            live.push((site, path, view));
        }
        self.live = live;
        for op in ops {
            if let Op::SetChildren { children, .. } = op {
                for child in children {
                    *child = self.view(*child);
                }
            }
            let id = match op {
                Op::CreateView { id, .. }
                | Op::DestroyView { id }
                | Op::SetProp { id, .. }
                | Op::ClearProp { id, .. }
                | Op::SetStyle { id, .. }
                | Op::ClearStyle { id, .. }
                | Op::SetChildren { id, .. }
                | Op::AttachRoot { id }
                | Op::SetLooks { id, .. } => id,
            };
            *id = self.view(*id);
        }
        Ok(())
    }
}
