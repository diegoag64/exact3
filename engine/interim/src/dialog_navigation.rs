use super::guards::enabled_back_guard;
use super::*;

impl<S: Answering> Interim<S> {
    pub(super) fn dispatch_dialog_back(&mut self, publisher: Publisher) -> Option<Verdict> {
        if !self.accepts_input_publisher(publisher) {
            return Some(Verdict::OutOfOrder);
        }
        // A standalone image host runs Back through the ordinary engine queue.
        let publisher = if publisher == Publisher::Ordinary
            && self.publication_owner() == Publisher::Ordinary
            && !self.dialog_publisher_seeded("ordinary back")
        {
            let dialogs = self.dialogs.as_ref()?.publication();
            if dialogs.core.acknowledged.is_none() && dialogs.core.flight.is_none() {
                dialogs.standalone_shown_image().unwrap_or(publisher)
            } else {
                publisher
            }
        } else {
            publisher
        };
        self.reconcile_companion_dialogs(publisher);
        let dialogs = self.dialogs.as_ref()?.publication();
        if !dialogs.back {
            return None;
        }
        let state = dialogs.state(publisher)?;
        let shown = state.shown;
        let runner = self.runner.as_ref()?;
        #[cfg(exact_native)]
        let pressed = |id| {
            runner
                .handlers_of(id)
                .contains(&exact_plan::EventKind::Press)
        };
        let facts = self.at.scene_facts();
        #[cfg(exact_native)]
        let facts = Facts {
            pressed: Some(&pressed),
            ..facts
        };
        let live = self
            .scene
            .navigation_for_guards(self.at.top, runner.kernel(), &facts)
            .and_then(|(binding, coverage)| {
                let (entry, outlet) = binding?;
                enabled_back_guard(runner, entry, outlet, dialogs, &coverage)
            });
        if shown.conflicts_with(ShownVisit {
            id: self.at.top,
            guard: live,
        }) {
            return Some(Verdict::Dropped);
        }
        let (_, id, _) = live?;
        let runner = self.runner.as_mut()?;
        Some(committed(
            &mut self.at.refusal,
            runner.dispatch(id, Raw::Press),
        ))
    }

    #[cfg(exact_native)]
    pub(super) fn observe_presented_navigation(
        &mut self,
        source: Publisher,
        record: Observation,
        value: &[u8],
    ) -> Option<Verdict> {
        use exact_scene::Phase;

        if !self.accepts_input_publisher(source) {
            return Some(Verdict::OutOfOrder);
        }
        let stamp = Acknowledgement::new(record.session, record.revision, record.generation);
        let carrier = self.dialogs.as_ref()?.publication();
        // A refusal advances the producer's snapshot without changing what the host shows.
        let publisher = if source == Publisher::Ordinary
            && carrier.core.flight.is_none()
            && carrier.core.shown.guard.is_some()
            && carrier.core.acknowledged == Some(stamp)
            && self.scene.snapshot().header.revision > record.revision
        {
            Publisher::Ordinary
        } else {
            Publisher::Image(record.generation)
        };
        match source {
            Publisher::Ordinary => {}
            Publisher::Image(_) if source == publisher => {}
            Publisher::Image(_) if self.dialog_publisher_seeded("navigation") => return None,
            Publisher::Image(_) => return Some(Verdict::StaleGeneration),
            #[cfg(exact_canvas_draw)]
            Publisher::Canvas => return None,
        };
        carrier.state(publisher)?;
        if record.session != self.scene.session() {
            return Some(Verdict::WrongSession);
        }
        if matches!(publisher, Publisher::Image(_)) {
            let scope = carrier.companion.as_ref()?.upgrade()?;
            if scope.publisher() != publisher || scope.retired.get() {
                return Some(Verdict::StaleGeneration);
            }
            self.reconcile_companion_dialogs(publisher);
        }
        let phase = Phase::of(record.phase);
        let value = value
            .get(record.value_offset as usize..)
            .and_then(|value| value.get(..record.value_count as usize));
        let publication = self.dialogs.as_ref()?.publication();
        let state = publication.state(publisher)?;
        #[cfg(debug_assertions)]
        publication.navigation_work.update(|mut work| {
            if self.dialog_publisher_seeded("navigation walk") {
                work[2] += state
                    .held_nodes
                    .iter()
                    .inspect(|row| {
                        std::hint::black_box(row);
                    })
                    .count();
            }
            work
        });
        if phase.is_none()
            || value.is_none_or(|bytes| std::str::from_utf8(bytes).is_err())
            || state.navigation_node(
                stamp,
                record.node,
                #[cfg(debug_assertions)]
                &publication.navigation_work,
            ) != Some(record.node_generation)
            || !self.navigation_target_is_live(&record)
        {
            return Some(Verdict::Dropped);
        }
        if phase != Some(Phase::Completed) {
            return Some(Verdict::Accepted);
        }
        Some(self.attempt_navigation(publisher, record.revision, record.interaction))
    }

