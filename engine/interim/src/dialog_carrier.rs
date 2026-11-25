//! Selection of the dialog command hooks.
use super::*;

pub(super) struct SelectedDialogs(pub(super) DialogPublication);

impl<S: Answering> DialogCarrier<S> for SelectedDialogs {
    fn hooks(&self) -> &DialogHooks<S> {
        if self.0.back {
            const { &command_hooks::<S, true>() }
        } else {
            const { &command_hooks::<S, false>() }
        }
    }

    fn publication(&self) -> &DialogPublication {
        &self.0
    }

    fn publication_mut(&mut self) -> &mut DialogPublication {
        &mut self.0
    }

    fn command_guarded_next(&self) -> Option<GuardedNext<S>> {
        self.0.back.then_some(guards::next_with_back_guard)
    }
}

const fn command_hooks<S: Answering, const BACK: bool>() -> DialogHooks<S> {
    DialogHooks {
        #[cfg(exact_native)]
        enable: Runner::enable_dialog_commands,
        publish: Interim::publish_dialog_commands,
        back_projection: if BACK {
            Some(guards::project_back_guard)
        } else {
            None
        },
        back: if BACK {
            Some(Interim::dispatch_dialog_back)
        } else {
            None
        },
        image_guard: if BACK {
            Some(guards::project_image_guard)
        } else {
            None
        },
        published_guard: if BACK {
            Some(Interim::read_guard_for_visit)
        } else {
            None
        },
        #[cfg(exact_native)]
        popover_reader: exact_scene::read_dialog_popover,
        #[cfg(exact_native)]
        prepare: DialogPublication::prepare,
        #[cfg(exact_native)]
        register: Interim::register_dialog_publication,
        reconcile: Interim::reconcile_companion_dialogs,
        #[cfg(exact_native)]
        observe: Interim::observe_dialog_event,
        #[cfg(exact_native)]
        image_navigation: Interim::observe_presented_navigation,
        #[cfg(exact_native)]
        attempt_navigation: Interim::attempt_navigation,
        #[cfg(exact_native)]
        diagnostic: Runner::take_dialog_diagnostic,
        settle: Interim::settle_selected_dialogs,
        discard: Interim::discard_replayed_dialogs,
    }
}
