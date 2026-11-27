use super::*;
use exact_core::scene_delta::StringProperty;
use exact_plan::Value;

/// What a secure field's typed value is recorded as.
const MASKED: &str = "•••";

/// An event the core takes no input for is refused when it is posted, before its payload
/// is queued or read, and a wrapped event is refused as the event it wraps. A key or hover,
/// which no admitted plan receives, gets the verdict the current engine gives such input
/// with no receiver selected, at any length (`native.untaken-input` in the awaited record).
pub(super) fn refused_at_posting(event: &Event) -> Option<Verdict> {
    match event {
        Event::Shown { input, .. } => refused_at_posting(input),
        #[cfg(exact_native)]
        Event::Native {
            kind:
                exact_scene::NativeEvent::Key
                | exact_scene::NativeEvent::HoverEnter
                | exact_scene::NativeEvent::HoverLeave,
            ..
        } => Some(Verdict::WrongSession),
        #[cfg(exact_native)]
        Event::Submit { .. } => Some(Verdict::AppRefused),
        _ => None,
    }
}

/// Clear a secure field's captured value from the recorded cause and its turn's writes.
pub(super) fn mask(event: &mut Event, writes: &mut [Write]) {
    match event {
        Event::Text { text, .. } => text.clear(),
        Event::Shown { input, .. } => mask(input, &mut []),
        #[cfg(exact_native)]
        Event::Native { value, .. } => value.clear(),
        _ => {}
    }
    for write in writes {
        write.value = format!("\"{MASKED}\"");
    }
}

