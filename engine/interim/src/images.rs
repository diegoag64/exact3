//! The optional image publication and observation path; the core engine holds none of it.
use exact_engine_api::*;
use exact_engine_interim::{Answering, Declared, Interim};
use exact_image_api::*;
use exact_scene_images as scene;
use std::collections::BTreeMap;

#[doc(hidden)]
pub const SEED_DUPLICATE: u8 = 1;
#[doc(hidden)]
pub const SEED_KEEP_CLEARED: u8 = 2;

pub struct ImageScene {
    pub producer: scene::Producer,
    session: u64,
    flight: bool,
    #[cfg(feature = "reports")]
    access: Option<scene::Access>,
}
impl ImageScene {
    pub fn new(session: u64) -> Result<Self, String> {
        Ok(Self {
            producer: scene::Producer::new(session, 1)?,
            session,
            flight: false,
            #[cfg(feature = "reports")]
            access: None,
        })
    }
    pub fn take<S: Answering>(
        &mut self,
        engine: &mut Interim<S>,
    ) -> Result<Option<scene::Revision>, String> {
        self.take_with_access(engine, None)
    }
    /// Publish accessibility state only when the host's registry selects its reader.
    pub fn take_with_access<S: Answering>(
        &mut self,
        engine: &mut Interim<S>,
        access: Option<scene::Access>,
    ) -> Result<Option<scene::Revision>, String> {
        if self.flight {
            return Ok(None);
        }
        let revision = engine.image_scene(|kernel, engine| {
            let shared = engine.scene_facts();
            #[cfg(exact_native)]
            let pressed = engine.native_pressed();
            #[cfg(exact_vectors)]
            let vector_site = |id| engine.vector_site(id);
            #[cfg(exact_native)]
            let input_flags = engine.native_input_flags();
            let facts = scene::Facts {
                visits: shared.visits,
                routes: shared.routes,
                access,
                #[cfg(exact_native)]
                input_flags: input_flags
                    .as_ref()
                    .map(|read| read as &scene::InputFlags<'_>),
                #[cfg(exact_vectors)]
                vector_site: Some(&vector_site),
                #[cfg(exact_native)]
                pressed: Some(&|id| pressed.contains(&id)),
                #[cfg(exact_native)]
                presented: shared.presented.map(|s| scene::PresentedStack {
                    route: s.route,
                    visits: s.visits,
                    roots: s.roots,
                }),
                ..scene::Facts::default()
            };
            self.producer.publish(kernel, &facts)
        })??;
        self.flight = revision.is_some();
        #[cfg(feature = "reports")]
        if self.flight {
            self.access = access;
        }
        Ok(revision)
    }
    pub fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        if a.session != self.session {
            return Verdict::WrongSession;
        }
        if a.generation != 1 {
            return Verdict::StaleGeneration;
        }
        let ack = scene::Acknowledgement::new(a.session, a.revision, a.generation);
        if self.producer.acknowledge(&ack).is_err() {
            return Verdict::OutOfOrder;
        }
        self.flight = false;
        Verdict::Accepted
    }
    pub fn refuse(&mut self, a: Acknowledgement) -> Verdict {
        if !self.flight
            || a.session != self.session
            || a.generation != 1
            || a.revision != self.producer.snapshot().header.revision
        {
            return Verdict::OutOfOrder;
        }
        self.producer.refused();
        self.flight = false;
        Verdict::Accepted
    }
    pub fn target<S: Answering>(&self, engine: &Interim<S>, t: exact_scene::Target) -> bool {
        self.target_with(
            engine,
            t,
            #[cfg(exact_native)]
            false,
        )
    }
    #[cfg_attr(exact_native, inline(never))]
    fn target_with<S: Answering>(
        &self,
        engine: &Interim<S>,
        t: exact_scene::Target,
        #[cfg(exact_native)] control: bool,
    ) -> bool {
        let target = scene::Target::new(t.revision, t.node, t.generation);
        let shown = self.producer.snapshot();
        #[cfg(exact_native)]
        let accepted = accepts_target(shown, &target, control);
        #[cfg(not(exact_native))]
        let accepted = shown.resolve(&target).is_ok();
        if !accepted {
            return false;
        }
        engine
            .image_read(|kernel, _, _| {
                let shared = engine.scene_facts();
                #[cfg(exact_vectors)]
                let vector_site = |id| engine.vector_site(id);
                #[cfg(exact_native)]
                let pressed = S::CAPTURES_SHOWN.then(|| engine.native_pressed());
                #[cfg(exact_native)]
                let is_pressed = |id| pressed.as_ref().is_some_and(|nodes| nodes.contains(&id));
                let facts = scene::Facts {
                    visits: shared.visits,
                    routes: shared.routes,
                    #[cfg(exact_native)]
                    pressed: S::CAPTURES_SHOWN.then_some::<&dyn Fn(u32) -> bool>(&is_pressed),
                    #[cfg(exact_native)]
                    presented: shared.presented.map(|s| scene::PresentedStack {
                        route: s.route,
                        visits: s.visits,
                        roots: s.roots,
                    }),
                    #[cfg(exact_vectors)]
                    vector_site: Some(&vector_site),
                    ..scene::Facts::default()
                };
                live_target(
                    kernel,
                    &facts,
                    self.session,
                    t,
                    #[cfg(exact_native)]
                    control,
                )
            })
            .unwrap_or(false)
    }

