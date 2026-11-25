use super::super::{Command, DataSource, Runner, RunnerError};
use exact_kernel::invocation::Action;
use exact_kernel::{Kernel, NodeKey, Op, ViewId};
use std::collections::VecDeque;

trait Carrier {
    fn state(&self) -> &Commands;
    fn state_mut(&mut self) -> &mut Commands;
    fn prepare(&mut self, stated: &mut Vec<Command>);
    fn check(&mut self, kernel: &Kernel, ops: &[Op], revealed: bool) -> Result<(), RunnerError>;
    fn finish(&mut self, kernel: &Kernel, accepted: bool);
}

impl Carrier for Commands {
    fn state(&self) -> &Commands {
        self
    }

    fn state_mut(&mut self) -> &mut Commands {
        self
    }

    fn prepare(&mut self, stated: &mut Vec<Command>) {
        prepare(self, stated);
    }

    fn check(&mut self, kernel: &Kernel, ops: &[Op], revealed: bool) -> Result<(), RunnerError> {
        check(self, kernel, ops, revealed)
    }

    fn finish(&mut self, kernel: &Kernel, accepted: bool) {
        finish(self, kernel, accepted);
    }
}

#[derive(Default)]
pub(in crate::runner) struct Selection {
    carrier: Option<Box<dyn Carrier>>,
    #[cfg(debug_assertions)]
    calls: [usize; 3],
}

struct Commands {
    // A nested update restores the outer action's precommit state.
    prepared: Vec<Prepared>,
    ready: VecDeque<(ViewId, NodeKey, Action)>,
    released: usize,
    diagnostic: Option<String>,
    #[cfg(debug_assertions)]
    work: [usize; 3],
    #[cfg(debug_assertions)]
    seed_walk: bool,
}

#[derive(Default)]
struct Prepared {
    requested: Vec<(Command, Action)>,
    resolved: Vec<(Option<ViewId>, usize)>,
    revealed: bool,
    #[cfg(debug_assertions)]
    work: [usize; 3],
}

impl<D: DataSource> Runner<D> {
    /// Install the native action carrier for a plan that calls it.
    pub fn enable_dialog_commands(&mut self) {
        self.extensions.dialogs.carrier.get_or_insert_with(|| {
            Box::new(Commands {
                prepared: Vec::new(),
                ready: VecDeque::new(),
                released: 0,
                diagnostic: None,
                #[cfg(debug_assertions)]
                work: [0; 3],
                #[cfg(debug_assertions)]
                seed_walk: false,
            })
        });
    }

    /// The accepted command queue and the position of its first command.
    pub fn dialog_commands(&self) -> (usize, Option<&VecDeque<(ViewId, NodeKey, Action)>>) {
        self.extensions
            .dialogs
            .carrier
            .as_ref()
            .map_or((0, None), |carrier| {
                let state = carrier.state();
                (state.released, Some(&state.ready))
            })
    }

    /// Release the commands through the end of the publisher's captured queue.
    pub fn release_dialog_commands_before(&mut self, end: usize) {
        if let Some(dialogs) = self.extensions.dialogs.carrier.as_mut() {
            let state = dialogs.state_mut();
            let count = end.saturating_sub(state.released).min(state.ready.len());
            state.ready.drain(..count);
            state.released += count;
        }
    }

