use super::*;
#[cfg(exact_native)]
use exact_scene::Target;

// Each set bit marks a FIFO position admitted under this construction.
#[doc(hidden)]
#[derive(Default)]
pub struct ShownQueue(
    Option<u32>,
    #[cfg(all(test, exact_native))] crate::native_tests::Seed,
);

#[cfg(exact_native)]
const _: () = assert!(QUEUE_BOUND <= u16::BITS as usize);

impl<S: Answering> Interim<S> {
    /// Capture the construction when publishing the target, before queuing input for it.
    #[inline(never)]
    fn capture_shown(&mut self) -> ShownIdentity {
        const { assert!(S::CAPTURES_SHOWN) };
        let session = self.scene.session();
        let book = self.replies.get_or_insert_with(Default::default);
        book.clock
            .shown_mut()
            .expect("selected shown receiver")
            .0
            .get_or_insert(0);
        ShownIdentity {
            construction: book.epoch.construction(session),
        }
    }

    #[inline(always)]
    pub(super) fn refuses_raw_shown(&self, event: &Event) -> bool {
        #[cfg(all(test, exact_native))]
        if matches!(event, Event::Native { .. })
            && self.native_seed() == crate::native_tests::Seed::Raw
        {
            return false;
        }
        #[cfg(exact_native)]
        if matches!(event, Event::Native { kind, .. } if input_slots::reader(*kind)) {
            return true;
        }
        requires_capture(event)
            && self
                .replies
                .as_ref()
                .and_then(|book| book.clock.shown())
                .is_some_and(|q| q.0.is_some())
    }

    #[inline(always)]
    pub(super) fn transfer_shown(&self) {
        let empty = self
            .replies
            .as_ref()
            .and_then(|book| book.clock.shown())
            .and_then(|q| q.0)
            .unwrap_or(0)
            == 0;
        #[cfg(exact_native)]
        let empty = empty && self.input_slots.secure_positions == 0;
        assert!(
            empty,
            "run captured shown inputs before moving the host queue"
        );
    }

    #[inline(always)]
    pub(super) fn enqueue(&mut self, event: Event) -> Verdict {
        #[cfg(exact_native)]
        if let Event::Native {
            kind: exact_scene::NativeEvent::Key,
            value,
            ..
        } = match &event {
            Event::Shown { input, .. } => input.as_ref(),
            event => event,
        } {
            let too_long = self
                .key_payload_bound()
                .is_some_and(|bound| bound(exact_scene::NativeEvent::Key, value.len()).is_err());
            #[cfg(test)]
            let too_long = too_long && self.native_seed() != crate::native_tests::Seed::KeyLength;
            if too_long {
                return Verdict::AppRefused;
            }
        }
        if self.at.queue.len() >= QUEUE_BOUND {
            return Verdict::QueueFull;
        }
        #[cfg(exact_native)]
        if self
            .input_slots
            .capture
            .is_some_and(|capture| capture(self, record::Capture::Input(&event)))
        {
            self.input_slots.secure_positions |= 1 << self.at.queue.len();
        }
        self.at.queue.push_back(event);
        Verdict::Queued
    }

    fn queue_shown(
        &mut self,
        identity: ShownIdentity,
        revision: u64,
        generation: u32,
        input: Event,
    ) -> Verdict {
        if let Err(verdict) = self.check_shown(identity) {
            return verdict;
        }
        #[cfg(exact_native)]
        if self.input_slots.submit.is_none() && matches!(&input, Event::Submit { .. }) {
            return Verdict::AppRefused;
        }
        let index = self.at.queue.len();
        let verdict = self.enqueue(Event::Shown {
            revision,
            generation,
            input: Box::new(input),
        });
        if verdict == Verdict::Queued {
            let queue = self
                .replies
                .as_mut()
                .and_then(|book| book.clock.shown_mut())
                .unwrap();
            *queue.0.as_mut().unwrap() |= 1 << index;
        }
        verdict
    }

