//! The native carrier installs only the readers selected by its plan.
use super::*;
use exact_kernel::{NodeRef, NodeType, PropId};
use exact_plan::{BindingKind, EventKind};
use exact_scene::{flag, NativeEvent, Target};

type FieldPolicy<S> = fn(&Runner<S>, &NodeRef<'_>) -> u32;
type Key<S> = fn(&mut Interim<S>, Target, String) -> Verdict;
type Hover<S> = fn(&mut Interim<S>, Target, bool) -> Verdict;
type Dispatch<S> = fn(&mut Interim<S>, Event) -> Verdict;
type Admit<S> = fn(&mut Interim<S>, Target) -> Result<(), Verdict>;
type Text<S> = fn(&mut Interim<S>, Event, u32, String) -> Verdict;
type HoverPolicy<S> = fn(&Runner<S>, u32) -> bool;
pub type KeyBound = fn(NativeEvent, usize) -> Result<(), &'static str>;

macro_rules! checked {
    ($engine:expr, $comparison:ident, $passes:expr) => {{
        let passes = $passes;
        #[cfg(test)]
        let passes = passes || $engine.native_seed() == crate::native_tests::Seed::$comparison;
        passes
    }};
}

pub(super) struct InputSlots<S: Answering> {
    field: Option<FieldPolicy<S>>,
    text: Option<Text<S>>,
    key: Option<Key<S>>,
    key_bound: Option<KeyBound>,
    hover: Option<Hover<S>>,
    hover_policy: Option<HoverPolicy<S>>,
    dispatch: Option<Dispatch<S>>,
    admit: Option<Admit<S>>,
}

impl<S: Answering> Default for InputSlots<S> {
    fn default() -> Self {
        Self {
            field: None,
            text: None,
            key: None,
            key_bound: None,
            hover: None,
            hover_policy: None,
            dispatch: None,
            admit: None,
        }
    }
}

impl<S: Answering> InputSlots<S> {
    pub(super) fn flags<'a>(
        &self,
        runner: &'a Runner<S>,
    ) -> Option<impl Fn(&NodeRef<'_>, u32) -> u32 + use<'a, S>> {
        let (field, hover) = (self.field, self.hover_policy);
        if field.is_none() && hover.is_none() {
            return None;
        }
        Some(move |node: &NodeRef<'_>, flags: u32| {
            let field = if flags & flag::EDITABLE != 0 {
                field.map_or(0, |policy| policy(runner, node))
            } else {
                0
            };
            let hover = if hover.is_some_and(|policy| policy(runner, node.id)) {
                flag::NATIVEHOVER
            } else {
                0
            };
            field | hover
        })
    }
}

impl<S: Answering> Interim<S> {
    pub fn install_field_policy(&mut self) {
        self.input_slots.field = Some(field_policy);
        self.input_slots.text = Some(Self::run_selected_text);
    }

    pub(super) fn selected_text(&self) -> Option<Text<S>> {
        self.input_slots.text
    }

    fn run_selected_text(&mut self, mut cause: Event, node: u32, text: String) -> Verdict {
        let change_only = self.runner.as_ref().is_some_and(|runner| {
            let handlers = runner.handlers_of(node);
            handlers.contains(&EventKind::Change) && !handlers.contains(&EventKind::Input)
        });
        let value = ControlValue::Text(text);
        let raw = if change_only {
            Raw::Change(value)
        } else {
            Raw::Input(value)
        };
        let deliver = |engine: &mut Self| {
            let Some(runner) = engine.runner.as_mut() else {
                return Verdict::Ended;
            };
            committed(&mut engine.at.refusal, runner.dispatch(node, raw))
        };
        if self.secure_field(node) {
            let recorded = match &mut cause {
                Event::Shown { input, .. } => input.as_mut(),
                event => event,
            };
            if let Event::Text { text, .. } = recorded {
                text.clear();
            }
            self.private_turn(Cause::Event(cause), deliver)
        } else {
            self.turn(Cause::Event(cause), deliver)
        }
    }

    fn secure_field(&self, node: u32) -> bool {
        self.runner
            .as_ref()
            .and_then(|runner| runner.kernel().node(node))
            .is_some_and(|node| {
                node.node_type == NodeType::TextInput
                    && node
                        .props
                        .str(PropId::Type)
                        .is_some_and(|kind| kind.eq_ignore_ascii_case("password"))
            })
    }

    pub fn install_key_receiver(&mut self) {
        let readers = self.readers();
        readers.key = Some(Self::key);
        readers.key_bound = Some(check_key_bytes);
    }

