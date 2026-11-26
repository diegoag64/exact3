use super::*;
#[cfg(exact_native)]
use exact_scene::Target;

// Capturing the construction retires the legacy shown receiver.
#[doc(hidden)]
#[derive(Default)]
pub struct ShownQueue {
    pub(super) queued: Option<usize>,
    #[cfg(all(test, exact_native))]
    seed: crate::native_tests::Seed,
}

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
            .queued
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
                .is_some_and(|q| q.queued.is_some())
    }

    #[inline(always)]
    pub(super) fn enqueue_input(
        &mut self,
        event: Event,
        shown: Option<ShownIdentity>,
        time: InputTime,
        secure_at_capture: bool,
    ) -> Verdict {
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
        if self.posted_len() >= QUEUE_BOUND {
            return Verdict::QueueFull;
        }
        let sample = match time {
            InputTime::Host(at_ms) => self.admit_arrival(at_ms),
            InputTime::Recorded(None) => self.admit_arrival(None),
            InputTime::Recorded(Some(at))
                if S::Clock::SELECTED && (0. ..=exact_runner::MAX_CLOCK_MS).contains(&at.ms()) =>
            {
                Ok(Stamp::<S>::from_sample(at))
            }
            InputTime::Recorded(Some(_)) => Err(Verdict::AppRefused),
        };
        let arrival = match sample {
            Ok(arrival) => arrival,
            Err(verdict) => return verdict,
        };
        self.push_posted(event, arrival, shown, secure_at_capture);
        Verdict::Queued
    }

    #[inline(always)]
    pub(super) fn push_posted(
        &mut self,
        event: Event,
        arrival: Stamp<S>,
        shown: Option<ShownIdentity>,
        _secure_at_capture: bool,
    ) {
        #[cfg(not(exact_native))]
        let secure = false;
        #[cfg(exact_native)]
        let secure = _secure_at_capture
            || self
                .input_slots
                .capture
                .is_some_and(|capture| capture(self, &event));
        if self.uses_posted_stamps() {
            self.sync_posted_stamps();
            #[cfg(exact_native)]
            let scope = posted::InputScope::new(self.publication_owner(), secure);
            let book = self.replies.get_or_insert_with(Default::default);
            let stamps = &mut book.posted_stamps;
            let stamp = posted::InputStamp::new(arrival, Shown::<S>::from_shown(shown), secure);
            #[cfg(exact_native)]
            let stamp = {
                stamps.secure += usize::from(secure);
                posted::InputStamp { scope, ..stamp }
            };
            stamps.entries.push_back(stamp);
            if S::CAPTURES_SHOWN && shown.is_some() {
                *book
                    .clock
                    .shown_mut()
                    .unwrap()
                    .queued
                    .as_mut()
                    .expect("captured shown input") += 1;
            }
        }
        self.at.queue.push_back(event);
    }

    pub(super) fn queue_shown(
        &mut self,
        identity: ShownIdentity,
        revision: u64,
        generation: u32,
        input: ShownInput,
        at_ms: Option<f64>,
    ) -> Verdict {
        if let Err(verdict) = self.check_shown(identity) {
            return verdict;
        }
        let (input, secure_at_capture) = input.into_parts();
        #[cfg(exact_native)]
        if self.input_slots.submit.is_none() && matches!(&input, Event::Submit { .. }) {
            return Verdict::AppRefused;
        }
        self.enqueue_input(
            Event::Shown {
                revision,
                generation,
                input: Box::new(input),
            },
            Some(identity),
            InputTime::Host(at_ms),
            secure_at_capture,
        )
    }

    #[inline(always)]
    pub(super) fn pop_posted<const DISPATCH: bool>(
        &mut self,
        #[cfg(exact_native)] shown_secure: &mut bool,
        #[cfg(exact_native)] publisher: Option<Publisher>,
    ) -> Option<Result<(Event, Stamp<S>), Verdict>> {
        self.sync_posted_stamps();
        let event = self.at.queue.pop_front()?;
        #[cfg(test)]
        {
            self.legacy_visits += 1;
        }
        let stamp: posted::InputStamp<Stamp<S>, Shown<S>> = if self.uses_posted_stamps() {
            let book = self.replies.as_mut().expect("an admitted stamp");
            let stamps = &mut book.posted_stamps;
            let stamp = stamps
                .entries
                .pop_front()
                .expect("a stamp for the queued event");
            #[cfg(exact_native)]
            {
                stamps.secure -= usize::from(stamp.scope.secure());
            }
            if stamp.shown.identity().is_some() {
                *book
                    .clock
                    .shown_mut()
                    .unwrap()
                    .queued
                    .as_mut()
                    .expect("captured shown input") -= 1;
            }
            stamp
        } else {
            Default::default()
        };
        #[cfg(exact_native)]
        {
            *shown_secure = stamp.scope.secure();
            if let Some(owner) = publisher {
                if stamp.scope.publisher() != owner
                    && scoped_input(&event)
                    && !self.dialog_publisher_seeded("queued owner")
                {
                    return Some(Err(Verdict::StaleGeneration));
                }
            }
        }
        let (arrival, shown) = (stamp.arrival, stamp.shown);
        if shown.identity().is_some() {
            #[cfg(exact_native)]
            if DISPATCH {
                return Some(self.with_native_posted_arrival(event, arrival));
            }
        } else if requires_capture(&event)
            && self
                .replies
                .as_ref()
                .and_then(|book| book.clock.shown())
                .is_some_and(|q| q.queued.is_some())
        {
            return Some(Err(Verdict::WrongSession));
        }
        Some(Ok((event, arrival)))
    }

    #[cfg(exact_native)]
    fn with_native_posted_arrival(
        &mut self,
        event: Event,
        arrival: Stamp<S>,
    ) -> Result<(Event, Stamp<S>), Verdict> {
        let before = self.turns.len();
        let result = self.admit_core_shown_native(event);
        self.record_arrival_from(before, arrival);
        result.map(|event| (event, arrival))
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
            &mut self, identity: ShownIdentity, revision: u64, generation: u32,
            input: impl Into<ShownInput>,
        ) -> Verdict {
            self.queue_shown(identity, revision, generation, input.into(), None)
        }
    } };
}