    #[inline(always)]
    pub(super) fn pop_posted<const DISPATCH: bool>(
        &mut self,
        #[cfg(exact_native)] shown_secure: &mut bool,
    ) -> Option<Result<Event, Verdict>> {
        let event = self.at.queue.pop_front()?;
        #[cfg(exact_native)]
        {
            *shown_secure = self.input_slots.secure_positions & 1 != 0;
            self.input_slots.secure_positions >>= 1;
        }
        if let Some(queued) = self
            .replies
            .as_mut()
            .and_then(|book| book.clock.shown_mut())
            .and_then(|queue| queue.0.as_mut())
        {
            let captured = *queued & 1 != 0;
            *queued >>= 1;
            if !captured && requires_capture(&event) {
                return Some(Err(Verdict::WrongSession));
            }
            #[cfg(exact_native)]
            if DISPATCH && captured {
                return Some(self.admit_core_shown_native(event));
            }
        }
        Some(Ok(event))
    }

    pub(super) fn construction(
        &self,
        construction: &Construction,
    ) -> Result<&ReplyBook<S::Clock>, Verdict> {
        let session = self.scene.session();
        match self.replies.as_deref() {
            Some(book) => {
                book.epoch
                    .check_construction(session, construction, |field| book.compares(field))?;
                Ok(book)
            }
            None if construction.session != session => Err(Verdict::WrongSession),
            None => Err(Verdict::StaleGeneration),
        }
    }
}

// The host's captured entry points select the check independently of queued input dispatch.
macro_rules! shown_inputs {
    ($($head:tt)*) => { $($head)* {
        #[inline]
        fn shown_identity(&mut self) -> ShownIdentity {
            self.capture_shown()
        }

        #[inline]
        fn post_shown(
            &mut self, identity: ShownIdentity, revision: u64, generation: u32, input: Event,
        ) -> Verdict {
            self.queue_shown(identity, revision, generation, input)
        }
    } };
}

shown_inputs!(impl<const CLOCK: bool> ShownInputs for Interim<CapturedInputs<CLOCK, true>> where CapturedInputs<CLOCK, true>: Answering);
shown_inputs!(impl<S: CapturesShown> ShownInputs for Calling<S>);
#[cfg(exact_canvas_draw)]
shown_inputs!(impl<S: CapturesShown> ShownInputs for Drawing<S>);

#[cfg(exact_native)]
fn captured_field(event: &Event) -> Option<(Node, Option<u32>)> {
    use exact_scene::{NativeEvent, Observed};
    match event {
        Event::Text { node, .. } => Some((*node, None)),
        Event::Native { target, kind, .. } => match kind {
            NativeEvent::Key => Some((target.node, Some(target.generation))),
            NativeEvent::Activate
            | NativeEvent::Close
            | NativeEvent::RequestClose
            | NativeEvent::Navigate
            | NativeEvent::HoverEnter
            | NativeEvent::HoverLeave => None,
            #[cfg(exact_canvas_field_events)]
            NativeEvent::Focus | NativeEvent::Blur => None,
        },
        Event::Observed { record, .. } => match Observed::of(record.kind)? {
            Observed::Value | Observed::Composition => {
                Some((record.node, Some(record.node_generation)))
            }
            Observed::Scroll | Observed::Navigation | Observed::Focus => None,
            #[cfg(exact_canvas_images)]
            Observed::NaturalSize => None,
        },
        Event::Shown {
            generation, input, ..
        } => {
            let (node, inner_generation) = captured_field(input)?;
            Some((node, inner_generation.or(Some(*generation))))
        }
        Event::Press { .. } | Event::Back | Event::Scroll { .. } | Event::Clock { .. } => None,
        #[cfg(exact_native)]
        Event::Submit { .. } => None,
    }
}
impl<S: Answering> Interim<S> {
    #[cfg(exact_native)]
    pub(super) fn captures_secure_field(&mut self, event: &Event) -> bool {
        let Some((node, generation)) = captured_field(event) else {
            return false;
        };
        let shown = self.scene.snapshot();
        #[cfg(test)]
        {
            self.input_slots.capture_reads[0] += 1;
        }
        if !shown
            .item(node)
            .is_some_and(|item| generation.is_none_or(|g| item.node.generation == g))
        {
            return false;
        }
        #[cfg(test)]
        {
            self.input_slots.capture_reads[1] += 1;
        }
        shown
            .row::<exact_scene::FieldHints>(node)
            .is_some_and(|(field, _)| field.secure != 0)
    }