    #[doc(hidden)]
    pub fn key_payload_bound(&self) -> Option<KeyBound> {
        self.input_slots.key_bound
    }

    pub fn install_hover_receiver(&mut self) {
        self.readers().hover = Some(Self::hover);
        self.input_slots.hover_policy =
            Some(|runner, node| runner.handlers_of(node).contains(&EventKind::Hover));
    }

    fn readers(&mut self) -> &mut InputSlots<S> {
        let slots = &mut self.input_slots;
        slots.dispatch = Some(Self::dispatch_reader);
        slots.admit = Some(Self::check_core_reader_target);
        slots
    }

    pub(super) fn admit_reader(&mut self, target: Target) -> Result<(), Verdict> {
        let admit = self.input_slots.admit.ok_or(Verdict::AppRefused)?;
        admit(self, target)
    }

    #[doc(hidden)]
    pub fn native_reader_selected(&self, kind: NativeEvent) -> bool {
        self.input_slots.dispatch.is_some() && reader(kind)
    }

    pub(super) fn run_reader(&mut self, event: Event) -> Verdict {
        match self.input_slots.dispatch {
            Some(dispatch) => dispatch(self, event),
            None => Verdict::AppRefused,
        }
    }

    #[doc(hidden)]
    pub fn native_input_flags(&self) -> Option<impl Fn(&NodeRef<'_>, u32) -> u32 + '_> {
        self.input_slots.flags(self.runner.as_ref()?)
    }

    #[inline(never)]
    fn dispatch_reader(&mut self, event: Event) -> Verdict {
        let Event::Native {
            target,
            kind,
            request,
            value,
        } = event
        else {
            unreachable!("only native readers select a slot");
        };
        let cause = |value| {
            Cause::Event(Event::Native {
                target,
                kind,
                request,
                value,
            })
        };
        match kind {
            NativeEvent::Key => {
                let Some(receive) = self.input_slots.key else {
                    return Verdict::AppRefused;
                };
                if !self.live_reader(target, EventKind::Key) {
                    return Verdict::Dropped;
                }
                let recorded = String::new();
                #[cfg(test)]
                let recorded = if self.native_seed() == crate::native_tests::Seed::KeyRecord {
                    value.clone()
                } else {
                    recorded
                };
                let deliver = |me: &mut Self| receive(me, target, value);
                if self.secure_field(target.node) {
                    self.private_turn(cause(recorded), deliver)
                } else {
                    self.turn(cause(recorded), deliver)
                }
            }
            NativeEvent::HoverEnter | NativeEvent::HoverLeave => {
                let Some(receive) = self.input_slots.hover else {
                    return Verdict::AppRefused;
                };
                if !self.live_reader(target, EventKind::Hover) {
                    return Verdict::Dropped;
                }
                let entered = kind == NativeEvent::HoverEnter;
                self.turn(cause(value), |me| receive(me, target, entered))
            }
            _ => unreachable!("only a key or hover selects a reader"),
        }
    }

    // The snapshot applies the publisher's coverage. The live ancestry catches
    // retirement, rebinding, and gates changed by earlier queued input.
    fn live_reader(&self, target: Target, kind: EventKind) -> bool {
        let Some(runner) = &self.runner else {
            return false;
        };
        let kernel = runner.kernel();
        let Some(mut node) = kernel.node(target.node) else {
            return checked!(self, ReaderLive, false);
        };
        if !checked!(
            self,
            ReaderGeneration,
            node.key.generation == target.generation
        ) || !checked!(
            self,
            ReaderDisabled,
            node.props.bool(PropId::Disabled) != Some(true)
        ) || (kind == EventKind::Key && node.node_type != NodeType::TextInput)
            || !checked!(
                self,
                ReaderHandler,
                runner.handlers_of(target.node).contains(&kind)
            )
        {
            return false;
        }
        loop {
            if !checked!(
                self,
                ReaderInert,
                node.props.bool(PropId::Inert) != Some(true)
            ) || !checked!(
                self,
                ReaderCovered,
                kernel.arena().cover(node.key.index) != Some(exact_kernel::HostCover::Whole)
            ) {
                return false;
            }
            if node.is_root {
                return true;
            }
            let Some(parent) = node.parent.and_then(|parent| kernel.node(parent)) else {
                return false;
            };
            node = parent;
        }
    }

    fn key(&mut self, target: Target, value: String) -> Verdict {
        let Some(key) =
            exact_runner::KeyboardEvent::parse(&value).filter(|key| !key.key.is_empty())
        else {
            self.at.refusal = Some("key input needs a key name and a valid keyboard record".into());
            return Verdict::AppRefused;
        };
        self.reader_event(target.node, Raw::Key(key))
    }

    fn hover(&mut self, target: Target, entered: bool) -> Verdict {
        self.reader_event(target.node, Raw::Hover(entered))
    }

    fn reader_event(&mut self, node: u32, event: Raw) -> Verdict {
        let runner = self.runner.as_mut().expect("reader target is live");
        committed(&mut self.at.refusal, runner.dispatch(node, event))
    }
}

pub(super) fn reader(kind: NativeEvent) -> bool {
    matches!(
        kind,
        NativeEvent::Key | NativeEvent::HoverEnter | NativeEvent::HoverLeave
    )
}

fn field_policy<S: Answering>(runner: &Runner<S>, node: &NodeRef<'_>) -> u32 {
    let Some((id, _)) = runner.site_of(node.id) else {
        return 0;
    };
    let plan = runner.plan();
    let site = plan.node(id);
    let value = site
        .bindings
        .iter()
        .map(|id| plan.binding(id))
        .find(|binding| {
            binding.kind == BindingKind::Prop
                && PropId::from_wire(binding.id) == Some(PropId::Value)
        });
    let value = match value {
        None => 0,
        Some(binding) if exact_runner::vm::is_literal(plan, plan.code(binding.expr)) => {
            flag::FIELDLITERAL
        }
        Some(_) => flag::FIELDCOMPUTED,
    };
    let editable = match node.props.bool(PropId::Editable) {
        None => 0,
        Some(true) => flag::FIELDEDITABLE,
        Some(false) => flag::FIELDREADONLY,
    };
    site.handlers
        .iter()
        .fold(flag::FIELDPOLICY | value | editable, |flags, id| {
            flags
                | match plan.handler(id).event {
                    EventKind::Input => flag::FIELDINPUT,
                    EventKind::Change => flag::FIELDCHANGE,
                    EventKind::Focus => flag::FIELDFOCUS,
                    EventKind::Blur => flag::FIELDBLUR,
                    EventKind::Key => flag::FIELDKEY,
                    _ => 0,
                }
        })
}

fn check_key_bytes(kind: NativeEvent, len: usize) -> Result<(), &'static str> {
    if kind == NativeEvent::Key && len > MAX_NATIVE_KEY_BYTES {
        return Err("key input exceeds 256 UTF-8 bytes; send one keyboard record");
    }
    Ok(())
}