    /// `SEED` is 0 in a product. The acceptance tests run `SEED_DUPLICATE` and
    /// `SEED_KEEP_CLEARED` through the same path.
    pub fn sizes<S: Answering, const SEED: u8>(
        &self,
        engine: &mut Interim<S>,
        sizes: &[ImageSize],
    ) -> Verdict {
        let held = self.producer.snapshot();
        let mut changes = BTreeMap::new();
        let mut seen = BTreeMap::new();
        let mut stale = false;
        let validation = engine
            .image_read(|kernel, _, _| {
                for size in sizes {
                    if size.session != self.session {
                        return Verdict::WrongSession;
                    }
                    // An empty source clears the dimensions.
                    let present = !size.source.is_empty();
                    let measured = if present {
                        [size.width, size.height]
                            .iter()
                            .all(|n| n.is_finite() && *n > 0.)
                    } else {
                        (size.width, size.height) == (0., 0.)
                    };
                    if !measured {
                        return Verdict::AppRefused;
                    }
                    let Some(node) = kernel.node(size.node) else {
                        stale = true;
                        continue;
                    };
                    let row = held.row::<scene::ImageSource>(size.node);
                    let current = node.props.str(exact_kernel::PropId::ImageSource);
                    let current = current.map(|s| {
                        s.strip_prefix("symbol:")
                            .map_or(s, exact_kernel::apple_symbol_name)
                    });
                    let shown = if present {
                        row.is_some_and(|(_, s)| *s == size.source)
                            && current == Some(size.source.as_str())
                    } else {
                        row.is_none_or(|(_, s)| s.is_empty()) && current.is_none_or(str::is_empty)
                    };
                    if node.node_type != exact_kernel::NodeType::Image
                        || node.key.generation != size.generation
                        || size.revision == 0
                        || size.revision > held.header.revision
                        || held
                            .item(size.node)
                            .is_none_or(|n| n.node.generation != size.generation)
                        || !shown
                    {
                        stale = true;
                        continue;
                    }
                    let dimensions = present.then_some((size.width, size.height));
                    // Check conflicts even for unchanged dimensions.
                    if seen
                        .insert(size.node, dimensions)
                        .is_some_and(|old| old != dimensions)
                    {
                        return Verdict::AppRefused;
                    }
                    if SEED == SEED_DUPLICATE
                        || kernel.arena().intrinsic(node.key.index) != dimensions
                    {
                        changes.insert(size.node, dimensions);
                    }
                }
                Verdict::Accepted
            })
            .unwrap_or(Verdict::Ended);
        if validation != Verdict::Accepted {
            return validation;
        }
        if changes.is_empty() {
            return if stale {
                Verdict::Dropped
            } else {
                Verdict::Idle
            };
        }
        let first = sizes
            .iter()
            .find(|s| changes.contains_key(&s.node))
            .expect("changed image size");
        let value = serde_json::to_vec(sizes).expect("finite image dimensions serialize");
        let record = Observation {
            session: self.session,
            revision: first.revision,
            generation: 1,
            node: first.node,
            node_generation: first.generation,
            kind: scene::Observed::NaturalSize as u32,
            phase: scene::Phase::Completed as u32,
            value_count: value.len() as u32,
            ..Observation::default()
        };
        engine.image_turn(Cause::Event(Event::Observed { record, value }), |kernel| {
            for (node, dimensions) in changes {
                if SEED == SEED_KEEP_CLEARED && dimensions.is_none() {
                    continue;
                }
                if kernel.set_intrinsic_size(node, dimensions).is_err() {
                    return Verdict::AppRefused;
                }
            }
            Verdict::Accepted
        })
    }
}

