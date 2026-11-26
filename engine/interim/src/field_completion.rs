use super::super::*;
use exact_kernel::{NodeKey, NodeType};
use exact_plan::EventKind;
use exact_scene::{flag, Observed, Phase, Target};

pub(super) fn required(plan: &Plan) -> bool {
    plan.nodes.iter().any(|node| {
        node.node_type == NodeType::TextInput as u8
            && node
                .handlers
                .iter()
                .any(|handler| plan.handler(handler).event == EventKind::Change)
    })
}

pub(crate) fn completed_value(record: &Observation) -> bool {
    record.kind == Observed::Value as u32 && record.phase == Phase::Completed as u32
}

/// A node in the companion's applied snapshot and the acknowledgement beside it.
#[doc(hidden)]
pub struct DisplayedNode<'a> {
    pub stamp: Acknowledgement,
    pub acknowledged: u64,
    pub flags: u32,
    pub text: &'a str,
}

/// The companion makes its snapshot available through the ordinary input table.
pub(super) struct DisplayedChange<'a> {
    pub stamp: Acknowledgement,
    pub text: &'a str,
    pub secure: bool,
}

#[inline(never)]
pub(super) fn displayed_change<'a, S: Answering>(
    image: &'a dyn CompanionInput<S>,
    node: Node,
) -> Option<DisplayedChange<'a>> {
    let shown = image.displayed(node)?;
    (shown.flags & flag::FIELDCHANGE != 0).then(|| DisplayedChange {
        stamp: Acknowledgement {
            revision: if shown.acknowledged == shown.stamp.revision {
                shown.acknowledged
            } else {
                0
            },
            ..shown.stamp
        },
        text: shown.text,
        secure: image.secure_field(Target::new(shown.stamp.revision, node, 0)),
    })
}

#[inline(never)]
pub(crate) fn admit_shown_field_observation(
    record: Observation,
    revision: u64,
    generation: u32,
) -> Verdict {
    shown_input::shown_observation_envelope(record, revision, generation)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FieldAllocation {
    pub key: NodeKey,
    pub publication: u32,
}

struct Edit {
    allocation: FieldAllocation,
    value: FieldValue,
}

enum FieldValue {
    Open(String),
    Settled { revision: u64, text: String },
}

pub(crate) struct Completions {
    // A recycled arena slot replaces its previous allocation. A generation never reads another.
    edits: BTreeMap<u32, Edit>,
    generation: fn(u64) -> Result<u32, String>,
}

impl Default for Completions {
    fn default() -> Self {
        Self {
            edits: BTreeMap::new(),
            generation: dialog_presentation::publication_generation,
        }
    }
}

pub(crate) struct Completion<'a, S: Answering> {
    stamp: Acknowledgement,
    image: Option<(&'a dyn CompanionInput<S>, &'a str)>,
    pub(crate) secure: bool,
}

impl<S: Answering> Completion<'_, S> {
    pub(crate) fn admits_revision(&self, record: Observation) -> bool {
        self.stamp.revision != 0 && self.stamp.revision == record.revision
    }

    pub(crate) fn image_observation(
        &self,
        engine: &Interim<S>,
        record: Observation,
        value: &[u8],
    ) -> Option<Result<Option<Event>, Verdict>> {
        let (image, _) = self.image?;
        Some(self.admit_image(engine, image, record, value))
    }

    fn admit_image(
        &self,
        engine: &Interim<S>,
        image: &dyn CompanionInput<S>,
        record: Observation,
        value: &[u8],
    ) -> Result<Option<Event>, Verdict> {
        if record.session != self.stamp.session || record.generation != self.stamp.generation {
            return Err(Verdict::Dropped);
        }
        let target = Target::new(record.revision, record.node, record.node_generation);
        let text = host::observation_text(record, value)?;
        if !image.admits(engine, target, flag::EDITABLE) {
            return Err(Verdict::Dropped);
        }
        Ok(Some(Event::Text {
            node: target.node,
            text: text.to_owned(),
        }))
    }
}

impl Completions {
    fn value(&self, allocation: FieldAllocation) -> Option<&FieldValue> {
        self.edits
            .get(&allocation.key.index)
            .filter(|edit| edit.allocation == allocation)
            .map(|edit| &edit.value)
    }

