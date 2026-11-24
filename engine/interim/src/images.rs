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

/// The report certificate and the in-flight flag belong to this producer.
pub struct ImageProducer {
    inner: scene::Producer,
    flight: bool,
    #[cfg(any(feature = "reports", debug_assertions))]
    proof: std::cell::OnceCell<std::rc::Rc<()>>,
}

impl From<scene::Producer> for ImageProducer {
    fn from(inner: scene::Producer) -> Self {
        Self {
            inner,
            flight: false,
            #[cfg(any(feature = "reports", debug_assertions))]
            proof: Default::default(),
        }
    }
}

impl ImageProducer {
    pub fn snapshot(&self) -> &scene::Snapshot {
        self.inner.snapshot()
    }
}

pub struct ImageScene {
    pub producer: ImageProducer,
    session: u64,
    #[cfg(debug_assertions)]
    pub work: std::cell::Cell<[usize; 3]>,
    #[cfg(debug_assertions)]
    pub table_clones: std::cell::Cell<usize>,
    #[cfg(debug_assertions)]
    pub receipt_publishes: std::cell::Cell<usize>,
    #[cfg(debug_assertions)]
    pub seed_skip_report_advance: bool,
    #[cfg(debug_assertions)]
    pub seed_omit: Option<StampMember>,
    access: Option<scene::Access>,
    #[cfg(any(feature = "reports", debug_assertions))]
    settled: std::cell::RefCell<Option<Settled>>,
}
impl ImageScene {
    pub fn new(session: u64) -> Result<Self, String> {
        Ok(Self {
            producer: scene::Producer::new(session, 1)?.into(),
            session,
            #[cfg(debug_assertions)]
            work: Default::default(),
            #[cfg(debug_assertions)]
            table_clones: Default::default(),
            #[cfg(debug_assertions)]
            receipt_publishes: Default::default(),
            #[cfg(debug_assertions)]
            seed_skip_report_advance: false,
            #[cfg(debug_assertions)]
            seed_omit: None,
            access: None,
            #[cfg(any(feature = "reports", debug_assertions))]
            settled: Default::default(),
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
        self.take_checked::<S, true>(engine, access)
    }

    /// Run the same publisher with the report shortcut disabled.
    #[doc(hidden)]
    pub fn take_checked<S: Answering, const STAMP: bool>(
        &mut self,
        engine: &mut Interim<S>,
        access: Option<scene::Access>,
    ) -> Result<Option<scene::Revision>, String> {
        if self.producer.flight {
            return Ok(None);
        }
        #[cfg(any(feature = "reports", debug_assertions))]
        let report = STAMP && self.settled.get_mut().is_some();
        let access_changed = !same_access(self.access, access);
        let reader_changed = access_changed;
        #[cfg(debug_assertions)]
        let reader_changed = reader_changed && self.seed_omit != Some(StampMember::Access);
        #[cfg(not(any(feature = "reports", debug_assertions)))]
        let report = false;
        let take = |kernel: &exact_kernel::Kernel, engine: &Interim<S>| {
            #[cfg(any(feature = "reports", debug_assertions))]
            if let Some(settled) = self.settled.get_mut() {
                if STAMP
                    && settled.matches(
                        kernel,
                        engine,
                        access,
                        &self.producer,
                        #[cfg(debug_assertions)]
                        self.seed_omit,
                    )
                {
                    settled.turn = engine.scroll_publication_inputs().1;
                    return Ok(None);
                }
            }
            let shared = engine.scene_facts();
            #[cfg(exact_native)]
            let pressed = engine.native_pressed();
            #[cfg(exact_vectors)]
            let vector_site = |id| engine.vector_site(id);
            #[cfg(exact_native)]
            let input_flags = engine.native_input_flags();
            let facts = scene::Facts {
                #[cfg(debug_assertions)]
                work: Some(&self.work),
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
            #[cfg(debug_assertions)]
            self.receipt_publishes.update(|n| n + 1);
            if reader_changed {
                return self.producer.inner.publish_reader_change(kernel, &facts);
            }
            self.producer.inner.publish(kernel, &facts)
        };
        let revision = if report {
            engine.image_report_scene(take)
        } else {
            engine.image_scene(take)
        }??;
        self.producer.flight = revision.is_some();
        self.access = access;
        #[cfg(exact_native)]
        engine.field_publication_taken();
        #[cfg(any(feature = "reports", debug_assertions))]
        if self.producer.flight || access_changed {
            *self.settled.get_mut() = None;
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
        if self.producer.inner.acknowledge(&ack).is_err() {
            return Verdict::OutOfOrder;
        }
        if a.revision == self.producer.snapshot().header.revision {
            self.producer.flight = false;
        }
        Verdict::Accepted
    }
    pub fn refuse(&mut self, a: Acknowledgement) -> Verdict {
        if !self.producer.flight
            || a.session != self.session
            || a.generation != 1
            || a.revision != self.producer.snapshot().header.revision
        {
            return Verdict::OutOfOrder;
        }
        self.producer.inner.refused();
        #[cfg(any(feature = "reports", debug_assertions))]
        {
            *self.settled.get_mut() = None;
        }
        self.producer.flight = false;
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
                    #[cfg(debug_assertions)]
                    work: Some(&self.work),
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

    /// Add construction identity for a carrier that can return it with size reports.
    pub fn scope_sizes(self) -> ScopedImageScene {
        ScopedImageScene {
            scene: self,
            scope: ImageSizeScope(std::sync::Arc::new(())),
            #[cfg(debug_assertions)]
            size_scope_reads: Default::default(),
        }
    }
}

/// Issuing image scene, retained with the measurements from its publication.
#[derive(Clone)]
pub struct ImageSizeScope(std::sync::Arc<()>);

/// An image publisher whose delayed size reports carry construction identity.
pub struct ScopedImageScene {
    scene: ImageScene,
    scope: ImageSizeScope,
    #[cfg(debug_assertions)]
    size_scope_reads: std::cell::Cell<usize>,
}

impl ScopedImageScene {
    /// Capture with the published revision before requesting its image measurements.
    pub fn size_scope(&self) -> ImageSizeScope {
        self.scope.clone()
    }

    /// Admit the issuing scene before consulting any report or changing dimensions.
    pub fn sizes<S: Answering>(
        &self,
        engine: &mut Interim<S>,
        scope: &ImageSizeScope,
        sizes: &[ImageSize],
    ) -> Verdict {
        if !self.admits_size_scope(scope) {
            return Verdict::StaleGeneration;
        }
        self.scene.sizes::<S, 0>(engine, sizes)
    }

    fn admits_size_scope(&self, scope: &ImageSizeScope) -> bool {
        #[cfg(debug_assertions)]
        self.size_scope_reads.set(self.size_scope_reads.get() + 1);
        std::sync::Arc::ptr_eq(&self.scope.0, &scope.0)
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn take_size_scope_reads(&self) -> usize {
        self.size_scope_reads.take()
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed_second_size_scope_read<S: Answering>(
        &self,
        engine: &mut Interim<S>,
        scope: &ImageSizeScope,
        sizes: &[ImageSize],
    ) -> Verdict {
        std::hint::black_box(self.admits_size_scope(scope));
        self.sizes(engine, scope, sizes)
    }
}

impl std::ops::Deref for ScopedImageScene {
    type Target = ImageScene;
    fn deref(&self) -> &Self::Target {
        &self.scene
    }
}

impl std::ops::DerefMut for ScopedImageScene {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.scene
    }
}

/// A hostless image host drives the same companion that the Apple session selects.
pub struct Imaged<S: Answering = Declared> {
    pub engine: Interim<S>,
    pub scene: ScopedImageScene,
}
impl<S: Answering> Imaged<S> {
    pub fn new(engine: Interim<S>, session: u64) -> Result<Self, String> {
        Ok(Self {
            engine,
            scene: ImageScene::new(session)?.scope_sizes(),
        })
    }
    pub fn take_revision(&mut self) -> Result<Option<scene::Revision>, String> {
        self.scene.take(&mut self.engine)
    }
    pub fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        self.scene.acknowledge(a)
    }
    pub fn image_sizes_scoped(&mut self, scope: &ImageSizeScope, sizes: &[ImageSize]) -> Verdict {
        self.scene.sizes(&mut self.engine, scope, sizes)
    }
    #[doc(hidden)]
    pub fn seed_duplicate_size(&mut self, sizes: &[ImageSize]) -> Verdict {
        self.scene
            .scene
            .sizes::<S, SEED_DUPLICATE>(&mut self.engine, sizes)
    }
    #[doc(hidden)]
    pub fn seed_kept_clear(&mut self, sizes: &[ImageSize]) -> Verdict {
        self.scene
            .scene
            .sizes::<S, SEED_KEEP_CLEARED>(&mut self.engine, sizes)
    }
}
#[cfg(exact_native)]
impl<S: Answering> Imaged<S>
where
    Interim<S>: Engine,
{
    pub fn run(&mut self) -> Verdict {
        self.engine
            .run_published_submit(&*self.scene)
            .unwrap_or_else(|| self.engine.run())
    }
}

impl<S: Answering> ImageObservations for Imaged<S> {
    fn image_sizes(&mut self, sizes: &[ImageSize]) -> Verdict {
        self.scene.scene.sizes::<S, 0>(&mut self.engine, sizes)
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

#[cfg(any(feature = "reports", debug_assertions))]
struct Settled {
    producer: std::rc::Rc<()>,
    kernel_owner: std::sync::Arc<()>,
    text_revision: u64,
    kernel: (u64, u64, u64),
    layout: u64,
    env: exact_kernel::Env,
    viewport: Viewport,
    turn: usize,
    route: Option<exact_engine_interim::ScrollRouterValue>,
    access: Option<scene::Access>,
    #[cfg(exact_native)]
    hover: Option<Node>,
    #[cfg(exact_native)]
    input: (bool, bool),
}

#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum StampMember {
    Producer,
    KernelOwner,
    Turn,
    Incarnation,
    Epoch,
    LayoutPass,
    Publication,
    Environment,
    Viewport,
    Font,
    Router,
    Access,
    #[cfg(exact_native)]
    Field,
    #[cfg(exact_native)]
    Hover,
}

fn same_access(a: Option<scene::Access>, b: Option<scene::Access>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => std::ptr::fn_addr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

#[cfg(any(feature = "reports", debug_assertions))]
impl Settled {
    fn capture<S: Answering>(
        kernel: &exact_kernel::Kernel,
        engine: &Interim<S>,
        access: Option<scene::Access>,
        producer: &ImageProducer,
    ) -> Self {
        let (viewport, turn, _) = engine.scroll_publication_inputs();
        let (kernel_owner, text_revision) = kernel.arena().allocation_stamp();
        #[cfg(exact_native)]
        let hover = engine.scroll_hover_witness();
        Self {
            producer: producer.proof.get_or_init(Default::default).clone(),
            kernel_owner: kernel_owner.clone(),
            text_revision,
            kernel: kernel.layout_stamp(),
            layout: kernel.publication_serial(),
            env: kernel.env(),
            viewport,
            turn,
            route: engine.scroll_router_value().cloned(),
            access,
            #[cfg(exact_native)]
            hover,
            #[cfg(exact_native)]
            input: engine.scroll_input_policy(hover),
        }
    }

    fn matches<S: Answering>(
        &self,
        kernel: &exact_kernel::Kernel,
        engine: &Interim<S>,
        access: Option<scene::Access>,
        producer: &ImageProducer,
        #[cfg(debug_assertions)] omit: Option<StampMember>,
    ) -> bool {
        #[cfg(debug_assertions)]
        macro_rules! same {
            ($member:ident, $equal:expr) => {
                omit == Some(StampMember::$member) || $equal
            };
        }
        #[cfg(not(debug_assertions))]
        macro_rules! same {
            ($member:ident, $equal:expr) => {
                $equal
            };
        }
        let (viewport, turn, scroll) = engine.scroll_publication_inputs();
        let (incarnation, epoch, pass) = kernel.layout_stamp();
        let (kernel_owner, text_revision) = kernel.arena().allocation_stamp();
        // Press and vector sites follow the view's allocated plan site. Rebinding
        // can keep it only at the same site. Router facts share one retained value.
        let routes_match = || match (&self.route, engine.scroll_router_value()) {
            (Some(a), Some(b)) => exact_engine_interim::ScrollRouterValue::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        #[cfg(exact_native)]
        let input_matches = || {
            let (field, hover) = engine.scroll_input_policy(self.hover);
            (same!(Field, self.input.0 == field)) && (same!(Hover, self.input.1 == hover))
        };
        #[cfg(not(exact_native))]
        let input_matches = || true;
        (same!(
            Producer,
            producer
                .proof
                .get()
                .is_some_and(|proof| std::rc::Rc::ptr_eq(proof, &self.producer))
        )) && (same!(
            Turn,
            turn == self.turn || scroll && turn.checked_sub(1) == Some(self.turn)
        )) && (same!(Incarnation, self.kernel.0 == incarnation))
            && (same!(Epoch, self.kernel.1 == epoch))
            && (same!(LayoutPass, self.kernel.2 == pass))
            && (same!(Publication, self.layout == kernel.publication_serial()))
            && (same!(Environment, &self.env == kernel.arena().env()))
            && (same!(
                Viewport,
                self.viewport.width == viewport.width && self.viewport.height == viewport.height
            ))
            && (same!(Font, self.viewport.font == viewport.font))
            && (same!(Router, routes_match()))
            && (same!(Access, same_access(self.access, access)))
            && input_matches()
            && (same!(
                KernelOwner,
                std::sync::Arc::ptr_eq(kernel_owner, &self.kernel_owner)
                    && text_revision == self.text_revision
            ))
    }
}

impl ImageScene {
    /// Resolve a report using the publisher that stamped it.
    pub fn scroll_target<S: Answering, const ALLOW_OLD: bool>(
        &self,
        engine: &Interim<S>,
        target: exact_scene::Target,
    ) -> Result<bool, String> {
        self.scroll_target_checked::<S, ALLOW_OLD, true>(engine, target)
    }

    #[doc(hidden)]
    pub fn scroll_target_checked<S: Answering, const ALLOW_OLD: bool, const STAMP: bool>(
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
                #[cfg(any(feature = "reports", debug_assertions))]
                if STAMP && !ALLOW_OLD {
                    if let Some(settled) = self.settled.borrow_mut().as_mut() {
                        if settled.matches(
                            kernel,
                            engine,
                            self.access,
                            &self.producer,
                            #[cfg(debug_assertions)]
                            self.seed_omit,
                        ) {
                            // Advance over the completed report before admitting the next one.
                            #[cfg(debug_assertions)]
                            let advance = !self.seed_skip_report_advance;
                            #[cfg(not(debug_assertions))]
                            let advance = true;
                            if advance {
                                settled.turn = engine.scroll_publication_inputs().1;
                            }
                            return Ok(true);
                        }
                    }
                }
                let access = self.access;
                let live = with_facts(engine, access, |facts| {
                    #[cfg(debug_assertions)]
                    let facts = &scene::Facts {
                        work: Some(&self.work),
                        ..*facts
                    };
                    scene::walk(kernel, facts)
                })?;
                if ALLOW_OLD {
                    return Ok(true);
                }
                #[cfg(debug_assertions)]
                self.table_clones.update(|n| n + 1);
                // A receipt projection may differ from the live scene. Only a report
                // that reaches the full comparison can establish their equality.
                let matches = live == shown.tables();
                #[cfg(any(feature = "reports", debug_assertions))]
                if STAMP
                    && matches
                    && access.is_none_or(|a| same_access(Some(a), Some(scene::access::read)))
                {
                    self.settled.replace(Some(Settled::capture(
                        kernel,
                        engine,
                        access,
                        &self.producer,
                    )));
                }
                Ok(matches)
            })
            .unwrap_or(Ok(false))
    }
}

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
        #[cfg(exact_native)]
        return engine.dispatch_companion_input(
            identity,
            target,
            input,
            |engine, target| {
                if reader {
                    return self.reader_target(engine, target);
                }
                self.target_with(engine, target, control)
            },
            self,
        );
        #[cfg(not(exact_native))]
        engine.dispatch_published_shown(identity, target, input, |engine, target| {
            self.target(engine, target)
        })
    }

    #[cfg(exact_native)]
    #[inline(never)]
    fn reader_target<S: Answering>(
        &self,
        engine: &Interim<S>,
        target: exact_scene::Target,
    ) -> bool {
        let shown = self.producer.snapshot();
        let companion = scene::Target::new(target.revision, target.node, target.generation);
        let facts = engine.scene_facts();
        let presented = facts.presented.map(|p| scene::PresentedStack {
            route: p.route,
            visits: p.visits,
            roots: p.roots,
        });
        if engine
            .image_read(|kernel, visits, _| shown.reader_visits_match(kernel, visits, presented))
            == Some(true)
        {
            return accepts_target(shown, &companion, true);
        }
        self.target_with(engine, target, true)
    }
}

#[cfg(exact_native)]
impl<S: Answering> exact_engine_interim::CompanionInput<S> for ImageScene {
    fn admits(&self, engine: &Interim<S>, target: exact_scene::Target, required: u32) -> bool {
        self.producer
            .snapshot()
            .item(target.node)
            .is_some_and(|item| item.node.flags & required == required)
            && self.reader_target(engine, target)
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