/// A hostless image host drives the same companion that the Apple session selects.
pub struct Imaged<S: Answering = Declared> {
    pub engine: Interim<S>,
    pub scene: ImageScene,
}
impl<S: Answering> Imaged<S> {
    pub fn new(engine: Interim<S>, session: u64) -> Result<Self, String> {
        Ok(Self {
            engine,
            scene: ImageScene::new(session)?,
        })
    }
    pub fn take_revision(&mut self) -> Result<Option<scene::Revision>, String> {
        self.scene.take(&mut self.engine)
    }
    pub fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        self.scene.acknowledge(a)
    }
    #[doc(hidden)]
    pub fn seed_duplicate_size(&mut self, sizes: &[ImageSize]) -> Verdict {
        self.scene
            .sizes::<S, SEED_DUPLICATE>(&mut self.engine, sizes)
    }
    #[doc(hidden)]
    pub fn seed_kept_clear(&mut self, sizes: &[ImageSize]) -> Verdict {
        self.scene
            .sizes::<S, SEED_KEEP_CLEARED>(&mut self.engine, sizes)
    }
}
impl<S: Answering> ImageObservations for Imaged<S> {
    fn image_sizes(&mut self, sizes: &[ImageSize]) -> Verdict {
        self.scene.sizes::<S, 0>(&mut self.engine, sizes)
    }
}
impl<S: Answering> std::ops::Deref for Imaged<S> {
    type Target = Interim<S>;
    fn deref(&self) -> &Self::Target {
        &self.engine
    }
}
impl<S: Answering> std::ops::DerefMut for Imaged<S> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.engine
    }
}

#[cfg(feature = "reports")]
impl ImageScene {
    /// Resolve a report using the publisher that stamped it.
    pub fn scroll_target<S: Answering, const ALLOW_OLD: bool>(
        &self,
        engine: &Interim<S>,
        target: exact_scene::Target,
    ) -> Result<bool, String> {
        let shown = self.producer.snapshot();
        // Use the same stamp rule as Host::observed, with this publisher's own revision.
        if !(target.revision == shown.header.revision
            || ALLOW_OLD && target.revision != 0 && target.revision < shown.header.revision)
            || shown.inert(target.node)
            || !shown.item(target.node).is_some_and(|item| {
                item.node.generation == target.generation
                    && item.node.flags & scene::flag::SCROLLS != 0
            })
        {
            return Ok(false);
        }
        engine
            .image_read(|kernel, _, _| {
                let live = with_facts(engine, self.access, |facts| scene::walk(kernel, facts))?;
                // Earlier input can change the scene before the host takes its next revision.
                Ok(ALLOW_OLD || live == shown.tables())
            })
            .unwrap_or(Ok(false))
    }
}