    #[inline(always)]
    fn check_shown(&self, identity: ShownIdentity) -> Result<(), Verdict> {
        let book = self.construction(&identity.construction)?;
        if book.clock.shown().is_some_and(|q| q.0.is_some()) {
            Ok(())
        } else {
            Err(Verdict::StaleGeneration)
        }
    }
}
impl<S: Answering> Calling<S> {
    /// Preserve the companion publisher's captured field type across its dispatch.
    #[doc(hidden)]
    #[cfg(exact_native)]
    pub fn with_shown_privacy(
        &mut self,
        secure: bool,
        dispatch: impl FnOnce(&mut Self) -> Verdict,
    ) -> Verdict {
        let previous = self.input_slots.companion_secure;
        self.input_slots.companion_secure |= secure;
        let verdict = dispatch(self);
        self.input_slots.companion_secure = previous;
        verdict
    }
}

/// Read the capability and coverage of a target held by a companion publisher.
#[cfg(exact_native)]
#[doc(hidden)]
pub trait CompanionInput<S: Answering> {
    fn admits(&self, engine: &Interim<S>, target: Target, required: u32) -> bool;
}

impl<S: CapturesShown> Interim<S> {
    /// Dispatch the front of a companion's queue with its publisher's target resolver.
    #[doc(hidden)]
    pub fn dispatch_published_shown(
        &mut self,
        identity: ShownIdentity,
        target: exact_scene::Target,
        input: Event,
        resolve: impl FnOnce(&Self, exact_scene::Target) -> bool,
    ) -> Verdict {
        self.dispatch_published_shown_inner(
            identity,
            target,
            input,
            resolve,
            #[cfg(exact_native)]
            None,
        )
    }

    /// Dispatch against a companion that exposes its published capabilities.
    #[cfg(exact_native)]
    #[doc(hidden)]
    pub fn dispatch_companion_input(
        &mut self,
        identity: ShownIdentity,
        target: Target,
        input: Event,
        resolve: impl FnOnce(&Self, Target) -> bool,
        companion: &dyn CompanionInput<S>,
    ) -> Verdict {
        self.dispatch_published_shown_inner(identity, target, input, resolve, Some(companion))
    }

    #[inline(always)]
    fn dispatch_published_shown_inner(
        &mut self,
        identity: ShownIdentity,
        target: exact_scene::Target,
        input: Event,
        resolve: impl FnOnce(&Self, exact_scene::Target) -> bool,
        #[cfg(exact_native)] companion: Option<&dyn CompanionInput<S>>,
    ) -> Verdict {
        if let Err(verdict) = self.check_shown(identity) {
            return verdict;
        }
        if !self.at.queue.is_empty() {
            return Verdict::OutOfOrder;
        }
        if target.revision == 0 || self.runner.is_none() {
            return Verdict::Dropped;
        }
        let (node, text) = match &input {
            Event::Press { node } => (*node, None),
            Event::Text { node, text } => (*node, Some(text)),
            #[cfg(exact_native)]
            Event::Submit { target: submitted } => {
                return self
                    .input_slots
                    .submit
                    .map_or(Verdict::AppRefused, |receive| {
                        receive(input_slots::field_submit::Input::Companion(
                            self, target, submitted, companion,
                        ))
                    });
            }
            #[cfg(exact_native)]
            Event::Native { .. } => return self.dispatch_native_published(target, input, resolve),
            _ => return Verdict::Dropped,
        };
        if node != target.node || !resolve(self, target) {
            return Verdict::Dropped;
        }
        #[cfg(exact_native)]
        if let (Some(receive), Some(text)) = (self.selected_text(), text) {
            let text = text.clone();
            return receive(self, input, node, text, self.input_slots.companion_secure);
        }
        #[cfg(exact_native)]
        if self.input_slots.companion_secure {
            return Verdict::AppRefused;
        }
        let raw = text.map_or(Raw::Press, |text| {
            Raw::Input(ControlValue::Text(text.clone()))
        });
        // Replay reads the admitted action, without reconstructing the platform publisher.
        self.turn(Cause::Event(input), |me| {
            let runner = me.runner.as_mut().expect("a resolved target has a runner");
            committed(&mut me.at.refusal, runner.dispatch(target.node, raw))
        })
    }
}

