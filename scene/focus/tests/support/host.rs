use exact_scene_focus::{find, Address, Arrow, Direction, Key, Position, Query, Snapshot, Target};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Accept,
    Refuse,
    Abort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Resign(Address),
    Rebind(Address),
    Realize(Address),
    Accessibility(Address),
    EditorCommit,
    Observed(Observation),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Observation {
    pub keyboard: Option<(Option<Address>, Option<Address>)>,
    pub descendant: Option<(Key, Key)>,
}

#[derive(Clone, Copy, Default)]
pub enum Seed {
    #[default]
    None,
    FollowCell,
    FallbackOffscreen,
    RestartArrow,
    DropDescendant,
    FocusBeforeCommit,
    ReplayRefusedReport,
    ForgetFallback,
    IgnoreNewFocus,
    DropRemovalGap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Membership {
    Attached,
    Offscreen,
    Retired,
}

#[derive(Default)]
pub struct Window {
    pub mounts: BTreeMap<(u64, u64), u32>,
    pub attached: BTreeSet<Address>,
    pub refused: BTreeSet<Address>,
}

impl Window {
    fn membership(&self, key: Address) -> Membership {
        if self.mounts.get(&(key.0, key.1)) != Some(&key.3) {
            Membership::Retired
        } else if self.attached.contains(&key) {
            Membership::Attached
        } else {
            Membership::Offscreen
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restore {
    pub keyboard: Address,
    pub accessibility: Address,
    pub fallback: Address,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PendingRestore {
    keyboard: Option<Pending>,
    accessibility: Option<Pending>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pending {
    request: u64,
    target: Address,
    fallback: Option<Address>,
}

#[derive(Clone, Copy)]
pub enum Cursor {
    Keyboard,
    Accessibility,
}

#[derive(Clone, Copy)]
pub enum Completion {
    Attached(Address, Decision),
    Retired(Address),
}

#[derive(Clone, Copy)]
pub struct ArrowInput {
    pub key: Arrow,
    pub direction: Direction,
    pub editor_owns_key: bool,
}

fn same_item(left: Address, right: Address) -> bool {
    (left.0, left.1, left.3) == (right.0, right.1, right.3)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Host {
    pub responder: Option<Address>,
    pub focused: Option<Address>,
    pub cell: Option<Address>,
    pub accessibility: Option<Address>,
    pub marked: bool,
    pub applied_descendant: Key,
    pub descendant: Key,
    pub removed_anchor: Option<(Key, Position)>,
    pub pending: Option<Observation>,
    pub deferred_restore: Option<PendingRestore>,
    pub consumed: BTreeSet<(Address, u64)>,
    pub effects: Vec<Effect>,
}

impl Host {
    pub fn rebind(&mut self, next: Address, list: Address, decision: Decision, seed: Seed) {
        if decision != Decision::Accept || self.cell == Some(next) {
            return;
        }
        if let Some(old) = self.cell.filter(|_| self.focused == self.cell) {
            if matches!(seed, Seed::FollowCell) {
                self.focused = Some(next);
            } else {
                self.effects.push(Effect::Resign(old));
                self.land(list, Decision::Accept, Seed::None);
            }
        }
        self.cell = Some(next);
        self.effects.push(Effect::Rebind(next));
    }

    pub fn autofocus(&mut self, target: Address, serial: u64, decision: Decision) {
        if decision == Decision::Accept
            && self.cell == Some(target)
            && !self.marked
            && self.consumed.insert((target, serial))
        {
            self.land(target, decision, Seed::None);
        }
    }

    pub fn dismiss(
        &mut self,
        id: u64,
        restore: Restore,
        window: &Window,
        decision: Decision,
        seed: Seed,
    ) {
        if decision != Decision::Accept {
            return;
        }

        let resolve = |key, membership| match membership {
            Membership::Attached if window.refused.contains(&key) => (Some(restore.fallback), None),
            Membership::Attached => (Some(key), None),
            Membership::Offscreen if !matches!(seed, Seed::FallbackOffscreen) => (None, Some(key)),
            Membership::Offscreen | Membership::Retired => (Some(restore.fallback), None),
        };
        let (land, keyboard) = resolve(restore.keyboard, window.membership(restore.keyboard));
        let (announce, accessibility) =
            resolve(restore.accessibility, window.membership(restore.accessibility));
        if let Some(key) = land {
            self.land(key, decision, Seed::None);
        }
        if let Some(key) = announce {
            self.announce(key);
        }

        let pending = |target| Pending { request: id, target, fallback: Some(restore.fallback) };
        self.keep_restore(PendingRestore {
            keyboard: keyboard.map(pending),
            accessibility: accessibility.map(pending),
        });
        if let Some(key) = keyboard {
            self.effects.push(Effect::Realize(key));
        }
        if let Some(key) =
            accessibility.filter(|ax| keyboard.is_none_or(|keyboard| !same_item(keyboard, *ax)))
        {
            self.effects.push(Effect::Realize(key));
        }
    }

    pub fn realize_keyboard(&mut self, request: u64, target: Address) {
        let mut restore = self.deferred_restore.unwrap_or_default();
        restore.keyboard = Some(Pending { request, target, fallback: None });
        self.keep_restore(restore);
        self.effects.push(Effect::Realize(target));
    }

    pub fn complete(&mut self, id: u64, completion: Completion, seed: Seed) {
        let Some(mut restore) = self.deferred_restore else { return };
        let resolve = |pending: Pending| {
            if pending.request != id {
                return None;
            }
            let fallback = || (!matches!(seed, Seed::ForgetFallback)).then_some(pending.fallback);
            match completion {
                Completion::Attached(attached, Decision::Accept) if attached == pending.target => {
                    Some(Some(attached))
                }
                Completion::Attached(attached, Decision::Refuse) if attached == pending.target => {
                    fallback()
                }
                Completion::Retired(retired) if same_item(retired, pending.target) => fallback(),
                _ => None,
            }
        };
        if let Some(key) = restore.keyboard.and_then(resolve) {
            restore.keyboard = None;
            if let Some(key) = key {
                self.land(key, Decision::Accept, Seed::None);
            }
        }
        if let Some(key) = restore.accessibility.and_then(resolve) {
            restore.accessibility = None;
            if let Some(key) = key {
                self.announce(key);
            }
        }
        self.keep_restore(restore);
    }

    pub fn observe(
        &mut self,
        interaction: u64,
        cursor: Cursor,
        target: Option<Address>,
        decision: Decision,
        seed: Seed,
    ) {
        if decision != Decision::Accept {
            return;
        }
        if let Some(mut restore) = self.deferred_restore {
            let pending = match cursor {
                Cursor::Keyboard => &mut restore.keyboard,
                Cursor::Accessibility => &mut restore.accessibility,
            };
            if pending.is_some_and(|pending| interaction > pending.request)
                && !matches!(seed, Seed::IgnoreNewFocus)
            {
                *pending = None;
                self.keep_restore(restore);
            }
        }
        match (cursor, target) {
            (Cursor::Keyboard, Some(key)) => self.land(key, decision, Seed::None),
            (Cursor::Keyboard, None) => self.keyboard_change(None, Seed::None),
            (Cursor::Accessibility, Some(key)) => self.announce(key),
            (Cursor::Accessibility, None) => self.accessibility = None,
        }
    }

    fn keep_restore(&mut self, restore: PendingRestore) {
        self.deferred_restore =
            (restore.keyboard.is_some() || restore.accessibility.is_some()).then_some(restore);
    }

    pub fn remove(
        &mut self,
        key: Key,
        target: Address,
        position: Position,
        decision: Decision,
        seed: Seed,
    ) {
        if decision != Decision::Accept || self.responder != Some(target) {
            return;
        }
        self.effects.push(Effect::Resign(target));
        self.keyboard_change(None, seed);
        if !matches!(seed, Seed::DropRemovalGap) {
            self.removed_anchor = Some((key, position));
        }
    }

    fn announce(&mut self, key: Address) {
        self.accessibility = Some(key);
        self.effects.push(Effect::Accessibility(key));
    }

    pub fn arrow(
        &mut self,
        snapshot: &impl Snapshot,
        input: ArrowInput,
        land: impl FnMut(Target) -> bool,
        seed: Seed,
    ) {
        if input.editor_owns_key {
            return;
        }
        let from = if matches!(seed, Seed::RestartArrow) {
            self.applied_descendant
        } else {
            self.descendant
        };
        let query = Query::Arrow(from, input.key, input.direction);
        if let Some(Target::Mounted(to)) = find(snapshot, query, land).unwrap() {
            self.descendant = to;
            let change = &mut self.pending.get_or_insert_default().descendant;
            let (start, _) = change.unwrap_or((from, to));
            *change = (start != to).then_some((start, to));
        }
    }

    pub fn land(&mut self, target: Address, decision: Decision, seed: Seed) {
        if decision == Decision::Accept {
            self.removed_anchor = None;
            self.keyboard_change(Some(target), seed);
        }
    }

    fn keyboard_change(&mut self, target: Option<Address>, seed: Seed) {
        if self.focused == target {
            return;
        }
        if matches!(seed, Seed::DropDescendant) {
            self.pending = None;
        }
        let change = &mut self.pending.get_or_insert_default().keyboard;
        let (old, _) = change.unwrap_or((self.focused, target));
        *change = (old != target).then_some((old, target));
        self.focused = target;
        self.responder = target;
        if self.marked {
            if matches!(seed, Seed::FocusBeforeCommit) {
                self.settle();
            }
            self.marked = false;
            self.effects.push(Effect::EditorCommit);
        }
    }

    pub fn settle(&mut self) {
        if let Some(observation) = self.pending.take().filter(|observation| {
            observation.keyboard.is_some() || observation.descendant.is_some()
        }) {
            self.effects.push(Effect::Observed(observation));
        }
    }

    pub fn report(&mut self, shown: u64, held: u64, decision: Decision, seed: Seed) {
        if shown == held && decision == Decision::Accept {
            self.settle();
            return;
        }
        let refused = self.pending.take();
        if matches!(seed, Seed::ReplayRefusedReport) {
            if let Some((old, _)) = refused.and_then(|observation| observation.keyboard) {
                self.focused = old;
                self.responder = old;
            }
        }
    }
}
