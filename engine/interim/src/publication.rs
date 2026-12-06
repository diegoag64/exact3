//! Admission at an image or drawing wrapper's publication door.
use super::*;
use std::{
    cell::Cell,
    rc::{Rc, Weak},
};

/// The engine or the construction of the wrapper that issued a revision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Publisher {
    #[default]
    Ordinary,
    Image(u32),
    #[cfg(exact_canvas_draw)]
    Canvas,
}

impl Publisher {
    fn admits_input(self, publisher: Self, seeded: bool) -> bool {
        self == publisher
            || seeded
            // A standalone image proves its own identity at its input door.
            || (self == Self::Ordinary && matches!(publisher, Self::Image(_)))
    }
}

pub(super) trait PublicationClaim {
    fn owner(&self) -> Publisher;
    fn admits_scene(&self, publisher: Publisher, seeded: bool) -> bool;
    fn admit_input(
        &self,
        publisher: Publisher,
        queued: &VecDeque<Event>,
        seeded: bool,
    ) -> Option<Publisher>;
    fn admit_take(&self, publisher: Publisher, seeded: bool) -> Result<(), String>;
}

enum Wrapper {
    Image(Weak<Cell<u32>>),
    #[cfg(exact_canvas_draw)]
    Canvas,
}

impl PublicationClaim for Wrapper {
    fn owner(&self) -> Publisher {
        match self {
            Self::Image(owner) => owner
                .upgrade()
                .map_or(Publisher::Ordinary, |owner| Publisher::Image(owner.get())),
            #[cfg(exact_canvas_draw)]
            Self::Canvas => Publisher::Canvas,
        }
    }

    fn admits_scene(&self, publisher: Publisher, seeded: bool) -> bool {
        self.owner() == publisher || seeded
    }

    fn admit_input(
        &self,
        publisher: Publisher,
        queued: &VecDeque<Event>,
        seeded: bool,
    ) -> Option<Publisher> {
        let owner = self.owner();
        if !owner.admits_input(publisher, seeded) && queued.front().is_some_and(scoped_input) {
            return None;
        }
        Some(if seeded { owner } else { publisher })
    }

    fn admit_take(&self, publisher: Publisher, seeded: bool) -> Result<(), String> {
        if self.admits_scene(publisher, seeded) {
            Ok(())
        } else {
            Err("OutOfOrder: take the scene through its owning presenter".into())
        }
    }
}

fn scoped_input(event: &Event) -> bool {
    #[cfg(exact_native)]
    return shown_input::scoped_input(event);
    #[cfg(not(exact_native))]
    matches!(event, Event::Back)
}

/// Keeps the image publisher's claim alive for the lifetime of its wrapper.
#[doc(hidden)]
pub struct ImagePublicationOwner(Rc<Cell<u32>>);

impl ImagePublicationOwner {
    #[doc(hidden)]
    pub fn renew(&self, generation: u32) {
        self.0.set(generation);
    }
}

impl<S: Answering> Interim<S> {
    pub(super) fn publication_owner(&self) -> Publisher {
        self.publication
            .as_deref()
            .map_or(Publisher::Ordinary, PublicationClaim::owner)
    }

    #[doc(hidden)]
    pub fn check_image_publication(&self, session: u64) -> Result<(), String> {
        if session != self.scene.session() {
            return Err("use the image publisher for this engine's session".into());
        }
        self.check_publication_claim()
    }

    #[doc(hidden)]
    pub fn claim_image_publication(
        &mut self,
        session: u64,
        generation: u32,
    ) -> Result<ImagePublicationOwner, String> {
        self.check_image_publication(session)?;
        let owner = Rc::new(Cell::new(generation));
        self.publication = Some(Box::new(Wrapper::Image(Rc::downgrade(&owner))));
        Ok(ImagePublicationOwner(owner))
    }

    #[cfg(exact_canvas_draw)]
    pub(super) fn claim_canvas_publication(&mut self) -> Result<(), String> {
        self.check_publication_claim()?;
        self.publication = Some(Box::new(Wrapper::Canvas));
        if let Some(carrier) = &mut self.dialogs {
            carrier.publication_mut().claim_canvas();
        }
        Ok(())
    }

    fn check_publication_claim(&self) -> Result<(), String> {
        if self.publication_owner() != Publisher::Ordinary || self.scene.in_flight() {
            return Err("finish ordinary publication before attaching a wrapper".into());
        }
        Ok(())
    }

    pub(super) fn accepts_input_publisher(&self, publisher: Publisher) -> bool {
        self.publication_owner()
            .admits_input(publisher, self.dialog_publisher_seeded("input owner"))
    }

    pub(super) fn accepts_publisher(&self, publisher: Publisher, check: &str) -> bool {
        match &self.publication {
            Some(claim) => claim.admits_scene(publisher, self.dialog_publisher_seeded(check)),
            None => publisher == Publisher::Ordinary || self.dialog_publisher_seeded(check),
        }
    }

    #[cfg(not(exact_native))]
    #[doc(hidden)]
    pub fn run_published_image_input(&mut self, generation: u32) -> Verdict {
        self.run_posted(Self::input_event, Publisher::Image(generation))
    }
}
