//! The guard reader is shared by ordinary, image and live navigation.
use super::*;

fn project_guard<S: Answering, R>(
    runner: &Runner<S>,
    publication: &DialogPublication,
    coverage: Option<NavigationCoverage>,
    read: impl FnOnce(&dyn Fn(u32, u32) -> bool) -> R,
) -> R {
    read(&|node, outlet| {
        coverage.as_ref().is_some_and(|coverage| {
            enabled_back_guard(runner, node, outlet, publication, coverage).is_some()
        })
    })
}

pub(super) fn next_with_back_guard<S: Answering>(
    runner: &Runner<S>,
    carrier: &dyn DialogCarrier<S>,
    host: &mut host::Host,
    facts: &Facts,
) -> Result<Option<Revision>, String> {
    let coverage = host
        .navigation_for_guards(0, runner.kernel(), facts)
        .map(|(_, coverage)| coverage);
    project_guard(runner, carrier.publication(), coverage, |guard| {
        host.next(
            runner.kernel(),
            &Facts {
                back_guard: Some(guard),
                ..*facts
            },
        )
    })
}

pub(super) fn project_image_guard<S: Answering>(
    engine: &Interim<S>,
    publish: &mut dyn FnMut(Option<&dyn Fn(u32, u32) -> bool>),
) {
    let runner = engine
        .runner
        .as_ref()
        .expect("a selected image publisher has an open plan");
    let facts = engine.at.scene_facts();
    let coverage = engine
        .scene
        .navigation_for_guards(0, runner.kernel(), &facts)
        .map(|(_, coverage)| coverage);
    let publication = engine.dialogs.as_ref().unwrap().publication();
    project_guard(runner, publication, coverage, |guard| publish(Some(guard)));
}

impl<S: Answering> Interim<S> {
    /// Select authored Back before opening the first URL. Returns whether the plan uses it.
    pub fn select_back_guards(&mut self) -> Result<bool, String> {
        if self.runner.is_some() {
            return Err("select Back guards before opening the first URL".into());
        }
        if !back_guards_required(&self.plan) {
            return Ok(false);
        }
        if !self.scene.has_live_input_bindings() {
            return Err("missing links: live input bindings; supply the checked router input bindings for Back guards".into());
        }
        if self
            .dialogs
            .as_ref()
            .is_none_or(|carrier| !carrier.publication().back)
        {
            let mut publication = self
                .dialogs
                .take()
                .map_or_else(DialogPublication::default, |mut carrier| {
                    std::mem::take(carrier.publication_mut())
                });
            publication.back = true;
            self.select_dialog_publication(&mut publication);
            self.dialogs = Some(Box::new(SelectedDialogs::<true>(publication)));
        }
        Ok(true)
    }

    /// Select dialog actions and the plan's authored Back guards before opening.
    #[cfg(exact_native)]
    pub fn select_dialog_commands(&mut self) -> Result<bool, String> {
        self.select_back_guards()?;
        self.select_dialog_actions()
    }

    /// Select only dialog actions for a registry that selects authored Back independently.
    #[cfg(exact_native)]
    pub fn select_dialog_actions(&mut self) -> Result<bool, String> {
        if self.runner.is_some() {
            return Err("select dialog commands before opening the first URL".into());
        }
        if !dialog_commands_required(&self.plan) {
            return Ok(false);
        }
        if !self.dialog_commands_selected() {
            let generation = dialog_generation(self.scene.session())?;
            self.scene.select_generation(generation)?;
        }
        if self.dialogs.is_none() {
            let mut publication = DialogPublication::default();
            self.select_dialog_publication(&mut publication);
            self.dialogs = Some(Box::new(SelectedDialogs::<false>(publication)));
        }
        self.scene.enable_dialog_popovers();
        self.dialogs.as_mut().unwrap().publication_mut().commands = true;
        Ok(true)
    }

    fn select_dialog_publication(&self, publication: &mut DialogPublication) {
        let owner = self.publication_owner();
        if !matches!(owner, Publisher::Image(_)) {
            publication.core.publisher = owner;
        }
        #[cfg(exact_native)]
        {
            publication.navigation = self.plan.router.is_some();
        }
    }

    pub(super) fn walk_with_back_guard(
        &self,
        runner: &Runner<S>,
        facts: &Facts,
    ) -> Result<Tables, String> {
        let coverage = self
            .scene
            .navigation_for_guards(0, runner.kernel(), facts)
            .map(|(_, coverage)| coverage);
        let publication = self.dialogs.as_ref().unwrap().publication();
        project_guard(runner, publication, coverage, |guard| {
            self.scene.walk(
                runner.kernel(),
                &Facts {
                    back_guard: Some(guard),
                    ..*facts
                },
            )
        })
    }