    /// Release all queued commands during replay retirement.
    pub fn release_dialog_commands(&mut self) {
        self.release_dialog_commands_before(usize::MAX);
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed_dialog_walk(&mut self, seed: bool) {
        self.extensions
            .dialogs
            .carrier
            .as_mut()
            .unwrap()
            .state_mut()
            .seed_walk = seed;
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn take_dialog_work(&mut self) -> [usize; 3] {
        self.extensions
            .dialogs
            .carrier
            .as_mut()
            .map_or([0; 3], |carrier| {
                std::mem::take(&mut carrier.state_mut().work)
            })
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn take_dialog_calls(&mut self) -> [usize; 3] {
        std::mem::take(&mut self.extensions.dialogs.calls)
    }

    #[doc(hidden)]
    pub fn take_dialog_diagnostic(&mut self) -> Option<String> {
        self.extensions
            .dialogs
            .carrier
            .as_mut()?
            .state_mut()
            .diagnostic
            .take()
    }

    #[inline(always)]
    pub(in crate::runner) fn prepare_dialog_commands(
        &mut self,
        mut stated: Vec<Command>,
    ) -> (Vec<Command>, bool) {
        let selected = &mut self.extensions.dialogs;
        let Some(carrier) = selected.carrier.as_mut() else {
            return (stated, false);
        };
        #[cfg(debug_assertions)]
        {
            selected.calls[0] += 1;
        }
        carrier.prepare(&mut stated);
        (stated, true)
    }

    #[inline(always)]
    pub(in crate::runner) fn check_dialog_commands(
        &mut self,
        ops: &[Op],
        revealed: bool,
    ) -> Result<(), RunnerError> {
        let selected = &mut self.extensions.dialogs;
        if let Some(carrier) = selected.carrier.as_mut() {
            #[cfg(debug_assertions)]
            {
                selected.calls[1] += 1;
            }
            carrier.check(&self.kernel, ops, revealed)?;
        }
        Ok(())
    }

    #[inline(always)]
    pub(in crate::runner) fn finish_dialog_commands(&mut self, prepared: bool, accepted: bool) {
        if prepared {
            let selected = &mut self.extensions.dialogs;
            let carrier = selected.carrier.as_mut().expect("selected at action entry");
            #[cfg(debug_assertions)]
            {
                selected.calls[2] += 1;
            }
            carrier.finish(&self.kernel, accepted);
        }
    }
}

fn prepare(dialogs: &mut Commands, stated: &mut Vec<Command>) {
    let mut prepared = Prepared::default();
    prepared.requested.extend(
        stated
            .extract_if(.., |command| action(command).is_some())
            .map(|command| {
                let action = action(&command).expect("selected dialog action");
                (command, action)
            }),
    );
    dialogs.prepared.push(prepared);
}

fn check(
    dialogs: &mut Commands,
    kernel: &Kernel,
    ops: &[Op],
    revealed: bool,
) -> Result<(), RunnerError> {
    let Some(prepared) = dialogs
        .prepared
        .last_mut()
        .filter(|turn| !turn.requested.is_empty())
    else {
        return Ok(());
    };
    #[cfg(debug_assertions)]
    if dialogs.seed_walk {
        let mut retained = kernel.roots();
        while let Some(id) = retained.pop() {
            prepared.work[1] += 1;
            retained.extend(kernel.node(id).unwrap().children());
        }
    }
    prepared.revealed = revealed;
    resolve(kernel, ops, prepared)
}

fn finish(dialogs: &mut Commands, kernel: &Kernel, accepted: bool) {
    let mut prepared = dialogs.prepared.pop().expect("prepared at action entry");
    if accepted {
        if prepared.revealed && !prepared.resolved.is_empty() {
            // The reveal's continuation has already committed. Resolve only
            // commands validated before it and diagnose a missing show.
            let names: Vec<_> = prepared
                .resolved
                .iter()
                .map(|&(_, i)| name(&prepared.requested[i].0))
                .collect();
            let targets = kernel
                .dialog_targets(
                    &[],
                    &names,
                    #[cfg(debug_assertions)]
                    &mut prepared.work,
                )
                .expect("an empty batch validates the committed document");
            for ((view, _), target) in prepared.resolved.iter_mut().zip(targets) {
                *view = target;
            }
        }
        for (view, index) in prepared.resolved {
            let (command, action) = &prepared.requested[index];
            if let Some(target) = view.and_then(|id| kernel.node(id)) {
                dialogs.ready.push_back((target.id, target.key, *action));
            } else if *action == Action::ShowModal {
                let diagnostic = format!(
                    "showModal \"{}\" dropped: its dialog is absent after the turn",
                    name(command)
                );
                if let Some(message) = &mut dialogs.diagnostic {
                    message.push('\n');
                    message.push_str(&diagnostic);
                } else {
                    dialogs.diagnostic = Some(diagnostic);
                }
            }
        }
    }
    #[cfg(debug_assertions)]
    for (total, count) in dialogs.work.iter_mut().zip(prepared.work) {
        *total += count;
    }
}

fn action(command: &Command) -> Option<Action> {
    match command.name.as_str() {
        "showModal" => Some(Action::ShowModal),
        "close" if !command.args.is_empty() => Some(Action::Close),
        _ => None,
    }
}

fn name(command: &Command) -> &str {
    command
        .args
        .first()
        .and_then(|value| value.as_str())
        .unwrap_or("")
}

fn resolve(kernel: &Kernel, ops: &[Op], prepared: &mut Prepared) -> Result<(), RunnerError> {
    let names: Vec<_> = prepared
        .requested
        .iter()
        .map(|(command, _)| name(command))
        .collect();
    let targets = kernel
        .dialog_targets(
            ops,
            &names,
            #[cfg(debug_assertions)]
            &mut prepared.work,
        )
        .map_err(exact_kernel::KernelError::from)?;
    for (index, (id, target)) in names.into_iter().zip(targets).enumerate() {
        let (_, action) = &prepared.requested[index];
        match (action, target) {
            (_, Some(node)) => prepared.resolved.push((Some(node), index)),
            (Action::ShowModal, None) => {
                return Err(RunnerError::DialogCommand(format!(
                    "showModal \"{id}\" refused: no dialog or alertdialog popover has that id"
                )));
            }
            _ => {}
        }
    }
    Ok(())
}