impl<S: Answering> Interim<S> {
    fn check_core_reader_target(&mut self, target: Target) -> Result<(), Verdict> {
        #[cfg(all(test, debug_assertions))]
        if self.native_seed() == crate::native_tests::Seed::ReaderWalk {
            let observation = Observation::new(
                self.scene.session(),
                target.revision,
                1,
                target.node,
                target.generation,
                0,
                exact_scene::Observed::Navigation as u32,
                exact_scene::Phase::Cancelled as u32,
            );
            let kernel = self.runner.as_ref().ok_or(Verdict::Dropped)?.kernel();
            self.scene
                .observed(observation, &[], kernel, &self.at.scene_facts())?;
        }
        let shown = self.scene.snapshot();
        let node = shown.item(target.node).ok_or(Verdict::Dropped)?.node;
        if !checked!(
            self,
            ReaderRevision,
            target.revision != 0 && target.revision <= shown.header.revision
        ) || !checked!(self, ReaderGeneration, target.generation == node.generation)
            || !checked!(self, ReaderDisabled, node.flags & flag::DISABLED == 0)
            || !checked!(self, ReaderCovered, !shown.inert(target.node))
        {
            return Err(Verdict::Dropped);
        }
        let facts = self.at.scene_facts();
        let kernel = self.runner.as_ref().ok_or(Verdict::Dropped)?.kernel();
        if shown.reader_visits_match(kernel, facts.visits, facts.presented) {
            return Ok(());
        }
        let mut producer =
            exact_scene::Producer::new(self.scene.session(), 1).map_err(|_| Verdict::Dropped)?;
        let tables = exact_scene::walk(kernel, &facts).map_err(|_| Verdict::Dropped)?;
        let revision = producer
            .next(tables)
            .map_err(|_| Verdict::Dropped)?
            .ok_or(Verdict::Dropped)?;
        let mut current = exact_scene::Snapshot::default();
        current.apply(&revision).map_err(|_| Verdict::Dropped)?;
        if current.inert(target.node) {
            return Err(Verdict::Dropped);
        }
        Ok(())
    }
}
