use super::{validate, State};
use crate::{ApplyError, Kernel, NodeType, Op, PropId, ViewId};
use std::collections::BTreeMap;

impl Kernel {
    /// Resolve action targets against the document this batch would leave.
    ///
    /// The retained id index supplies old names and the batch supplies new ones.
    /// The staged topology determines which candidates will be in the scene.
    pub fn dialog_targets(
        &self,
        ops: &[Op],
        names: &[&str],
        #[cfg(debug_assertions)] work: &mut [usize; 3],
    ) -> Result<Vec<Option<ViewId>>, ApplyError> {
        let mut targets: BTreeMap<&str, Vec<ViewId>> = names
            .iter()
            .map(|&name| {
                let old = self
                    .find_by_id(name)
                    .into_iter()
                    .filter_map(|key| self.node_by_key(key).map(|node| node.id))
                    .collect();
                (name, old)
            })
            .collect();
        let mut writes = BTreeMap::new();
        let mut created = BTreeMap::new();
        for (at, op) in ops.iter().enumerate() {
            #[cfg(debug_assertions)]
            {
                work[0] += 1;
            }
            match op {
                Op::CreateView { id, .. } => {
                    created.insert(*id, at);
                }
                Op::SetProp { id, prop, value }
                    if matches!(
                        prop,
                        PropId::Id
                            | PropId::SemanticTag
                            | PropId::AccessibilityRole
                            | PropId::Popover
                    ) =>
                {
                    if *prop == PropId::Id {
                        if let Some(found) = value.as_str().and_then(|s| targets.get_mut(s)) {
                            found.push(*id);
                        }
                    }
                    writes.insert((*id, *prop), (at, value.as_str()));
                }
                Op::ClearProp { id, prop }
                    if matches!(
                        prop,
                        PropId::Id
                            | PropId::SemanticTag
                            | PropId::AccessibilityRole
                            | PropId::Popover
                    ) =>
                {
                    writes.insert((*id, *prop), (at, None));
                }
                _ => {}
            }
        }
        let mut output = Vec::with_capacity(names.len());
        validate(
            self.arena(),
            ops,
            Some(&mut |staged| {
                let mut resolved = BTreeMap::new();
                for (&name, candidates) in &mut targets {
                    candidates.sort_unstable();
                    candidates.dedup();
                    let target = candidates.iter().copied().find_map(|id| {
                        #[cfg(debug_assertions)]
                        {
                            work[1] += 1;
                        }
                        let old = match staged.state(id) {
                            State::Live(_) => self.node(id),
                            State::Created(_) => None,
                            State::Destroyed | State::Unknown => return None,
                        };
                        let prop = |prop| {
                            writes
                                .get(&(id, prop))
                                .filter(|(at, _)| old.is_some() || *at > created[&id])
                                .map_or_else(|| old.as_ref()?.props.str(prop), |(_, value)| *value)
                        };
                        if name.is_empty() || prop(PropId::Id) != Some(name) {
                            return None;
                        }
                        for ancestor in std::iter::successors(Some(id), |&id| staged.parent_of(id))
                        {
                            #[cfg(debug_assertions)]
                            {
                                work[2] += 1;
                            }
                            if matches!(
                                staged.state(ancestor),
                                State::Live(NodeType::Text) | State::Created(NodeType::Text)
                            ) {
                                return None;
                            }
                            if staged.is_root(ancestor) {
                                let dialog = crate::invocation::is_modal_target(
                                    prop(PropId::SemanticTag),
                                    prop(PropId::AccessibilityRole),
                                    prop(PropId::Popover).is_some(),
                                );
                                return Some(dialog.then_some(id));
                            }
                        }
                        None
                    });
                    resolved.insert(name, target.flatten());
                }
                output.extend(names.iter().map(|name| resolved[name]));
            }),
        )?;
        Ok(output)
    }
}