impl CoreEngine<'_> {
    /// The event types into a password field.
    pub(super) fn secure(&self, event: &Event) -> bool {
        let node = match event {
            Event::Text { node, .. } => *node,
            Event::Shown { input, .. } => return self.secure(input),
            #[cfg(exact_native)]
            Event::Native { target, .. } => target.node,
            _ => return false,
        };
        let Some(session) = &self.session else {
            return false;
        };
        let id = self.numbers.resolve(&session.reader(), node);
        id.and_then(|id| self.sites.site(id))
            .is_some_and(|(_, site)| secure(site))
    }

    /// Each text and input value in the node's subtree, in displayed order. A text node
    /// without a text binding contributes nothing; a password field's value is masked.
    pub(super) fn texts(&self, node: u32) -> Result<Vec<String>, Verdict> {
        let session = self.session.as_ref().ok_or(Verdict::Ended)?;
        let reader = session.reader();
        let root = self.numbers.resolve(&reader, node);
        let mut out = Vec::new();
        for mounted in reader.preorder(root.as_slice()) {
            let (row, _) = mounted.map_err(|_| Verdict::AppRefused)?;
            let text = match self.sites.site(row.id) {
                Some((Kind::Text, _)) if session.role(row.id).is_some_and(|r| r.0) => {
                    row.text.try_string()
                }
                Some((Kind::Field, site)) => match row.properties.owned(StringProperty::Value) {
                    Ok(Some(value)) if secure(site) && !value.is_empty() => Ok(MASKED.into()),
                    Ok(Some(value)) => Ok(value),
                    Ok(None) => continue,
                    Err(e) => Err(e),
                },
                _ => continue,
            };
            out.push(text.map_err(|_| Verdict::AppRefused)?);
        }
        Ok(out)
    }

    pub(super) fn drain(&mut self) {
        while self.run() != Verdict::Idle {}
    }

    /// A shown input's target: mounted now at the generation shown, displayed in the held
    /// revision, taking input, and not covered by a route change not yet published.
    pub(super) fn shown(&mut self, target: Target) -> bool {
        self.displayed(target, |scene, t| scene.accepts_target(t))
    }

    /// A navigation's target: as a shown input's, but a link need not take input.
    #[cfg(exact_native)]
    pub(super) fn navigable(&mut self, target: Target) -> bool {
        self.displayed(target, |scene, t| {
            let held = scene.header.revision;
            t.revision != 0
                && t.revision <= held
                && scene.item(t.node).is_some_and(|i| {
                    i.node.generation == t.generation
                        && i.node.flags & exact_scene::flag::DISABLED == 0
                })
                && !scene.inert(t.node)
        })
    }

    fn displayed(
        &mut self,
        mut target: Target,
        accepts: impl Fn(&exact_scene::Snapshot, &Target) -> bool,
    ) -> bool {
        let Some(s) = &self.session else {
            return false;
        };
        let reader = s.reader();
        let id = self.numbers.target(&reader, target.node, target.generation);
        if id.is_none() || self.publication.recovering() || !accepts(self.scene.snapshot(), &target)
        {
            return false;
        }
        if self.publication.dirty() && self.plan.router.is_some() {
            let tables = self
                .sites
                .project(s.core(), &self.entries, &mut self.numbers.clone());
            let current = Producer::new(self.scene.session(), self.generation).and_then(|mut p| {
                p.walked(tables?.tables)?;
                Ok(p)
            });
            target.revision = current.as_ref().map_or(0, |p| p.snapshot().header.revision);
            return current.is_ok_and(|p| accepts(p.snapshot(), &target));
        }
        true
    }

    pub(super) fn dispatch(&mut self, event: &mut Event, writes: &mut Vec<Write>) -> Verdict {
        let Some(session) = &mut self.session else {
            return if matches!(event, Event::Observed { .. }) {
                Verdict::Dropped
            } else {
                Verdict::Ended
            };
        };
        match event {
            Event::Clock { by_ms } => {
                if by_ms.is_none() && self.clock.is_some() {
                    return Verdict::AppRefused;
                }
                let delta = by_ms.unwrap_or(0.);
                let before = session.now();
                if !delta.is_finite() || delta < 0. || session.advance(delta).is_err() {
                    return Verdict::AppRefused;
                }
                // The record names the advance the clock settled, after rounding.
                *by_ms = Some(session.now() - before);
                Verdict::Accepted
            }
            Event::Press { node } | Event::Text { node, .. } => {
                use exact_plan::EventKind::{Change, Input, Press};
                let Some(id) = self.numbers.resolve(&session.reader(), *node) else {
                    return Verdict::CommitRefused;
                };
                let (kind, payload) = if let Event::Text { text, .. } = event {
                    let kind = if session.handler(id, Input).is_some() {
                        Input
                    } else {
                        Change
                    };
                    (kind, Some(Value::str(text)))
                } else {
                    (Press, None)
                };
                self.deliver_action(id, kind, payload, writes)
            }
            Event::Back if self.plan.router.is_none() => Verdict::Accepted,
            Event::Back => self.back(writes),
            Event::Scroll {
                node,
                motion,
                position,
            } => {
                let result = self.scroll(*node, *motion);
                *position = result.ok();
                result.map_or_else(|v| v, |_| Verdict::Accepted)
            }
            Event::Shown { .. } => Verdict::Dropped,
            Event::Observed { record, .. } if record.session != self.scene.session() => {
                Verdict::WrongSession
            }
            Event::Observed { record, .. } if record.generation != self.generation => {
                Verdict::StaleGeneration
            }
            Event::Observed { record, value } => self.observed(*record, value, writes),
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind: exact_scene::NativeEvent::Navigate,
                value,
                ..
            } => {
                let target = *target;
                if !self.navigable(target) {
                    return Verdict::Dropped;
                }
                let session = self.session.as_ref().expect("open document");
                let reader = session.reader();
                let Some(id) = self.numbers.target(&reader, target.node, target.generation) else {
                    return Verdict::Dropped;
                };
                let kind = exact_plan::EventKind::Navigate;
                if let Some(id) = reader.ancestor(id, |i| session.handler(i, kind).is_some()) {
                    let payload = Some(Value::str(value));
                    return self.deliver_action(id, kind, payload, writes);
                }
                self.go(value, writes)
            }
            #[cfg(exact_native)]
            Event::Native { .. } => Verdict::Dropped,
            #[cfg(exact_native)]
            Event::Submit { .. } => Verdict::AppRefused,
        }
    }

    fn deliver_action(
        &mut self,
        id: exact_core::SlotId,
        kind: exact_plan::EventKind,
        payload: Option<Value>,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let session = self.session.as_mut().expect("mounted target");
        let sample = self.clock.as_mut().map(|clock| clock());
        let Ok(changed) = session.dispatch_at(id, kind, payload, sample) else {
            return Verdict::CommitRefused;
        };
        for slot in changed {
            writes.push(journal::write(self.plan, slot, session.slot(slot).unwrap()));
            if Some(slot) == self.plan.router {
                (self.url, self.entries) = routing::projection(session);
                self.publication.changed(true);
            }
        }
        self.publication.changed(false);
        Verdict::Accepted
    }

    fn scroll(&mut self, node: u32, motion: ScrollMotion) -> Result<ScrollPosition, Verdict> {
        let session = self.session.as_ref().ok_or(Verdict::Ended)?;
        let reader = session.reader();
        let id = self
            .numbers
            .resolve(&reader, node)
            .ok_or(Verdict::AppRefused)?;
        if !matches!(self.sites.site(id), Some((Kind::Scroll, _))) {
            return Err(Verdict::AppRefused);
        }
        if self.scene.snapshot().inert(node) {
            return Err(Verdict::Dropped);
        }
        #[cfg(test)]
        if self.seed == Seed::ChildWalk {
            let _ = self.texts(node);
        }
        let apply = |old, max| match motion {
            ScrollMotion::Start => 0.,
            ScrollMotion::End => max,
            ScrollMotion::By(by) => old + by,
            ScrollMotion::Offset(at) => at,
        };
        let (offset, maximum) = self
            .numbers
            .scroll(session.core(), id, apply)
            .ok_or(Verdict::AppRefused)?;
        Ok(ScrollPosition { offset, maximum })
    }

    fn observed(&mut self, record: Observation, value: &[u8], writes: &mut Vec<Write>) -> Verdict {
        use exact_scene::{Observed, Phase};
        let scene = self.scene.snapshot();
        if record.revision != scene.header.revision
            || self.publication.recovering()
            || !scene
                .item(record.node)
                .is_some_and(|item| item.node.generation == record.node_generation)
        {
            return Verdict::Dropped;
        }
        let Ok(text) = exact_engine_host::observation_text(record, value) else {
            return Verdict::Dropped;
        };
        match (Observed::of(record.kind), Phase::of(record.phase)) {
            (Some(Observed::Focus), Some(_))
            | (Some(Observed::Navigation | Observed::Scroll), Some(Phase::Cancelled)) => {
                Verdict::Accepted
            }
            // A completed back navigation the platform performed.
            (Some(Observed::Navigation), Some(Phase::Completed)) if self.plan.router.is_some() => {
                self.back(writes)
            }
            (Some(Observed::Navigation), Some(_)) => Verdict::Accepted,
            (Some(Observed::Scroll), Some(_)) => {
                let offset = text.parse::<f64>().ok().filter(|n| n.is_finite());
                offset
                    .and_then(|n| self.scroll(record.node, ScrollMotion::Offset(n)).ok())
                    .map_or(Verdict::Dropped, |_| Verdict::Accepted)
            }
            _ => Verdict::Dropped,
        }
    }
}

fn secure(site: exact_core_plan::Site<'_>) -> bool {
    site.control
        .is_some_and(|c| c.eq_ignore_ascii_case("password"))
}
