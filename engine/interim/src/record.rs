//! What a turn's record carries beyond [`Turn`], kept only where the development source
//! map is installed, for the session's reader (LLP 1172.025 A3). Read-only: nothing here
//! changes what a turn does.
use super::*;

use exact_kernel::PropId;
use exact_plan::EventKind;

/// One turn's detail, beside the turn of the same index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Detail {
    /// The test id of the node the input was aimed at.
    pub target: Option<String>,
    /// The action the node's handler for the input names.
    pub handler: Option<String>,
    /// Each write's value before the turn, in the turn's order; none at launch.
    pub old: Vec<Option<String>>,
    /// The cause of a refused turn or a dropped command in an accepted turn.
    pub refusal: Option<String>,
}

/// A declaration's kind, as the source map lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Declaration {
    Slot,
    Resource,
    Action,
}

/// One-based `file:line:col`, the file relative to the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub file: String,
    pub line: u32,
    pub col: u32,
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}:{}:{}", self.file, self.line, self.col)
    }
}

pub(super) type Declarations = BTreeMap<(Declaration, String), Place>;

/// The value of a slot as written into a turn or a development state reply.
#[inline(always)]
pub(super) fn slot_value(value: &Value, encode: impl FnOnce(&Value, &mut String)) -> String {
    let mut text = String::new();
    encode(value, &mut text);
    text
}

/// The declarations the source map's JSON lists, by kind and name.
pub(super) fn declarations(json: &str, app: &Path) -> Declarations {
    let Ok(map) = serde_json::from_str::<Json>(json) else {
        return Declarations::new();
    };
    let kinds = [
        ("slots", Declaration::Slot),
        ("resources", Declaration::Resource),
        ("actions", Declaration::Action),
    ];
    let mut out = Declarations::new();
    for (key, kind) in kinds {
        for (name, at) in map[key].as_object().into_iter().flatten() {
            let file = Path::new(at["file"].as_str().unwrap_or_default());
            let canonical = file.canonicalize().unwrap_or(file.into());
            let file = canonical
                .strip_prefix(app)
                .unwrap_or(file)
                .display()
                .to_string();
            let number = |k: &str| at[k].as_u64().unwrap_or_default() as u32;
            let (line, col) = (number("line"), number("col"));
            out.insert((kind, name.clone()), Place { file, line, col });
        }
    }
    out
}

#[cfg(exact_native)]
pub(super) fn mask_capture(mut event: Event) -> Event {
    clear_capture(&mut event);
    event
}

#[cfg(exact_native)]
fn clear_capture(event: &mut Event) {
    match event {
        Event::Text { text, .. } => *text = String::new(),
        Event::Native { value, .. } => *value = String::new(),
        Event::Observed { record, value } => clear_observation(record, value),
        Event::Shown { input, .. } => clear_capture(input),
        Event::Press { .. } | Event::Back | Event::Scroll { .. } | Event::Clock { .. } => {}
        #[cfg(exact_native)]
        Event::Submit { .. } => {}
    }
}

#[cfg(exact_native)]
pub(super) fn clear_observation(record: &mut Observation, value: &mut Vec<u8>) {
    record.value_offset = 0;
    record.value_count = 0;
    *value = Vec::new();
}

#[cfg(exact_native)]
pub(super) enum PrivateRecord<'a> {
    Cause(&'a mut Event),
    Writes,
}