    fn baseline<'a>(value: Option<&'a FieldValue>, shown: u64, text: &'a str) -> &'a str {
        match value {
            Some(FieldValue::Open(baseline)) => baseline,
            Some(FieldValue::Settled { revision, text }) if *revision == shown => text,
            _ => text,
        }
    }

    pub(super) fn begin(
        &self,
        allocation: FieldAllocation,
        shown: u64,
        text: &str,
    ) -> Option<String> {
        let value = self.value(allocation);
        if matches!(value, Some(FieldValue::Open(_))) {
            return None;
        }
        Some(Self::baseline(value, shown, text).into())
    }

    pub(super) fn after_edit(&mut self, allocation: FieldAllocation, baseline: String) {
        self.save(allocation, FieldValue::Open(baseline));
    }

    fn settle(&mut self, allocation: FieldAllocation, revision: u64, text: String, shown: &str) {
        if text == shown {
            self.edits.remove(&allocation.key.index);
        } else {
            self.save(allocation, FieldValue::Settled { revision, text });
        }
    }

    fn save(&mut self, allocation: FieldAllocation, value: FieldValue) {
        self.edits
            .insert(allocation.key.index, Edit { allocation, value });
    }
}

impl<S: Answering> Interim<S> {
    #[inline(never)]
    pub(crate) fn dispatch_completed_observation(
        &mut self,
        event: &Event,
        shown_secure: bool,
        companion: Option<&dyn CompanionInput<S>>,
        legacy_generation: &mut u32,
    ) -> Option<Verdict> {
        let Event::Observed { record, value } = event else {
            return None;
        };
        let completed = completed_value(record);
        let field = if completed || companion.is_none() && shown_input::field_observation(record) {
            self.field_completion(record, companion)
        } else {
            None
        };
        let Some(completion) = field else {
            // A plain image with a Change reader has a construction generation.
            // Its other field observations still lower through the ordinary host.
            if shown_input::field_observation(record)
                && companion.is_some_and(|image| {
                    image.dialog_scope().is_none()
                        && image.generation() == record.generation
                        && record.generation != 1
                })
            {
                *legacy_generation = self.scene.acknowledged_observation().generation;
            }
            return None;
        };
        let mut cause = event.clone();
        let secure = shown_secure
            || completion.secure
            || if companion.is_some() {
                // The image publisher holds the displayed field, independently of the core scene.
                self.live_field_privacy(record.node, Some(record.node_generation))
                    .unwrap_or(true)
            } else {
                self.delivery_is_private(event)
            };
        let superseded = completed && !completion.admits_revision(*record);
        if secure {
            self.mask_private_record(record::PrivateRecord::Cause(&mut cause));
        } else if superseded {
            // Nothing runs for it, and the field may have been private when it was captured.
            if let Event::Observed { record, value } = &mut cause {
                record::clear_observation(record, value);
            }
        } else if companion.is_none() || !completion.admits_revision(*record) {
            if let Event::Observed { record, value } = &mut cause {
                self.mask_lost_field_observation(record, value);
            }
        }

        let verdict = self.posted_turn(Cause::Event(cause), |engine| {
            if superseded {
                return Verdict::Dropped;
            }
            let Some(runner) = &engine.runner else {
                return Verdict::Dropped;
            };
            let resolved = completion
                .image_observation(engine, *record, value)
                .unwrap_or_else(|| {
                    layout::with_input_facts(runner, engine.at.scene_facts(), |facts| {
                        engine
                            .scene
                            .observed(*record, value, runner.kernel(), facts)
                    })
                });
            if completed {
                let Ok(Some(Event::Text { text, .. })) = resolved else {
                    return Verdict::Dropped;
                };
                engine.commit_completed_value(*record, completion.image.map(|(_, text)| text), text)
            } else {
                match resolved {
                    Ok(edit) => engine.commit_observed_edit(*record, edit),
                    Err(verdict) => verdict,
                }
            }
        });
        if secure {
            self.mask_private_record(record::PrivateRecord::Writes);
        }
        Some(verdict)
    }

