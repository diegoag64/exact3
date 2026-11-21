//! Natural sizes enter the drawing engine after their image source is shown.
use super::*;

impl<S: Answering> Drawing<S> {
    pub fn image_sizes(
        &mut self,
        snapshot: &exact_scene::Snapshot,
        sizes: &[exact_scene::NaturalImageSize],
        arena: &[u8],
    ) -> Verdict {
        let Some(shown) = self.shown else {
            return Verdict::Dropped;
        };
        let header = snapshot.header;
        if header.session != self.core.scene.session() {
            return Verdict::WrongSession;
        }
        if header.revision != shown.outer {
            return Verdict::Dropped;
        }
        let Some(runner) = &self.core.runner else {
            return Verdict::Ended;
        };
        let kernel = runner.kernel();
        #[cfg(test)]
        if self.seed_image_size_scan {
            for node in snapshot.all_reading_order() {
                std::hint::black_box(snapshot.item(node));
                self.image_size_work[0] += 1;
            }
        }
        let mut changes = BTreeMap::new();
        let mut seen = std::collections::BTreeSet::new();
        for size in sizes {
            #[cfg(test)]
            {
                self.image_size_work[0] += 1;
            }
            if size.session != header.session {
                return Verdict::WrongSession;
            }
            if size.revision != shown.outer {
                return Verdict::Dropped;
            }
            let Some(source) = arena
                .get(size.source_offset as usize..)
                .and_then(|bytes| bytes.get(..size.source_count as usize))
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
            else {
                return Verdict::AppRefused;
            };
            if !seen.insert(size.node) {
                return Verdict::AppRefused;
            }
            let dimensions = (!source.is_empty()).then_some((size.width, size.height));
            if dimensions.map_or((size.width, size.height) != (0., 0.), |(w, h)| {
                !(w.is_finite() && h.is_finite() && w > 0. && h > 0.)
            }) {
                return Verdict::AppRefused;
            }
            let Some(node) = kernel.node(size.node) else {
                return Verdict::Dropped;
            };
            let current = node
                .props
                .str(exact_kernel::PropId::ImageSource)
                .map(|raw| {
                    if let Some(symbol) = raw.strip_prefix("symbol:") {
                        (2, exact_kernel::apple_symbol_name(symbol))
                    } else if raw.starts_with("https://") || raw.starts_with("http://") {
                        (0, raw)
                    } else {
                        (1, raw)
                    }
                });
            let shown = snapshot
                .row::<exact_scene::ImageSource>(size.node)
                .map(|(row, source)| (row.kind, source.as_str()));
            if snapshot
                .item(size.node)
                .is_none_or(|item| item.node.generation != size.generation)
                || node.key.generation != size.generation
                || node.node_type != exact_kernel::NodeType::Image
                || current != shown
                || shown.map_or("", |(_, shown_source)| shown_source) != source
            {
                return Verdict::Dropped;
            }
            if kernel.arena().intrinsic(node.key.index) != dimensions {
                changes.insert(size.node, (size.generation, dimensions));
            }
        }
        let Some((&node, &(generation, _))) = changes.first_key_value() else {
            return Verdict::Idle;
        };
        let Ok(value) = serde_json::to_vec(&changes) else {
            return Verdict::AppRefused;
        };
        let Ok(value_count) = u32::try_from(value.len()) else {
            return Verdict::AppRefused;
        };
        let record = exact_scene::Observation {
            session: header.session,
            revision: shown.outer,
            generation: header.generation,
            node,
            node_generation: generation,
            kind: exact_scene::Observed::NaturalSize as u32,
            phase: exact_scene::Phase::Completed as u32,
            value_count,
            ..Default::default()
        };
        #[cfg(test)]
        let changes_count = changes.len();
        let verdict = self.core.interim().image_turn(
            Cause::Event(Event::Observed { record, value }),
            |kernel| {
                for (node, (_, dimensions)) in changes {
                    if kernel.set_intrinsic_size(node, dimensions).is_err() {
                        return Verdict::AppRefused;
                    }
                }
                Verdict::Accepted
            },
        );
        if verdict == Verdict::Accepted {
            #[cfg(test)]
            {
                self.image_size_work[1] += changes_count;
            }
            self.since_layout = None;
            self.committed_inputs();
        }
        verdict
    }
}