#[cfg(feature = "reports")]
fn with_facts<S: Answering, R>(
    engine: &Interim<S>,
    access: Option<scene::Access>,
    read: impl FnOnce(&scene::Facts<'_>) -> R,
) -> R {
    let shared = engine.scene_facts();
    #[cfg(exact_native)]
    let pressed = engine.native_pressed();
    #[cfg(exact_vectors)]
    let vector_site = |id| engine.vector_site(id);
    #[cfg(exact_native)]
    let input_flags = engine.native_input_flags();
    read(&scene::Facts {
        #[cfg(exact_native)]
        input_flags: input_flags
            .as_ref()
            .map(|read| read as &scene::InputFlags<'_>),
        visits: shared.visits,
        routes: shared.routes,
        access,
        #[cfg(exact_vectors)]
        vector_site: Some(&vector_site),
        #[cfg(exact_native)]
        pressed: Some(&|id| pressed.contains(&id)),
        #[cfg(exact_native)]
        presented: shared.presented.map(|s| scene::PresentedStack {
            route: s.route,
            visits: s.visits,
            roots: s.roots,
        }),
        ..scene::Facts::default()
    })
}

impl ImageScene {
    /// Run the next captured input against the image publication that supplied its target.
    pub fn dispatch_shown<S: exact_engine_interim::CapturesShown>(
        &self,
        engine: &mut Interim<S>,
        identity: ShownIdentity,
        target: exact_scene::Target,
        input: Event,
    ) -> Verdict {
        if identity.construction.session != self.session {
            return Verdict::WrongSession;
        }
        #[cfg(exact_native)]
        let control = matches!(
            input,
            Event::Native { kind, .. } if kind != exact_scene::NativeEvent::Activate
        );
        #[cfg(exact_native)]
        let reader =
            matches!(&input, Event::Native { kind, .. } if engine.native_reader_selected(*kind));
        engine.dispatch_published_shown(identity, target, input, |engine, target| {
            #[cfg(exact_native)]
            {
                if reader {
                    let shown = self.producer.snapshot();
                    let companion =
                        scene::Target::new(target.revision, target.node, target.generation);
                    let facts = engine.scene_facts();
                    let presented = facts.presented.map(|p| scene::PresentedStack {
                        route: p.route,
                        visits: p.visits,
                        roots: p.roots,
                    });
                    if engine.image_read(|kernel, visits, _| {
                        shown.reader_visits_match(kernel, visits, presented)
                    }) == Some(true)
                    {
                        return accepts_target(shown, &companion, true);
                    }
                }
                self.target_with(engine, target, control)
            }
            #[cfg(not(exact_native))]
            self.target(engine, target)
        })
    }
}

// Share the live projection across both predicates in a native image product.
#[inline(always)]
fn live_target(
    kernel: &exact_kernel::Kernel,
    facts: &scene::Facts<'_>,
    session: u64,
    target: exact_scene::Target,
    #[cfg(exact_native)] control: bool,
) -> bool {
    let current =
        scene::walk(kernel, facts).and_then(|t| scene::Producer::new(session, 1)?.next(t));
    let mut snapshot = scene::Snapshot::default();
    current.ok().flatten().is_some_and(|r| {
        if snapshot.apply(&r).is_err() {
            return false;
        }
        let target = scene::Target::new(0, target.node, target.generation);
        #[cfg(exact_native)]
        {
            accepts_target(&snapshot, &target, control)
        }
        #[cfg(not(exact_native))]
        snapshot.resolve(&target).is_ok()
    })
}

#[cfg(exact_native)]
fn accepts_target(snapshot: &scene::Snapshot, target: &scene::Target, control: bool) -> bool {
    if control {
        let Some(item) = snapshot.item(target.node) else {
            return false;
        };
        if item.node.flags & (scene::flag::PRESSABLE | scene::flag::EDITABLE) == 0 {
            return target.revision <= snapshot.header.revision
                && item.node.generation == target.generation
                && item.node.flags & scene::flag::DISABLED == 0
                && !snapshot.inert(target.node);
        }
    }
    snapshot.resolve(target).is_ok()
}