    #[cfg(exact_native)]
    pub(super) fn attempt_navigation(
        &mut self,
        publisher: Publisher,
        revision: u64,
        interaction: u32,
    ) -> Verdict {
        let seeded = self.dialog_publisher_seeded("interaction");
        let publication = self.dialogs.as_mut().unwrap().publication_mut();
        let Some(attempts) = publication
            .state_mut(publisher)
            .and_then(|state| state.navigation_attempts(revision))
        else {
            return Verdict::Dropped;
        };
        if attempts.contains(&interaction) && !seeded {
            return Verdict::Dropped;
        }
        let verdict = self.complete_navigation(publisher);
        let attempted = matches!(verdict, Verdict::Accepted | Verdict::CommitRefused);
        if attempted || self.dialog_publisher_seeded("record dropped navigation") {
            let publication = self.dialogs.as_mut().unwrap().publication_mut();
            publication
                .state_mut(publisher)
                .and_then(|state| state.navigation_attempts(revision))
                .expect("the presentation is held for the whole turn")
                .insert(interaction);
            #[cfg(debug_assertions)]
            publication.navigation_work.update(|mut work| {
                work[3] += 1;
                work
            });
        }
        verdict
    }

    #[doc(hidden)]
    #[cfg(exact_native)]
    pub fn navigation_target_is_live(&self, record: &Observation) -> bool {
        let Some(runner) = &self.runner else {
            return false;
        };
        let kernel = runner.kernel();
        let target = kernel
            .node(record.node)
            .filter(|node| node.key.generation == record.node_generation);
        std::iter::successors(target, |node| node.parent.and_then(|id| kernel.node(id))).any(
            |node| {
                #[cfg(debug_assertions)]
                if let Some(carrier) = &self.dialogs {
                    carrier.publication().navigation_work.update(|mut work| {
                        work[2] += 1;
                        work
                    });
                }
                node.is_root
            },
        )
    }

    #[cfg(exact_native)]
    fn complete_navigation(&mut self, publisher: Publisher) -> Verdict {
        let guarded_back = self
            .dialogs
            .as_ref()
            .and_then(|carrier| carrier.hooks().back);
        if let Some(verdict) = guarded_back.and_then(|back| back(self, publisher)) {
            return verdict;
        }
        self.host_back()
    }
}

impl DialogPublication {
    fn standalone_shown_image(&self) -> Option<Publisher> {
        let scope = self.companion.as_ref()?.upgrade()?;
        let publisher = scope.publisher();
        let image = self.state(publisher)?;
        (!scope.retired.get()
            && (image.acknowledged.is_some()
                || scope
                    .receipt
                    .get()
                    .is_some_and(|(_, receipt)| receipt == DialogReceipt::Silent)))
        .then_some(publisher)
    }
}

impl PublisherState {
    #[cfg(exact_native)]
    fn navigation_node(
        &self,
        stamp: Acknowledgement,
        node: Node,
        #[cfg(debug_assertions)] work: &Cell<[usize; 4]>,
    ) -> Option<u32> {
        let read_held = || {
            #[cfg(debug_assertions)]
            work.update(|[prepared, settled, reads, attempts]| {
                [prepared, settled, reads + 1, attempts]
            });
            self.held_nodes.get(&node).copied()
        };
        match &self.flight {
            Some(flight) if flight.stamp == stamp => {
                #[cfg(debug_assertions)]
                work.update(|[prepared, settled, reads, attempts]| {
                    [prepared, settled, reads + 1, attempts]
                });
                match flight.nodes.get(&node) {
                    Some(generation) => *generation,
                    None if !flight.whole => read_held(),
                    None => None,
                }
            }
            None if self.acknowledged == Some(stamp) => read_held(),
            _ => None,
        }
    }

    #[cfg(exact_native)]
    fn navigation_attempts(&mut self, revision: u64) -> Option<&mut BTreeSet<u32>> {
        if let Some(flight) = self
            .flight
            .as_mut()
            .filter(|f| f.stamp.revision == revision)
        {
            Some(&mut flight.completed_navigation)
        } else if self
            .acknowledged
            .is_some_and(|stamp| stamp.revision == revision)
        {
            Some(&mut self.completed_navigation)
        } else {
            None
        }
    }
}
