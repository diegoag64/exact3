//! Projection of dialog presentations from accepted publication rows and native input.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Presentation {
    pub(super) generation: u32,
    pub(super) phase: DialogPhase,
    pub(super) opened: Option<(Publisher, u64)>,
}

impl Presentation {
    pub(super) fn precedes_opening(self, (publisher, revision): (Publisher, u64)) -> bool {
        self.opened
            .is_some_and(|(source, first)| source == publisher && revision < first)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogPhase {
    Open,
    Closing(Option<(Publisher, u64)>),
    Dismissed,
}

#[derive(Clone, Copy)]
pub(super) struct Transition {
    pub(super) node: Node,
    pub(super) generation: u32,
    pub(super) open: bool,
}

impl DialogPublication {
    pub(super) fn prepare<S: Answering>(
        &mut self,
        publisher: Publisher,
        runner: &Runner<S>,
        scene: &DialogScene<'_>,
        visit: ShownVisit,
    ) -> DialogBatch {
        let (first, rows) = if self.commands {
            runner.dialog_commands()
        } else {
            (0, None)
        };
        let count = rows.map_or(0, |rows| rows.len());
        #[cfg(debug_assertions)]
        {
            self.work[0] += count;
        }
        let commands: Vec<_> = rows
            .into_iter()
            .flatten()
            .zip(first..)
            .filter_map(|(&(target, key, action), position)| {
                ((scene.generation_of_dialog)(target) == Some(key.generation)).then_some((
                    position,
                    DialogCommand { target, action },
                    key,
                ))
            })
            .collect();
        let effect = commands.iter().any(|(_, command, key)| {
            self.is_open(command.target, key.generation)
                != (command.action == DialogAction::ShowModal)
        });
        let shown = self.state(publisher).expect("registered publisher").shown;
        DialogBatch {
            publisher,
            commands,
            commands_end: first + count,
            effect: effect || shown.conflicts_with(visit),
            visit,
        }
    }

    pub(super) fn register(
        &mut self,
        scene: &DialogScene<'_>,
        delta: DialogDelta<'_>,
        batch: DialogBatch,
    ) {
        let DialogDelta {
            stamp,
            whole,
            effect_only: _effect_only,
            removals,
            nodes,
            invocations,
        } = delta;
        #[cfg(debug_assertions)]
        {
            self.work[1] += usize::from(_effect_only);
            self.delivery_work.update(|mut work| {
                work[2] += removals.len()
                    + if whole {
                        self.expected.len()
                    } else {
                        removals.len()
                    };
                work[3] += invocations.len();
                work
            });
        }
        let mut retired = Vec::new();
        let mut transitions = BTreeMap::new();
        if whole {
            retired.extend(self.expected.iter().filter_map(|&(node, entry)| {
                ((scene.generation_of_dialog)(node) != Some(entry.generation))
                    .then_some((node, entry.generation))
            }));
        }
        let navigation = self.navigation
            && (matches!(batch.publisher, Publisher::Image(_))
                || (self.back && batch.publisher == Publisher::Ordinary));
        let mut node_changes = BTreeMap::new();
        #[cfg(debug_assertions)]
        if navigation {
            self.navigation_work.update(|mut work| {
                work[0] += nodes.len() + removals.len();
                work
            });
        }
        for (node, dialog, invocation, removed) in removals {
            if navigation && removed {
                node_changes.insert(node, None);
            }
            if !whole && dialog {
                if let Some(entry) = self.presentation(node) {
                    retired.push((node, entry.generation));
                }
            }
            if invocation {
                transitions.insert(node, None);
            }
        }
        if navigation {
            node_changes.extend(nodes.map(|(node, generation)| (node, Some(generation))));
        }
        transitions.extend(
            invocations.map(|(node, target, command)| {
                (node, Transition::invocation(scene, target, command))
            }),
        );
        #[cfg(debug_assertions)]
        let excess_work = if self.seed_walk {
            (scene.count_rows)()
        } else {
            0
        };
        let state = self
            .state_mut(batch.publisher)
            .expect("registered publisher");
        state.flight = Some(DialogFlight {
            stamp,
            visit: batch.visit,
            retired,
            commands: batch.commands,
            invocations: transitions,
            nodes: node_changes,
            completed_navigation: BTreeSet::new(),
            whole,
            publisher: batch.publisher,
            #[cfg(debug_assertions)]
            excess_work,
        });
    }

    pub(super) fn dismiss(&mut self, node: Node, generation: u32) {
        if self.is_open(node, generation) {
            self.count_transition();
        }
        self.set_presentation(
            node,
            Presentation {
                generation,
                phase: DialogPhase::Dismissed,
                opened: None,
            },
        );
    }

    pub(super) fn presentation(&self, node: Node) -> Option<&Presentation> {
        self.expected
            .iter()
            .find_map(|(id, entry)| (*id == node).then_some(entry))
    }

    fn set_presentation(&mut self, node: Node, presentation: Presentation) {
        if let Some((_, entry)) = self.expected.iter_mut().find(|(id, _)| *id == node) {
            *entry = presentation;
        } else {
            self.expected.push((node, presentation));
        }
    }

    pub(super) fn is_open(&self, node: Node, generation: u32) -> bool {
        self.presentation(node).is_some_and(|entry| {
            entry.generation == generation && matches!(entry.phase, DialogPhase::Open)
        })
    }

    fn count_transition(&self) {
        #[cfg(debug_assertions)]
        self.delivery_work.update(|mut work| {
            work[1] += 1;
            work
        });
    }

    pub(super) fn advance(
        &mut self,
        Transition {
            node,
            generation,
            open,
        }: Transition,
        stamp: (Publisher, u64),
        commanded: bool,
    ) {
        self.count_transition();
        if open {
            let keep = self.presentation(node).is_some_and(|entry| {
                entry.generation == generation
                    && matches!(entry.phase, DialogPhase::Open)
                    && entry
                        .opened
                        .is_some_and(|(publisher, _)| publisher == stamp.0)
            });
            if !keep {
                self.set_presentation(
                    node,
                    Presentation {
                        generation,
                        phase: DialogPhase::Open,
                        opened: Some(stamp),
                    },
                );
            }
        } else if let Some((_, entry)) = self.expected.iter_mut().find(|(id, entry)| {
            *id == node && entry.generation == generation && entry.phase == DialogPhase::Open
        }) {
            entry.phase = DialogPhase::Closing(commanded.then_some(stamp));
        }
    }
}

impl Transition {
    fn invocation(scene: &DialogScene<'_>, node: Node, command: u32) -> Option<Self> {
        let command = Some(command);
        let open = if command == exact_scene::native_command("show-modal").ok() {
            true
        } else if command == exact_scene::native_command("close").ok() {
            false
        } else {
            return None;
        };
        Some(Self {
            node,
            generation: (scene.generation_of_dialog)(node)?,
            open,
        })
    }
}
