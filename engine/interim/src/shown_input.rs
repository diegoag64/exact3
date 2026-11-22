use super::*;

// Each set bit marks a FIFO position admitted under this construction.
#[doc(hidden)]
#[derive(Default)]
pub struct ShownQueue(Option<u32>);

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
        matches!(event, Event::Shown { .. })
            && self
                .replies
                .as_ref()
                .and_then(|book| book.clock.shown())
                .is_some_and(|q| q.0.is_some())
    }

    #[inline(always)]
    pub(super) fn transfer_shown(&self) {
        assert!(
            self.replies
                .as_ref()
                .and_then(|book| book.clock.shown())
                .and_then(|q| q.0)
                .unwrap_or(0)
                == 0,
            "run captured shown inputs before moving the host queue"
        );
    }

    #[inline(always)]
    pub(super) fn enqueue(&mut self, event: Event) -> Verdict {
        if self.at.queue.len() >= QUEUE_BOUND {
            return Verdict::QueueFull;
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
        match self.construction(&identity.construction) {
            Ok(book) if book.clock.shown().is_some_and(|q| q.0.is_some()) => {}
            Ok(_) => return Verdict::StaleGeneration,
            Err(verdict) => return verdict,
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
    pub(super) fn pop_posted(&mut self) -> Option<Result<Event, Verdict>> {
        let event = self.at.queue.pop_front()?;
        if let Some(queued) = self
            .replies
            .as_mut()
            .and_then(|book| book.clock.shown_mut())
            .and_then(|queue| queue.0.as_mut())
        {
            let captured = *queued & 1 != 0;
            *queued >>= 1;
            if !captured && matches!(event, Event::Shown { .. }) {
                return Some(Err(Verdict::WrongSession));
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