    #[inline(always)]
    pub(super) fn read_published_visit(&self, binding: Option<(u32, u32)>) -> ShownVisit {
        let read = self
            .dialogs
            .as_ref()
            .and_then(|carrier| carrier.hooks().published_guard);
        let guard = binding
            .zip(read)
            .and_then(|((node, outlet), read)| read(self, node, outlet));
        ShownVisit {
            id: self.at.top,
            guard,
        }
    }

    pub(super) fn read_guard_for_visit(&self, node: u32, outlet: u32) -> Option<Guard> {
        let runner = self.runner.as_ref()?;
        let publication = self.dialogs.as_ref()?.publication();
        let (_, coverage) = self.scene.navigation_for_guards(
            self.at.top,
            runner.kernel(),
            &self.at.scene_facts(),
        )?;
        enabled_back_guard(runner, node, outlet, publication, &coverage)
    }
}

pub(super) fn enabled_back_guard<S: Answering>(
    runner: &Runner<S>,
    entry: u32,
    outlet: u32,
    _publication: &DialogPublication,
    (entry_roots, covered): &NavigationCoverage,
) -> Option<Guard> {
    let kernel = runner.kernel();
    let outlet = kernel.node(outlet)?;
    let name = outlet
        .props
        .str(PropId::NavigationBack)
        .filter(|name| !name.is_empty())?;
    let candidates = kernel.find_by_id(name);
    #[cfg(debug_assertions)]
    let work = &_publication.delivery_work;
    #[cfg(debug_assertions)]
    work.update(|mut counts| {
        counts[4] += candidates.len();
        if _publication.seed_walk {
            counts[4] += kernel.arena().iter_live().count();
        }
        counts
    });
    // Coverage follows the realized entry roots across nested outlets.
    let mut ancestor = kernel.node(entry)?.parent;
    while let Some(id) = ancestor {
        #[cfg(debug_assertions)]
        work.update(|mut counts| {
            counts[5] += 1;
            counts
        });
        let covered = covered.contains(&id);
        #[cfg(debug_assertions)]
        let covered = covered && _publication.seed_ancestor != Some("covered ancestor");
        if covered {
            return None;
        }
        let node = kernel.node(id)?;
        #[cfg(debug_assertions)]
        if _publication.seed_ancestor == Some("numeric ancestor")
            && id != outlet.id
            && node
                .props
                .str(PropId::NavigationKey)
                .is_some_and(|key| key.parse::<u64>().is_ok())
        {
            return None;
        }
        ancestor = node.parent;
    }
    let authored = kernel.has_prop(PropId::Inert);
    #[cfg(debug_assertions)]
    let authored = authored && _publication.seed_ancestor != Some("inert guard");
    candidates
        .into_iter()
        .filter_map(|key| kernel.node_by_key(key))
        .filter(|node| {
            node.props.bool(PropId::Disabled) != Some(true)
                && runner
                    .handlers_of(node.id)
                    .contains(&exact_plan::EventKind::Press)
        })
        .filter_map(|node| {
            if authored {
                #[cfg(debug_assertions)]
                let reads = Cell::new([0; 3]);
                let facts = Facts {
                    #[cfg(debug_assertions)]
                    work: Some(&reads),
                    ..Facts::default()
                };
                let admitted =
                    exact_scene::live_guard_target(kernel, node.key, &facts, entry_roots, covered);
                #[cfg(debug_assertions)]
                work.update(|mut counts| {
                    counts[5] += reads.get()[0];
                    counts
                });
                if !admitted {
                    return None;
                }
            }
            let scope =
                std::iter::successors(Some(node.id), |&id| kernel.node(id)?.parent).find(|&id| {
                    #[cfg(debug_assertions)]
                    work.update(|mut counts| {
                        counts[5] += 1;
                        counts
                    });
                    id == entry || id == outlet.id || entry_roots.contains(&id)
                });
            match scope {
                Some(id) if id == entry => Some((false, node)),
                Some(id) if id == outlet.id => Some((true, node)),
                None => Some((true, node)),
                _ => None,
            }
        })
        .min_by_key(|(shared, node)| (*shared, node.id))
        .map(|(_, node)| (entry, node.id, node.key))
}