#[cfg(exact_native)]
impl<S: Answering> Interim<S> {
    /// Take a captured Return from the hostless companion's FIFO.
    #[doc(hidden)]
    pub fn run_published_submit(&mut self, companion: &dyn CompanionInput<S>) -> Option<Verdict> {
        if !S::CAPTURES_SHOWN
            || self
                .replies
                .as_ref()
                .and_then(|book| book.clock.shown())
                .and_then(|q| q.0)
                .is_none()
            || !matches!(self.at.queue.front(), Some(Event::Shown { input, .. }) if matches!(**input, Event::Submit { .. }))
        {
            return None;
        }
        let Some(Ok(Event::Shown {
            revision,
            generation,
            input,
        })) = self.pop_posted::<false>(&mut false)
        else {
            return Some(Verdict::WrongSession);
        };
        let Event::Submit { target } = *input else {
            unreachable!()
        };
        let verdict = self
            .input_slots
            .submit
            .map_or(Verdict::AppRefused, |receive| {
                receive(input_slots::field_submit::Input::Companion(
                    self,
                    Target::new(revision, target.node, generation),
                    &target,
                    Some(companion),
                ))
            });
        Some(verdict)
    }

    fn dispatch_native_published(
        &mut self,
        target: exact_scene::Target,
        input: Event,
        resolve: impl FnOnce(&Self, exact_scene::Target) -> bool,
    ) -> Verdict {
        let Event::Native {
            target: native,
            kind,
            request,
            value,
        } = input
        else {
            unreachable!("only a callback uses the native resolver");
        };
        if input_slots::reader(kind) {
            if !self.native_reader_selected(kind) {
                return Verdict::AppRefused;
            }
            if native != target || !resolve(self, target) {
                return Verdict::Dropped;
            }
            return self.run_reader(
                Event::Native {
                    target,
                    kind,
                    request,
                    value,
                },
                self.input_slots.companion_secure,
            );
        }
        if native != target || !self.native_target(target, kind) || !resolve(self, target) {
            return Verdict::Dropped;
        }
        self.turn(
            Cause::Event(Event::Native {
                target,
                kind,
                request,
                value: value.clone(),
            }),
            |me| me.native_event(target, kind, request, value),
        )
    }
}

#[inline(always)]
fn requires_capture(event: &Event) -> bool {
    #[cfg(exact_native)]
    if matches!(event, Event::Native { .. }) {
        return true;
    }
    matches!(event, Event::Shown { .. })
}

#[cfg(exact_native)]
impl<S: Answering> Interim<S> {
    fn admit_core_shown_native(&mut self, event: Event) -> Result<Event, Verdict> {
        let Event::Shown {
            revision,
            generation,
            input,
        } = event
        else {
            return Ok(event);
        };
        let Event::Native { target, kind, .. } = *input else {
            if let Event::Submit { target } = *input {
                return Err(self
                    .input_slots
                    .submit
                    .map_or(Verdict::AppRefused, |receive| {
                        receive(input_slots::field_submit::Input::Core(
                            self, revision, generation, target,
                        ))
                    }));
            }
            return Ok(Event::Shown {
                revision,
                generation,
                input,
            });
        };
        if revision != target.revision || generation != target.generation {
            return Err(Verdict::Dropped);
        }
        if input_slots::reader(kind) {
            self.admit_reader(target)?;
        } else {
            self.check_core_native_target(target, kind)?;
        }
        Ok(*input)
    }
}

#[cfg(all(test, exact_native))]
impl<S: Answering> Interim<S> {
    pub(super) fn native_seed(&self) -> crate::native_tests::Seed {
        self.replies
            .as_ref()
            .and_then(|book| book.clock.shown())
            .map_or_else(Default::default, |queue| queue.1)
    }

    pub(super) fn seed_native(&mut self, seed: crate::native_tests::Seed) {
        self.replies
            .as_mut()
            .and_then(|book| book.clock.shown_mut())
            .expect("the fixture has captured shown input")
            .1 = seed;
    }

    pub(super) fn forget_shown_privacy(&mut self) {
        self.input_slots.secure_positions = 0;
    }
}