shown_inputs!(impl<const CLOCK: bool> ShownInputs for Interim<CapturedInputs<CLOCK, true>> where CapturedInputs<CLOCK, true>: Answering);
shown_inputs!(impl<S: CapturesShown> ShownInputs for Calling<S>);
#[cfg(exact_canvas_draw)]
shown_inputs!(impl<S: CapturesShown> ShownInputs for Drawing<S>);

#[cfg(exact_native)]
fn captured_field(event: &Event, fields: bool) -> Option<(Node, Option<u32>)> {
    use exact_scene::{NativeEvent, Observed};
    match event {
        Event::Text { node, .. } => fields.then_some((*node, None)),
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
                fields.then_some((record.node, Some(record.node_generation)))
            }
            Observed::Scroll | Observed::Navigation | Observed::Focus => None,
            #[cfg(exact_canvas_images)]
            Observed::NaturalSize => None,
        },
        Event::Shown {
            generation, input, ..
        } => {
            let (node, inner_generation) = captured_field(input, fields)?;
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
        let Some((node, generation)) = captured_field(event, self.selected_text().is_some()) else {
            return false;
        };
        #[cfg(test)]
        if self.native_seed() == crate::native_tests::Seed::CaptureAgain {
            self.read_secure_field(node, generation);
        }
        self.read_secure_field(node, generation)
    }

    #[cfg(exact_native)]
    fn read_secure_field(&mut self, node: Node, generation: Option<u32>) -> bool {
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
        if book.clock.shown().is_some_and(|q| q.queued.is_some()) {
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
    fn dialog_scope(&self) -> Option<&dialog_presentation::CompanionDialogs>;
    fn generation(&self) -> u32;
    fn secure_field(&self, target: Target) -> bool;
    fn admits_callback(
        &self,
        engine: &Interim<S>,
        target: Target,
        kind: exact_scene::NativeEvent,
    ) -> bool;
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
        if !self.posted_is_empty() {
            return Verdict::OutOfOrder;
        }
        if target.revision == 0 || self.runner.is_none() {
            return Verdict::Dropped;
        }
        #[cfg(exact_native)]
        let publisher = match companion {
            Some(companion) => match self.companion_input_publisher(companion) {
                Ok(publisher) => publisher,
                Err(verdict) => return verdict,
            },
            None if self.accepts_input_publisher(Publisher::Ordinary) => Publisher::Ordinary,
            None => return Verdict::OutOfOrder,
        };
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
            Event::Native { .. } => {
                return self.dispatch_native_published(publisher, target, input, resolve);
            }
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
    pub(super) fn lost_field_observation(&mut self, event: &Event) -> bool {
        use exact_scene::Observed;
        let Event::Observed { record, .. } = event else {
            return false;
        };
        if !matches!(
            Observed::of(record.kind),
            Some(Observed::Value | Observed::Composition)
        ) {
            return false;
        }
        #[cfg(test)]
        if self.native_seed() == crate::native_tests::Seed::LiveObservationOnly {
            return false;
        }
        let generation = record.node_generation;
        #[cfg(test)]
        {
            self.input_slots.capture_reads[0] += 1;
        }
        self.scene
            .snapshot()
            .item(record.node)
            .is_none_or(|item| item.node.generation != generation)
            || self.runner.as_ref().is_some_and(|runner| {
                #[cfg(test)]
                {
                    self.input_slots.capture_reads[2] += 1;
                }
                runner
                    .kernel()
                    .arena()
                    .key_of(record.node)
                    .is_none_or(|key| key.generation != generation)
            })
    }

    pub(super) fn host_back(&mut self) -> Verdict {
        let Some(runner) = &mut self.runner else {
            return Verdict::Ended;
        };
        committed(&mut self.at.refusal, runner.host_back(self.at.top))
    }

    fn companion_input_publisher(
        &self,
        companion: &dyn CompanionInput<S>,
    ) -> Result<Publisher, Verdict> {
        let publisher = Publisher::Image(companion.generation());
        if let Some(scope) = companion.dialog_scope() {
            if !self.owns_companion_dialogs(scope)
                || scope.retired()
                || scope.generation() != companion.generation()
            {
                return Err(Verdict::StaleGeneration);
            }
        }
        self.accepts_input_publisher(publisher)
            .then_some(publisher)
            .ok_or(Verdict::OutOfOrder)
    }

    #[doc(hidden)]
    pub fn run_published_image_input(
        &mut self,
        companion: &dyn CompanionInput<S>,
        admit_navigation: impl FnOnce(&Self, &Observation, &[u8]) -> Verdict,
        record_navigation: impl FnOnce(Observation),
    ) -> Verdict {
        let publisher = match self.companion_input_publisher(companion) {
            Ok(publisher) => publisher,
            Err(verdict) => return verdict,
        };
        let mut secure = false;
        let (event, arrival) = match self.pop_posted::<false>(&mut secure, Some(publisher)) {
            Some(Ok(record)) => record,
            Some(Err(verdict)) => return verdict,
            None => return Verdict::Idle,
        };
        self.with_posted_arrival(arrival, |engine| {
            let event = match event {
                Event::Shown {
                    revision,
                    generation,
                    input,
                } => {
                    let (target, required) = match &*input {
                        Event::Native { target, kind, .. } => {
                            if target.revision != revision
                                || target.generation != generation
                                || !companion.admits_callback(engine, *target, *kind)
                            {
                                return Verdict::Dropped;
                            }
                            let has_field_policy = engine.selected_text().is_some();
                            let companion_secure = *kind == exact_scene::NativeEvent::Key
                                && (!secure || !has_field_policy)
                                && companion.secure_field(*target);
                            if companion_secure && !has_field_policy {
                                return Verdict::AppRefused;
                            }
                            return engine.dispatch_posted(
                                *input,
                                Self::input_event,
                                secure || companion_secure,
                                publisher,
                            );
                        }
                        Event::Submit { target } => {
                            return engine.input_slots.submit.map_or(
                                Verdict::AppRefused,
                                |receive| {
                                    receive(input_slots::field_submit::Input::Companion(
                                        engine,
                                        Target::new(revision, target.node, generation),
                                        target,
                                        Some(companion),
                                    ))
                                },
                            );
                        }
                        Event::Press { node } => (
                            Target::new(revision, *node, generation),
                            exact_scene::flag::PRESSABLE,
                        ),
                        Event::Text { node, .. } => (
                            Target::new(revision, *node, generation),
                            exact_scene::flag::EDITABLE,
                        ),
                        _ => return Verdict::Dropped,
                    };
                    if !companion.admits(engine, target, required) {
                        return Verdict::Dropped;
                    }
                    if matches!(&*input, Event::Text { .. }) && companion.secure_field(target) {
                        if engine.selected_text().is_none() {
                            return Verdict::AppRefused;
                        }
                        secure = true;
                    }
                    *input
                }
                Event::Observed { record, ref value }
                    if record.kind == exact_scene::Observed::Navigation as u32
                        && companion.dialog_scope().is_none() =>
                {
                    let checked = admit_navigation(engine, &record, value);
                    return engine.turn(Cause::Event(event), |engine| {
                        if checked != Verdict::Accepted
                            || record.phase != exact_scene::Phase::Completed as u32
                        {
                            return checked;
                        }
                        record_navigation(record);
                        engine.host_back()
                    });
                }
                event => event,
            };
            engine.dispatch_posted(event, Self::input_event, secure, publisher)
        })
    }

    fn dispatch_native_published(
        &mut self,
        publisher: Publisher,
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
            |me| me.native_event(publisher, target, kind, request, value),
        )
    }
}

#[cfg(exact_native)]
#[inline(always)]
pub(super) fn scoped_input(event: &Event) -> bool {
    matches!(
        event,
        Event::Back
            | Event::Shown { .. }
            | Event::Observed { .. }
            | Event::Native { .. }
            | Event::Submit { .. }
    )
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
            .map_or_else(Default::default, |queue| queue.seed)
    }

    pub(super) fn seed_native(&mut self, seed: crate::native_tests::Seed) {
        self.replies
            .as_mut()
            .and_then(|book| book.clock.shown_mut())
            .expect("the fixture has captured shown input")
            .seed = seed;
    }

    pub(super) fn forget_shown_privacy(&mut self) {
        let stamps = &mut self.replies.as_mut().unwrap().posted_stamps;
        for stamp in &mut stamps.entries {
            stamp.scope = posted::InputScope::new(stamp.scope.publisher(), false);
        }
        stamps.secure = 0;
    }
}
