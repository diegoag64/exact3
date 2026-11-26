use super::*;
#[cfg(exact_native)]
use exact_engine_interim::LifecycleDialogs;
use exact_engine_interim::{Lifecycle, LifecycleCore, LifecyclePublisher};

/// The image publisher held by a session that selects lifecycle input.
pub struct ImageLifecycle {
    scene: ScopedImageScene,
    access: Option<scene::Access>,
}

impl ImageScene {
    /// Select lifecycle dispatch with the same companion used for publication.
    pub fn with_lifecycle<E: LifecycleCore>(
        self,
        mut engine: E,
        access: Option<scene::Access>,
    ) -> Result<Lifecycle<E, ImageLifecycle>, String> {
        let core = engine.core();
        let session = self.session();
        core.check_image_publication(session)?;
        let mut scene = self.scope_sizes();
        #[cfg(exact_native)]
        let generation = {
            scene.select_dialogs(core)?;
            scene.producer.inner.generation()
        };
        #[cfg(not(exact_native))]
        let generation = 1;
        scene.owner = Some(core.claim_image_publication(session, generation)?);
        Ok(Lifecycle::with_publisher(
            engine,
            ImageLifecycle { scene, access },
        ))
    }
}

impl<S: Answering> Imaged<S>
where
    Interim<S>: Engine,
{
    /// Move the image engine and its publication claim into the lifecycle receiver.
    pub fn with_lifecycle(self) -> Lifecycle<Interim<S>, ImageLifecycle> {
        Lifecycle::with_publisher(
            self.engine,
            ImageLifecycle {
                scene: self.scene,
                access: None,
            },
        )
    }
}

impl<E: LifecycleCore> LifecyclePublisher<E> for ImageLifecycle {
    type Publication = scene::Revision;
    const SCOPED_INPUT: bool = true;

    fn run(&mut self, engine: &mut E) -> Verdict {
        #[cfg(not(exact_native))]
        return engine.core().run_lifecycle_image(1);
        #[cfg(exact_native)]
        {
            let image = &self.scene;
            engine.core().run_published_image_input(
                &image.scene,
                |engine, record, value| image.admit_navigation(engine, record, value),
                |record| {
                    let mut completed = image.completed_navigation.borrow_mut();
                    if completed.0 != record.revision {
                        *completed = (record.revision, Default::default());
                    }
                    completed.1.insert(record.interaction);
                },
            )
        }
    }

    fn take(&mut self, engine: &mut E) -> Result<Option<scene::Revision>, String> {
        let revision = self.scene.take_with_access(engine.core(), self.access)?;
        #[cfg(exact_native)]
        if let Some(owner) = &self.scene.owner {
            owner.renew(self.scene.producer.inner.generation());
        }
        Ok(revision)
    }

    fn acknowledge(&mut self, _: &mut E, shown: Acknowledgement) -> Verdict {
        self.scene.acknowledge(shown)
    }

    fn refuse(&mut self, _: &mut E, shown: Acknowledgement) -> Verdict {
        self.scene.refuse(shown)
    }
}

#[cfg(exact_native)]
impl<E: LifecycleCore> LifecycleDialogs<E> for ImageLifecycle {
    fn acknowledge_dialogs(
        &mut self,
        engine: &mut E,
        shown: Acknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        self.scene.acknowledge_dialogs(engine.core(), shown)
    }

    fn set_presented_dialogs(&mut self, engine: &mut E, open: &[Node]) {
        self.scene.set_presented_dialogs(engine.core(), open)
    }
}
