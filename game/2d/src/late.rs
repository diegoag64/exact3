//! Pending pictures retain only the payload and the inputs needed to resolve it.
use crate::layers::Pictures;
use crate::{Region, Sprites};
use exact_game_asset::Shelf;
use exact_game_core::{data::OrderedMap, math::Vec2, ViewId};
use exact_game_render_core::{PayloadId, Records, Registrar};
use std::{cell::RefCell, rc::Rc};

type Scope = Option<ViewId>;
#[derive(Clone, Copy)]
pub(crate) struct PicturePayload {
    pub region: Region,
    pub flip: [bool; 2],
    pub bytes: [u8; 48],
}
pub(crate) trait PendingPictures {
    fn register(&self, out: &mut Registrar<'_>);
    fn replace(
        &self,
        out: &mut Records<'_>,
        id: PayloadId,
        next: Option<PicturePayload>,
        removed: bool,
    );
    fn sync(&self, pictures: &dyn Pictures, out: &mut Records<'_>);
    fn clear(&self, scope: Scope);
    #[cfg(debug_assertions)]
    fn work(&self) -> Rc<std::cell::Cell<u64>>;
    #[cfg(debug_assertions)]
    fn seed_scan(&self);
}
pub(crate) struct Pending {
    shelf: Shelf,
    scopes: Rc<RefCell<OrderedMap<Scope, OrderedMap<PayloadId, PicturePayload>>>>,
    #[cfg(debug_assertions)]
    visits: Rc<std::cell::Cell<u64>>,
    #[cfg(debug_assertions)]
    scan: std::cell::Cell<bool>,
}
impl Pending {
    pub fn new(shelf: &Shelf) -> Self {
        Self {
            shelf: shelf.clone(),
            scopes: Rc::default(),
            #[cfg(debug_assertions)]
            visits: Rc::default(),
            #[cfg(debug_assertions)]
            scan: Default::default(),
        }
    }
}
impl PendingPictures for Pending {
    fn register(&self, out: &mut Registrar<'_>) {
        out.pending_pictures();
    }
    fn replace(
        &self,
        out: &mut Records<'_>,
        id: PayloadId,
        next: Option<PicturePayload>,
        removed: bool,
    ) {
        // Freed holes can still be uploaded beside live payloads.
        if removed {
            out.update_payload(id, &[0; 48]);
        }
        let mut scopes = self.scopes.borrow_mut();
        let scope = out.view();
        if let Some(next) = next.filter(|_| !self.shelf.ready()) {
            if !scopes.contains_key(&scope) {
                scopes.insert(scope, OrderedMap::new());
            }
            scopes.get_mut(&scope).unwrap().insert(id, next);
            let shelf = self.shelf.clone();
            out.wait_for_ready(&self.scopes, move || shelf.ready());
        } else if let Some(pending) = scopes.get_mut(&scope) {
            pending.remove(&id);
            if pending.is_empty() {
                scopes.remove(&scope);
                out.cancel_wait(&self.scopes);
            }
        }
    }
    fn sync(&self, pictures: &dyn Pictures, out: &mut Records<'_>) {
        if !self.shelf.ready() {
            return;
        }
        let Some(mut pending) = self.scopes.borrow_mut().remove(&out.view()) else {
            return;
        };
        #[cfg(debug_assertions)]
        if self.scan.get() {
            out.inspect_picture_records(|record| {
                self.visits.set(self.visits.get() + 1);
                std::hint::black_box(record);
            });
        }
        for (id, mut payload) in pending.drain() {
            #[cfg(debug_assertions)]
            self.visits.set(self.visits.get() + 1);
            let word = |at| f32::from_le_bytes(payload.bytes[at..at + 4].try_into().unwrap());
            let mut pivot = Vec2::new(word(8), word(12));
            if let Some((uv, sample, _)) = pictures.place(payload.region, payload.flip, &mut pivot)
            {
                for (at, value) in [pivot.x, pivot.y].into_iter().chain(uv).enumerate() {
                    payload.bytes[8 + at * 4..12 + at * 4].copy_from_slice(&value.to_le_bytes());
                }
                payload.bytes[40..44].copy_from_slice(&sample);
                out.update_payload(id, &payload.bytes);
            }
        }
        out.cancel_wait(&self.scopes);
    }
    fn clear(&self, scope: Scope) {
        self.scopes.borrow_mut().remove(&scope);
    }
    #[cfg(debug_assertions)]
    fn seed_scan(&self) {
        self.scan.set(true);
    }
    #[cfg(debug_assertions)]
    fn work(&self) -> Rc<std::cell::Cell<u64>> {
        self.visits.clone()
    }
}
impl Sprites {
    /// Seeds a retained-record traversal into picture resolution.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn seed_picture_scan(&self) {
        self.layers
            .as_ref()
            .and_then(|l| l.pending())
            .unwrap()
            .seed_scan();
    }

    /// Resolves only this scope's pending payloads when its shelf is ready.
    #[doc(hidden)]
    pub fn sync_pictures(&self, out: &mut Records<'_>) {
        if let Some(layers) = &self.layers {
            if let Some(pending) = layers.pending() {
                pending.sync(layers.as_ref(), out);
            }
        }
    }
    /// Counts pending payload visits; available only for a producer with waits.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn picture_work(&self) -> Rc<std::cell::Cell<u64>> {
        self.layers
            .as_ref()
            .and_then(|l| l.pending())
            .expect("install pictures before counting pending work")
            .work()
    }
}
