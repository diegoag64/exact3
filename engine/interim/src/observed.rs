use super::*;
use exact_scene::{Observation, Observed, Phase, Text};
impl Interim {
    pub(super) fn observed(&mut self, o: Observation, value: &[u8]) -> Verdict {
        if o.session != self.session {
            return Verdict::WrongSession;
        }
        if o.generation != 1 {
            return Verdict::StaleGeneration;
        }
        let generation = |s: &Snapshot| s.item(o.node).map(|i| i.node.generation);
        if o.revision != self.snapshot.header.revision
            || generation(&self.snapshot) != Some(o.node_generation)
            || self.current().ok().as_ref().and_then(generation) != Some(o.node_generation)
        {
            return Verdict::Dropped;
        }
        let (Some(kind), Some(phase)) = (Observed::of(o.kind), Phase::of(o.phase)) else {
            return Verdict::Dropped;
        };
        let text = value
            .get(o.value_offset as usize..)
            .and_then(|v| v.get(..o.value_count as usize))
            .and_then(|v| std::str::from_utf8(v).ok());
        let Some(text) = text else {
            return Verdict::Dropped;
        };
        let runner = self.runner.as_mut().expect("observed node");
        match kind {
            Observed::Composition | Observed::Value => {
                let target = Target::new(o.revision, o.node, o.node_generation);
                if self.snapshot.resolve(&target).is_err() {
                    return Verdict::Dropped;
                }
                if let Some((g, interaction, _)) = self.at.composing.get(&o.node) {
                    if (*g, *interaction) != (o.node_generation, o.interaction) {
                        return Verdict::Dropped;
                    }
                }
                if kind == Observed::Composition && matches!(phase, Phase::Began | Phase::Changed) {
                    let held = self
                        .snapshot
                        .row::<Text>(o.node)
                        .map_or(String::new(), |(_, t)| t.clone());
                    let held = (o.node_generation, o.interaction, held);
                    self.at.composing.entry(o.node).or_insert(held);
                } else {
                    if kind == Observed::Composition {
                        self.at.composing.remove(&o.node);
                    }
                    if phase != Phase::Cancelled {
                        return committed(
                            runner.dispatch(o.node, Raw::Input(ControlValue::Text(text.into()))),
                        );
                    }
                }
            }
            Observed::Navigation if phase == Phase::Completed => {
                return committed(runner.host_back(self.at.top))
            }
            _ => {}
        }
        Verdict::Accepted
    }
}
