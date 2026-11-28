//! The facts a development host holds over the app's own (LLP 1122 T7): in a copy the design tool pins, the app's
//! `setScheme`, `setMode` on a pinned axis and `setRootFontSize` are kept,
//! not applied, until the pin is handed back; then the app's latest choice
//! of each takes effect. What the app last asked of each is kept whether
//! held or not, so a copy pinned after its launch knows it too.
use super::{Command, Runner, RunnerError};
use exact_kernel::CommitReceipt;
use exact_plan::Value;
use std::collections::BTreeMap;

/// What is held: the scheme, each pinned axis (at the pin's value), the root
/// font size; and what the app last asked of each.
#[derive(Default)]
pub(crate) struct Held {
    scheme: bool,
    modes: BTreeMap<String, String>,
    root: bool,
    asked: Asked,
}

/// The app's last `setScheme`, `setMode` on each axis, and `setRootFontSize`,
/// each as it wrote it (`"system"`, `"medium"`, `24`, `"125%"`).
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Asked {
    /// The last `setScheme`'s argument.
    pub scheme: Option<Value>,
    /// The last `setMode` value of each axis.
    pub modes: BTreeMap<String, String>,
    /// The last `setRootFontSize`'s argument.
    pub root: Option<Value>,
}

/// Appearance values written by this action. The outer option tracks writes,
/// including a scheme command that clears its argument.
#[derive(Default)]
pub(super) struct AskedAppearance {
    scheme: Option<Option<Value>>,
    root: Option<Option<Value>>,
}

impl AskedAppearance {
    pub(super) fn changed(&self) -> bool {
        self.scheme.is_some() || self.root.is_some()
    }
}

/// A hold: the scheme, the pinned axes at their values, the root size.
pub type Hold<'a> = (bool, &'a [(&'a str, &'a str)], bool);

impl<D: super::DataSource> Runner<D> {
    /// Holds the scheme, the axes `modes` names and the root font size as
    /// the host has them now, over the app's own; `None` holds none. A fact
    /// held before and not now (all of them, handed back) takes the app's
    /// latest choice of it, and taking over the root size sets the app's
    /// own aside: what moves, in one commit, rolled back whole if it is
    /// refused. An axis or value the design lacks is refused, changing
    /// nothing.
    pub fn hold_facts(
        &mut self,
        hold: Option<Hold<'_>>,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let (scheme, modes, root) = hold.unwrap_or((false, &[], false));
        if !modes.is_empty() {
            self.check_modes(modes)?;
        }
        let before = (
            self.held.scheme,
            std::mem::replace(
                &mut self.held.modes,
                modes
                    .iter()
                    .map(|(a, v)| ((*a).to_owned(), (*v).to_owned()))
                    .collect(),
            ),
            self.held.root,
        );
        self.held.scheme = scheme;
        self.held.root = root;
        let (window, root_font, size, commands) = (
            self.ids.theme.window,
            self.root_font,
            self.kernel.root_font_size(),
            self.commands.len(),
        );
        let asked = self.held.asked.clone();
        let mut moved = false;
        // Each axis held before and not now, at the app's choice while it was.
        let pins: Vec<(&str, &str)> = before
            .1
            .keys()
            .filter(|a| !self.held.modes.contains_key(*a))
            .filter_map(|a| {
                asked
                    .modes
                    .get_key_value(a)
                    .map(|(a, v)| (a.as_str(), v.as_str()))
            })
            .collect();
        if let Some(tuple) = self.window_with(&pins).filter(|_| !pins.is_empty()) {
            moved |= self.set_window(tuple);
        }
        // The scheme and root size released, as the app last asked: its own command again, for the host that mirrors it.
        if let (true, Some(s)) = (before.0 && !scheme, asked.scheme) {
            self.commands.push(Command {
                name: "setScheme".into(),
                args: vec![s],
                source: None,
            });
            moved = true;
        }
        if let (true, Some(r)) = (before.2 && !root, asked.root) {
            if self.app_root_font_size(std::slice::from_ref(&r)) {
                self.commands.push(Command {
                    name: "setRootFontSize".into(),
                    args: vec![r],
                    source: None,
                });
                moved = true;
            }
        }
        // Taken over, the app's own size gives way to the host's (the pinned one) in this commit.
        if root && !before.2 {
            moved |= self.drop_app_root();
        }
        if !moved {
            return Ok(None);
        }
        match self.commit_again(Vec::new(), "held facts") {
            Ok(receipt) => Ok(Some(receipt)),
            Err(e) => {
                // Refused: what was held, the window, the root size and the commands, as they were.
                (self.held.scheme, self.held.modes, self.held.root) = before;
                self.ids.theme.window = window;
                self.ids.theme.moved = true;
                self.root_font = root_font;
                let _ = self.kernel.set_root_font_size(size);
                self.commands.truncate(commands);
                Err(e)
            }
        }
    }

