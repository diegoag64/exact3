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
}
impl ImageScene {
    pub fn new(session: u64) -> Result<Self, String> {
        Ok(Self {
            producer: scene::Producer::new(session, 1)?,
            session,
            flight: false,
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
            let facts = scene::Facts {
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
            };
            self.producer.publish(kernel, &facts)
        })??;
        self.flight = revision.is_some();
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
        let target = scene::Target::new(t.revision, t.node, t.generation);
        if self.producer.snapshot().resolve(&target).is_err() {
            return false;
        }
        engine
            .image_read(|kernel, _, _| {
                let shared = engine.scene_facts();
                #[cfg(exact_vectors)]
                let vector_site = |id| engine.vector_site(id);
                let facts = scene::Facts {
                    visits: shared.visits,
                    routes: shared.routes,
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
                let current = scene::walk(kernel, &facts)
                    .and_then(|t| scene::Producer::new(self.session, 1)?.next(t));
                let mut snapshot = scene::Snapshot::default();
                current.ok().flatten().is_some_and(|r| {
                    snapshot.apply(&r).is_ok()
                        && snapshot
                            .resolve(&scene::Target::new(0, t.node, t.generation))
                            .is_ok()
                })
            })
            .unwrap_or(false)
    }
    /// `SEED` is 0 in a product; [`SEED_DUPLICATE`] and [`SEED_KEEP_CLEARED`] are the refused
    /// implementations the acceptance tests run through this same path.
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
                    // An empty source reports absence, with zero dimensions.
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
                    // A conflict is refused before unchanged dimensions are filtered out.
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