    fn field_completion<'a>(
        &self,
        record: &Observation,
        companion: Option<&'a dyn CompanionInput<S>>,
    ) -> Option<Completion<'a, S>> {
        let (stamp, secure, image) = if let Some(companion) = companion {
            let shown = displayed_change(companion, record.node)?;
            (shown.stamp, shown.secure, Some((companion, shown.text)))
        } else {
            let shown = self.scene.snapshot();
            let node = shown.item(record.node)?.node;
            if node.flags & flag::FIELDCHANGE == 0 {
                return None;
            }
            let secure = shown
                .row::<exact_scene::FieldHints>(record.node)
                .is_some_and(|(hints, _)| hints.secure != 0);
            (self.scene.acknowledged_observation(), secure, None)
        };
        Some(Completion {
            stamp,
            secure,
            image,
        })
    }

    #[doc(hidden)]
    pub fn field_publication_generation(&self) -> Result<Option<u32>, String> {
        self.input_slots
            .completions()
            .map(|fields| (fields.generation)(self.scene.session()))
            .transpose()
    }

    pub(super) fn commit_completed_value(
        &mut self,
        record: Observation,
        image_text: Option<&str>,
        text: String,
    ) -> Verdict {
        let Some(runner) = &mut self.runner else {
            return Verdict::Dropped;
        };
        let Some(field) = runner.kernel().node(record.node).filter(|field| {
            field.key.generation == record.node_generation && field.node_type == NodeType::TextInput
        }) else {
            return Verdict::Dropped;
        };
        let allocation = FieldAllocation {
            key: field.key,
            publication: record.generation,
        };
        let shown_text =
            image_text.unwrap_or_else(|| shown_text(self.scene.snapshot(), record.node));
        let fields = self
            .input_slots
            .completions_mut()
            .expect("selected Change reader");
        let previous = fields.value(allocation);
        let open = matches!(previous, Some(FieldValue::Open(_)));
        let baseline = Completions::baseline(previous, record.revision, shown_text);
        if baseline == text {
            if open {
                fields.settle(allocation, record.revision, text, shown_text);
            }
            return Verdict::Accepted;
        }
        let verdict = committed(
            &mut self.at.refusal,
            runner.dispatch(record.node, Raw::Change(ControlValue::Text(text.clone()))),
        );
        if verdict == Verdict::Accepted {
            fields.settle(allocation, record.revision, text, shown_text);
            if let Some(progress) = &mut self.input_slots.fields {
                progress.applied(record.node, record.node_generation);
            }
        }
        verdict
    }

    fn commit_observed_edit(&mut self, record: Observation, edit: Option<Event>) -> Verdict {
        let runner = self
            .runner
            .as_mut()
            .expect("an admitted observation has a runner");
        let Some(key) = runner.kernel().arena().key_of(record.node) else {
            return Verdict::Dropped;
        };
        let allocation = FieldAllocation {
            key,
            publication: record.generation,
        };
        let fields = self
            .input_slots
            .completions_mut()
            .expect("selected Change reader");
        let shown = self.scene.snapshot();
        let baseline = (record.revision == self.scene.acknowledged_observation().revision)
            .then(|| fields.begin(allocation, record.revision, shown_text(shown, record.node)))
            .flatten();
        let delivered_text = edit.is_some();
        let verdict = match edit {
            Some(Event::Text { node, text }) => committed(
                &mut self.at.refusal,
                runner.dispatch(node, Raw::Input(ControlValue::Text(text))),
            ),
            None => Verdict::Accepted,
            _ => unreachable!("a field observation only produces text"),
        };
        if verdict == Verdict::Accepted {
            if let Some(baseline) = baseline {
                fields.after_edit(allocation, baseline);
            }
            if delivered_text {
                if let Some(progress) = &mut self.input_slots.fields {
                    progress.applied(record.node, record.node_generation);
                }
            }
        }
        verdict
    }
}

pub(super) fn shown_text(shown: &exact_scene::Snapshot, node: Node) -> &str {
    shown
        .row::<exact_scene::Text>(node)
        .map_or("", |(_, text)| text.as_str())
}