#[cfg(exact_native)]
pub(super) type RecordMask<S> = fn(&mut Interim<S>, PrivateRecord<'_>);

#[cfg(exact_native)]
impl<S: Answering> Interim<S> {
    pub(super) fn install_record_mask(&mut self) {
        self.input_slots.mask = Some(|engine, part| match part {
            PrivateRecord::Cause(cause) => clear_capture(cause),
            PrivateRecord::Writes => engine.mask_capture_writes(),
        });
    }

    #[inline(never)]
    pub(super) fn mask_private_record(&mut self, part: PrivateRecord<'_>) {
        self.input_slots
            .mask
            .expect("private input selects its record mask")(self, part);
    }
}

impl<S: Answering> Interim<S> {
    /// The record masks a secure field's captured input and its own turn's writes.
    /// A later turn's record of app state is not masked.
    #[cfg(exact_native)]
    pub(super) fn private_turn(
        &mut self,
        cause: Cause<Firing<S>>,
        act: impl FnOnce(&mut Self) -> Verdict,
    ) -> Verdict {
        let verdict = self.turn(cause, act);
        self.mask_capture_writes();
        verdict
    }

    #[cfg(exact_native)]
    fn mask_capture_writes(&mut self) {
        const MASK: &str = "\"•••\"";
        for write in &mut self
            .turns
            .last_mut()
            .expect("input recorded its turn")
            .writes
        {
            write.value = MASK.into();
        }
        if self.map.is_some() {
            let detail = self
                .at
                .details
                .last_mut()
                .expect("input recorded its detail");
            for old in detail.old.iter_mut().flatten() {
                *old = MASK.into();
            }
            if let Some(refusal) = &mut detail.refusal {
                *refusal = "secure input was refused".into();
            }
        }
    }

    #[inline(always)]
    pub(super) fn record_turn(&mut self, turn: RetainedTurn<S>) {
        self.retire_after_commit(turn.verdict == Verdict::Accepted);
        self.turns.push(turn);
    }

    pub(super) fn record_delivery(
        &mut self,
        ticket: Ticket,
        verdict: Verdict,
        refusal: Option<String>,
    ) -> Verdict {
        let has_map = self.map.is_some();
        let at = &mut self.at;
        #[cfg(test)]
        {
            at.reply_cost[1] += 1;
            at.reply_cost[2] += at.url.len();
        }
        if has_map {
            at.details.push(Detail {
                refusal,
                ..Detail::default()
            });
        }
        let turn = Turn {
            index: self.turns.len() as u64,
            cause: Cause::Deliver(ticket),
            reads: vec![],
            writes: vec![],
            verdict,
            released: vec![],
            cancelled: vec![],
            url: at.url.clone(),
            arrival: Default::default(),
        };
        self.record_turn(turn);
        verdict
    }

    /// The detail of turn `turn`; none without the development source map.
    pub fn detail(&self, turn: u64) -> Option<&Detail> {
        self.at.details.get(turn as usize)
    }

    /// Where the slot, resource or action `name` was declared.
    pub fn declared(&self, kind: Declaration, name: &str) -> Option<Place> {
        self.declarations.get(&(kind, name.to_string())).cloned()
    }

    /// A source range's start, as a place, read from the file it names.
    pub fn place(&self, source: Source) -> Option<Place> {
        let file = self.at.files.get(source.file as usize)?;
        let text = std::fs::read_to_string(self.app.join(file)).ok()?;
        let before = text.get(..source.start as usize)?;
        let line = before.matches('\n').count() as u32 + 1;
        let col = (before.len() - before.rfind('\n').map_or(0, |i| i + 1)) as u32 + 1;
        let file = file
            .strip_prefix(&self.app)
            .unwrap_or(file)
            .display()
            .to_string();
        Some(Place { file, line, col })
    }

    /// The target and handler of an input aimed at a node, read before it runs.
    pub(super) fn aimed(&self, cause: &Cause<Firing<S>>) -> (Option<String>, Option<String>) {
        let (node, kind) = match cause {
            #[cfg(exact_native)]
            Cause::Event(Event::Native { target, kind, .. }) => (
                target.node,
                match kind {
                    exact_scene::NativeEvent::Activate => EventKind::Press,
                    exact_scene::NativeEvent::Close => EventKind::Close,
                    exact_scene::NativeEvent::RequestClose => EventKind::Cancel,
                    exact_scene::NativeEvent::Navigate => EventKind::Navigate,
                    exact_scene::NativeEvent::Key => EventKind::Key,
                    exact_scene::NativeEvent::HoverEnter | exact_scene::NativeEvent::HoverLeave => {
                        EventKind::Hover
                    }
                    #[cfg(exact_canvas_field_events)]
                    exact_scene::NativeEvent::Focus => EventKind::Focus,
                    #[cfg(exact_canvas_field_events)]
                    exact_scene::NativeEvent::Blur => EventKind::Blur,
                },
            ),
            Cause::Event(Event::Press { node }) => (*node, EventKind::Press),
            Cause::Event(Event::Text { node, .. }) => (*node, EventKind::Input),
            #[cfg(exact_native)]
            Cause::Event(Event::Submit { target }) => (target.node, EventKind::Submit),
            Cause::Event(Event::Scroll { node, .. }) => (*node, EventKind::Reachend),
            _ => return (None, None),
        };
        let Some(runner) = self.runner.as_ref().filter(|_| self.map.is_some()) else {
            return (None, None);
        };
        let shown = runner.kernel().node(node);
        let target = shown.and_then(|n| n.props.str(PropId::TestId).map(String::from));
        let handler = runner.site_of(node).and_then(|(id, _)| {
            let plan = &self.plan;
            let mut bound = plan.node(id).handlers.iter().map(|h| plan.handler(h));
            let h = bound.find(|h| h.event == kind)?;
            Some(plan.str(plan.action(h.action).name).to_string())
        });
        (target, handler)
    }
}

// These expressions keep the shared engine's call sites and panic locations stable.
macro_rules! call_issued {
    ($owner:expr, $runner:expr, $call:ident, $capability:ident, $source:ident) => {{
        let issued = $source::CALLS && $runner.data().issued(&$call, &$capability);
        #[cfg(all(exact_canvas_draw, exact_app_calls))]
        if issued {
            if let Some(selection) = &mut $owner.draw_surfaces {
                selection.issued($call.ticket, &$call.target);
            }
        }
        issued
    }};
}

macro_rules! settled {
    ($owner:expr, $cancelled:ident) => {{
        #[cfg(all(exact_canvas_draw, exact_app_calls))]
        if let Some(selection) = &mut $owner.draw_surfaces {
            for &ticket in &$cancelled {
                selection.settled(ticket);
            }
        }
        &$cancelled
    }};
}
pub(super) use {call_issued, settled};