    /// What the app last asked of the facts a host may hold.
    pub fn asked(&self) -> &Asked {
        &self.held.asked
    }

    /// Applying and undoing a change swap the same two values.
    #[inline(never)]
    pub(super) fn swap_appearance(&mut self, appearance: &mut AskedAppearance) {
        if let Some(scheme) = &mut appearance.scheme {
            std::mem::swap(&mut self.held.asked.scheme, scheme);
        }
        if let Some(root) = &mut appearance.root {
            std::mem::swap(&mut self.held.asked.root, root);
        }
    }

    pub(super) fn mode_is_held(&self, axis: &str) -> bool {
        self.held.modes.contains_key(axis)
    }

    #[inline(never)]
    pub(super) fn keep_asked_modes(&mut self, modes: Vec<(String, String)>) {
        for (axis, value) in modes {
            self.held.asked.modes.insert(axis, value);
        }
    }

    /// Whether the page draws dark where no subtree says otherwise: the
    /// scheme the app chose (`setScheme`), unless the host holds its own,
    /// else the window's.
    pub(super) fn page_dark(&self) -> bool {
        match self.held.asked.scheme.as_ref().and_then(|s| s.as_str()) {
            Some(s @ ("dark" | "light")) if !self.held.scheme => s == "dark",
            _ => self.viewport.preferences.dark,
        }
    }

    /// The commit's `setScheme`s and `setRootFontSize`s from `from` on,
    /// each kept as asked; one the host holds taken out, not applied.
    #[inline(never)]
    pub(super) fn take_held(&mut self, from: usize, appearance: &mut AskedAppearance) {
        let mut i = from;
        while i < self.commands.len() {
            let command = &self.commands[i];
            let held = match command.name.as_str() {
                "setScheme" => {
                    appearance.scheme = Some(command.args.first().cloned());
                    self.held.scheme
                }
                // An invalid size leaves the last choice in force.
                "setRootFontSize" => {
                    if let Some(size) = command
                        .args
                        .first()
                        .filter(|v| self.root_font_size_valid(v))
                    {
                        appearance.root = Some(Some(size.clone()));
                    }
                    self.held.root
                }
                _ => false,
            };
            if held {
                self.commands.remove(i);
            } else {
                i += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn appearance_rollback_records_scale_with_writes() {
        // Three commands overwrite three facts. The size of the retained
        // modes map does not change the number of values saved or restored.
        fn count(retained: usize, copy_retained: bool) -> Result<(), usize> {
            let plan =
                contract::compile("component App\n  view\n    text \"Appearance\"\n").unwrap();
            let mut plan = exact_plan::builder::PlanBuilder::from_plan(plan);
            plan.axis("dark-style", &["black", "dim"]);
            let mut runner = Runner::boot(
                plan.finish().unwrap(),
                (),
                exact_kernel::Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            runner.held.asked.modes = (1..retained)
                .map(|axis| (format!("axis{axis}"), "before".into()))
                .collect();
            runner
                .held
                .asked
                .modes
                .insert("dark-style".into(), "black".into());
            let before = runner.held.asked.clone();
            runner.commands.extend([
                Command {
                    name: "setMode".into(),
                    args: vec![Value::str("dark-style"), Value::str("dim")],
                    source: None,
                },
                Command {
                    name: "setScheme".into(),
                    args: vec![Value::str("dark")],
                    source: None,
                },
                Command {
                    name: "setRootFontSize".into(),
                    args: vec![Value::Number(24.)],
                    source: None,
                },
            ]);

            let start = Instant::now();
            let mut modes = runner.take_set_modes(0);
            let mut appearance = AskedAppearance::default();
            runner.take_held(0, &mut appearance);
            if copy_retained {
                modes.extend(
                    before
                        .modes
                        .iter()
                        .map(|(axis, value)| (axis.clone(), value.clone())),
                );
            }
            let records = usize::from(appearance.scheme.is_some())
                + usize::from(appearance.root.is_some())
                + modes.len();
            if records != 3 {
                eprintln!(
                    "retained={retained} rejected={records} elapsed={:?}",
                    start.elapsed()
                );
                return Err(records);
            }
            runner.swap_appearance(&mut appearance);
            assert_eq!(runner.asked().scheme, Some(Value::str("dark")));
            assert_eq!(runner.asked().root, Some(Value::Number(24.)));
            runner.swap_appearance(&mut appearance);
            assert_eq!(runner.asked(), &before);
            runner.keep_asked_modes(modes);
            assert_eq!(runner.asked().modes["dark-style"], "dim");
            eprintln!(
                "retained={retained} records={records} elapsed={:?}",
                start.elapsed()
            );
            Ok(())
        }

        for retained in [8, 64] {
            assert_eq!(count(retained, false), Ok(()));
            assert_eq!(count(retained, true), Err(3 + retained));
        }
    }
}
