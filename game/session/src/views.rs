//! View facts are admitted together before the session changes the view or its target.

#[cfg(not(target_arch = "wasm32"))]
use super::panicked;
use super::{refusal, within};

use super::{Refusal, Seat, Seed, Session};
use exact_game_core::{Insets, Settings, View, ViewId};
#[cfg(not(target_arch = "wasm32"))]
use exact_gpu_device::Format;
use exact_gpu_device::{Command, Handle, Kind};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
#[cfg(not(target_arch = "wasm32"))]
use std::panic::AssertUnwindSafe;
#[cfg(debug_assertions)]
use std::{cell::Cell, rc::Rc};

#[cfg(not(target_arch = "wasm32"))]
use std::panic::catch_unwind;

fn validate_safe_area(safe: Insets) -> Result<(), Refusal> {
    let Insets {
        top,
        right,
        bottom,
        left,
    } = safe;
    if [top, right, bottom, left]
        .into_iter()
        .all(|side| side.is_finite() && side >= 0.0)
    {
        Ok(())
    } else {
        Err(refusal::registration(
            "invalid view insets; fix: give finite nonnegative insets in points",
        ))
    }
}

#[derive(Eq)]
pub(super) struct ViewKey {
    id: ViewId,
    // Only the lookup key carries a counter. Equality sees every candidate.
    #[cfg(debug_assertions)]
    comparisons: Option<Rc<Cell<usize>>>,
}

impl ViewKey {
    pub(super) fn new(id: ViewId) -> Self {
        Self {
            id,
            #[cfg(debug_assertions)]
            comparisons: None,
        }
    }
}

impl Hash for ViewKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl PartialEq for ViewKey {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(debug_assertions)]
        if let Some(count) = self.comparisons.as_ref().or(other.comparisons.as_ref()) {
            count.set(count.get() + 1);
        }
        self.id == other.id
    }
}

/// The indexed collection is only constructed by the multi-view attach path.
pub(super) trait ViewSlots {
    fn get(&self, key: &ViewKey) -> Option<usize>;
    fn insert(&mut self, id: ViewId, at: usize);
    /// Forgets `id`, which held slot `at`; `views` are those left, in their slots.
    fn remove(&mut self, id: ViewId, at: usize, views: &[View]);
    fn dirty_views(&self, epoch: u64) -> Option<&[usize]>;
    fn dirty(&mut self, at: usize);
    fn invalidate(&mut self);
    fn settle(&mut self, epoch: Option<u64>);
    /// Index entries rewritten by removals, in development builds.
    #[cfg(debug_assertions)]
    fn rewrites(&self) -> usize {
        0
    }
    /// Whether a removal shifts every later view down a slot (a seeded failure).
    #[cfg(debug_assertions)]
    fn shifts(&self) -> bool {
        false
    }
    #[cfg(debug_assertions)]
    fn seed_shifts(&mut self) {}
    /// Dirty-list entries visited by removals, in development builds.
    #[cfg(debug_assertions)]
    fn dirty_visits(&self) -> usize {
        0
    }
    /// Makes a removal scan the whole dirty list (a seeded failure).
    #[cfg(debug_assertions)]
    fn seed_dirty_scan(&mut self) {}
}

/// Storage selected by a native session that can attach multiple views.
#[derive(Default)]
pub struct IndexedViews(pub(super) Option<Box<dyn ViewSlots>>);

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::IndexedViews {}
    impl Sealed for () {}
}

/// The session's indexed or single-view storage.
#[doc(hidden)]
pub trait ViewStorage: sealed::Sealed {
    fn indexed(&self) -> Option<&IndexedViews>;
    fn indexed_mut(&mut self) -> Option<&mut IndexedViews>;
}

impl ViewStorage for IndexedViews {
    fn indexed(&self) -> Option<&IndexedViews> {
        Some(self)
    }

    fn indexed_mut(&mut self) -> Option<&mut IndexedViews> {
        Some(self)
    }
}

impl ViewStorage for () {
    fn indexed(&self) -> Option<&IndexedViews> {
        None
    }

    fn indexed_mut(&mut self) -> Option<&mut IndexedViews> {
        None
    }
}

#[derive(Default)]
struct ViewIndex {
    slots: HashMap<ViewKey, usize>,
    // Once all views have settled, only locally refreshed views need checking.
    dirty: Vec<usize>,
    /// Each slot's position in `dirty`, when it is there.
    dirty_at: Vec<Option<usize>>,
    settled: Option<u64>,
    #[cfg(debug_assertions)]
    rewrites: usize,
    #[cfg(debug_assertions)]
    shifts: bool,
    #[cfg(debug_assertions)]
    dirty_visits: usize,
    #[cfg(debug_assertions)]
    scans: bool,
}

impl ViewIndex {
    /// Drops slot `at` from the dirty list and gives the last slot's entry, if it
    /// has one, the freed slot: at most three entries, whatever the list holds.
    fn remove_dirty(&mut self, at: usize, last: usize) {
        if let Some(position) = self.dirty_at[at] {
            self.dirty.swap_remove(position);
            self.touch_dirty();
            if let Some(&filled) = self.dirty.get(position) {
                self.dirty_at[filled] = Some(position);
                self.touch_dirty();
            }
        }
        if let Some(position) = self.dirty_at[last].filter(|_| last != at) {
            self.dirty[position] = at;
            self.touch_dirty();
        }
        self.dirty_at.swap_remove(at);
    }

    fn touch_dirty(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.dirty_visits += 1;
        }
    }

    /// The seeded removal: scans every dirty entry for the detached and the
    /// moved slot.
    #[cfg(debug_assertions)]
    fn scan_dirty(&mut self, at: usize, last: usize) {
        self.dirty_at.swap_remove(at);
        self.dirty.retain_mut(|slot| {
            self.dirty_visits += 1;
            let keep = *slot != at;
            if *slot == last {
                *slot = at;
            }
            keep
        });
        self.place_dirty();
    }

    #[cfg(debug_assertions)]
    fn place_dirty(&mut self) {
        for (position, &slot) in self.dirty.iter().enumerate() {
            self.dirty_at[slot] = Some(position);
        }
    }
}

impl ViewSlots for ViewIndex {
    fn get(&self, key: &ViewKey) -> Option<usize> {
        self.slots.get(key).copied()
    }

    fn insert(&mut self, id: ViewId, at: usize) {
        self.slots.insert(ViewKey::new(id), at);
        self.dirty_at.push(None);
    }

    fn remove(&mut self, id: ViewId, at: usize, views: &[View]) {
        self.slots.remove(&ViewKey::new(id));
        #[cfg(debug_assertions)]
        if self.shifts {
            self.dirty_at.remove(at);
            self.dirty.retain_mut(|slot| {
                let keep = *slot != at;
                *slot -= usize::from(*slot > at);
                keep
            });
            self.place_dirty();
            for (slot, view) in views.iter().enumerate().skip(at) {
                self.rewrites += 1;
                *self
                    .slots
                    .get_mut(&ViewKey::new(view.id()))
                    .expect("indexed view") = slot;
            }
            return;
        }
        // The last view took the freed slot; every other view keeps its own.
        let last = views.len();
        #[cfg(debug_assertions)]
        if self.scans {
            self.scan_dirty(at, last);
        } else {
            self.remove_dirty(at, last);
        }
        #[cfg(not(debug_assertions))]
        self.remove_dirty(at, last);
        if let Some(moved) = views.get(at) {
            #[cfg(debug_assertions)]
            {
                self.rewrites += 1;
            }
            *self
                .slots
                .get_mut(&ViewKey::new(moved.id()))
                .expect("indexed view") = at;
        }
    }

    fn dirty_views(&self, epoch: u64) -> Option<&[usize]> {
        (self.settled == Some(epoch)).then_some(&self.dirty)
    }

    fn dirty(&mut self, at: usize) {
        if self.settled.is_some() && self.dirty_at[at].is_none() {
            self.dirty_at[at] = Some(self.dirty.len());
            self.dirty.push(at);
        }
    }

    fn invalidate(&mut self) {
        self.settle(None);
    }

    fn settle(&mut self, epoch: Option<u64>) {
        self.settled = epoch;
        for at in self.dirty.drain(..) {
            self.dirty_at[at] = None;
        }
    }

    #[cfg(debug_assertions)]
    fn rewrites(&self) -> usize {
        self.rewrites
    }

    #[cfg(debug_assertions)]
    fn shifts(&self) -> bool {
        self.shifts
    }

    #[cfg(debug_assertions)]
    fn seed_shifts(&mut self) {
        self.shifts = true;
    }

    #[cfg(debug_assertions)]
    fn dirty_visits(&self) -> usize {
        self.dirty_visits
    }

    #[cfg(debug_assertions)]
    fn seed_dirty_scan(&mut self) {
        self.scans = true;
    }
}

impl<V: ViewStorage> Session<V> {
    /// Selects the surface format after making or restoring the world and before
    /// creating any targets or pipelines. The same format can be confirmed again,
    /// including after a device rebuild; another is stated in a new generation
    /// by `rebuild_for`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_target_format(&mut self, format: Format) -> Result<(), String> {
        let stated = |s: &mut Self| -> Result<(), Refusal> {
            call!(s, |s| {
                let renderer = s.renderer.as_mut().ok_or_else(refusal::world_absent)?;
                if format != renderer.target_format() && !s.seats.is_empty() {
                    return Err(refusal::registration(
                    "target format is stated before a view attaches; fix: rebuild_for a new generation in it",
                ));
                }
                renderer
                    .set_target_format(format)
                    .map_err(refusal::registration)
            })
        };
        Ok(stated(self)?)
    }

    pub(super) fn at(&self, id: ViewId) -> Result<usize, Refusal> {
        self.view_slot(id).ok_or_else(refusal::view_absent)
    }

    fn view_slot(&self, id: ViewId) -> Option<usize> {
        let key = ViewKey {
            id,
            #[cfg(debug_assertions)]
            comparisons: self.view_lookup_work.get().cloned(),
        };
        let matches = |view: &View| key == ViewKey::new(view.id());
        match self
            .view_slots
            .indexed()
            .and_then(|index| index.0.as_deref())
        {
            Some(slots) => slots.get(&key),
            None => self.views.first().filter(|view| matches(view)).map(|_| 0),
        }
    }

    /// Enables and reads the count of view key comparisons in development builds.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn view_lookup_work(&self) -> usize {
        self.view_lookup_work.get_or_init(Rc::default).get()
    }

    /// Attaches a view of `[width, height]` points at `scale` pixels a point
    /// with zero safe insets. Returns the target's size in pixels.
    #[inline]
    pub fn attach(
        &mut self,
        id: ViewId,
        points: [f32; 2],
        scale: f32,
    ) -> Result<[u32; 2], Refusal> {
        self.attach_with_safe_area(id, points, scale, Insets::default())
    }

    /// Attaches a view with its safe insets in points. Returns the target's
    /// size in pixels. Insets must be finite and nonnegative.
    #[inline]
    pub fn attach_with_safe_area(
        &mut self,
        id: ViewId,
        points: [f32; 2],
        scale: f32,
        safe: Insets,
    ) -> Result<[u32; 2], Refusal> {
        self.attach_view::<true>(id, points, scale, safe)
    }

    /// Attaches a view to a host that only needs one. A second attachment is refused.
    #[inline]
    pub fn attach_single(
        &mut self,
        id: ViewId,
        points: [f32; 2],
        scale: f32,
    ) -> Result<[u32; 2], Refusal> {
        self.attach_view::<false>(id, points, scale, Insets::default())
    }

    fn attach_view<const MULTIPLE: bool>(
        &mut self,
        id: ViewId,
        points: [f32; 2],
        scale: f32,
        safe: Insets,
    ) -> Result<[u32; 2], Refusal> {
        call!(self, |s| {
            s.ready()?;
            validate_safe_area(safe)?;
            let size = s.size(points, scale)?;
            let view = View::new(id, size, scale).with_safe_area(safe);
            // A view is lit when its game asked, on the renderer it gave producers.
            let lit = s.renderer.as_ref().is_some_and(|r| r.lit(id));
            let view = if lit { view.lit() } else { view };
            let pixels = within(s.sides(&view, size, scale))?;
            let multiple = MULTIPLE && s.view_slots.indexed().is_some();
            let attached = if multiple {
                s.view_slot(id).is_some()
            } else {
                !s.views.is_empty()
            };
            if attached {
                return Err(refusal::view_attached());
            }
            s.renderer
                .as_ref()
                .expect("checked ready")
                .check_view_pixels(id, pixels)
                .map_err(refusal::content_error)?;
            let index = s.fresh()?;
            let target = Handle::new(0, 0);
            if let Some(index) = s.view_slots.indexed_mut().filter(|_| MULTIPLE) {
                if let Some(slots) = &mut index.0 {
                    slots.insert(id, s.views.len());
                } else if let Some(first) = s.views.first() {
                    if let Some(renderer) = &mut s.renderer {
                        renderer.track_view_geometry();
                    }
                    index.0 = Some(Box::new(ViewIndex {
                        slots: HashMap::from([
                            (ViewKey::new(first.id()), 0),
                            (ViewKey::new(id), 1),
                        ]),
                        dirty_at: vec![None; 2],
                        ..ViewIndex::default()
                    }));
                } else if let Some(renderer) = &mut s.renderer {
                    // The first view's frames record what they draw, so the
                    // tracking a second view starts begins from what it drew.
                    renderer.record_view_geometry();
                }
            }
            s.views.push(view);
            s.seats.push(Seat {
                size,
                scale,
                target,
            });
            let at = s.seats.len() - 1;
            s.make_target(at, index);
            if multiple && at != 0 {
                s.refresh_view(at);
            } else {
                s.sync(0);
            }
            Ok(pixels)
        })
    }

    /// Follows a new size or scale, retaining the current safe area. The old
    /// target is retired in submission order and the next frame makes its
    /// replacement. Unchanged facts keep the target.
    #[inline]
    pub fn resize(
        &mut self,
        id: ViewId,
        points: [f32; 2],
        scale: f32,
    ) -> Result<[u32; 2], Refusal> {
        self.resize_view(id, points, scale, None)
    }

    /// Follows a new size, scale and safe area as one update and returns the
    /// target's size in pixels. A change to insets alone keeps the target and
    /// refreshes that view at the current simulation tick.
    #[inline]
    pub fn resize_with_safe_area(
        &mut self,
        id: ViewId,
        points: [f32; 2],
        scale: f32,
        safe: Insets,
    ) -> Result<[u32; 2], Refusal> {
        self.resize_view(id, points, scale, Some(safe))
    }

    #[inline]
    fn resize_view(
        &mut self,
        id: ViewId,
        points: [f32; 2],
        scale: f32,
        safe: Option<Insets>,
    ) -> Result<[u32; 2], Refusal> {
        call!(self, |s| {
            s.ready()?;
            let (at, size) = (s.at(id)?, s.size(points, scale)?);
            let was = s.seats[at];
            let previous_safe = s.views[at].safe_area();
            let safe = match safe {
                Some(insets) => {
                    validate_safe_area(insets)?;
                    insets
                }
                None => previous_safe,
            };
            let scale = [scale, was.scale][usize::from(s.seeded(Seed::ResizeIgnoresScale))];
            if (was.size, was.scale) == (size, scale) && !s.seeded(Seed::ResizeRemakes) {
                if previous_safe != safe {
                    s.views[at].set_safe_area(safe);
                    s.refresh_view(at);
                }
                return Ok(s.sides(&s.views[at], size, scale));
            }

            let pixels = within(s.sides(&View::new(id, size, scale), size, scale))?;
            s.renderer
                .as_ref()
                .expect("checked ready")
                .check_view_pixels(id, pixels)
                .map_err(refusal::content_error)?;
            let index = s.fresh()?;
            s.retire(at, false);
            s.views[at].resize(size, scale);
            (s.seats[at].size, s.seats[at].scale) = (size, scale);
            s.views[at].set_safe_area(safe);
            s.make_target(at, index);
            s.refresh_view(at);
            Ok(pixels)
        })
    }

    pub(super) fn retire(&mut self, at: usize, detach: bool) {
        let target = self.target_of(at);
        let renderer = self.renderer.as_mut().expect("checked ready");
        let view = self.views[at].id();
        let frame = if detach {
            renderer.retire_view_target(target, view)
        } else {
            renderer.retire_resized_view_target(target, view)
        };
        assert!(frame.bytes.is_empty(), "retirement carries no arena");
        self.pending.extend(frame.commands);
        let old = self.seats[at].target;
        self.pending.push(Command::Destroy(Kind::Texture, old));
    }

    /// Removes the view at `at`, whose renderer state is forgotten. The last view
    /// takes its slot, so no other view's slot or index entry changes; `affected`
    /// views wake.
    pub(super) fn remove_view(&mut self, id: ViewId, at: usize, affected: Vec<ViewId>) {
        let slots = self.view_slots.indexed_mut();
        #[cfg(debug_assertions)]
        let shifts = slots
            .as_ref()
            .and_then(|index| index.0.as_deref())
            .is_some_and(|slots| slots.shifts());
        #[cfg(not(debug_assertions))]
        let shifts = false;
        if shifts {
            self.views.remove(at);
            self.seats.remove(at);
        } else {
            self.views.swap_remove(at);
            self.seats.swap_remove(at);
        }
        let Some(index) = slots.filter(|index| index.0.is_some()) else {
            return;
        };
        if self.views.len() < 2 {
            index.0 = None;
            return;
        }
        let slots = index.0.as_mut().unwrap();
        slots.remove(id, at, &self.views);
        for view in affected {
            if let Some(slot) = slots.get(&ViewKey::new(view)) {
                slots.dirty(slot);
            }
        }
    }

    fn refresh_view(&mut self, at: usize) {
        if self.arriving && !self.seeded(Seed::ShowsArriving) {
            return;
        }
        #[cfg(debug_assertions)]
        self.visit_view();
        let sim = self.sim.as_ref().expect("checked ready");
        let view = &mut self.views[at];
        sim.view(view, &Settings::default());
        let renderer = self.renderer.as_mut().expect("checked ready");
        if let Some(slots) = self
            .view_slots
            .indexed_mut()
            .and_then(|index| index.0.as_mut())
        {
            let mut affected = Vec::new();
            renderer.sync_view(sim, view, &mut affected);
            slots.dirty(at);
            for id in affected {
                if let Some(slot) = slots.get(&ViewKey::new(id)) {
                    slots.dirty(slot);
                }
            }
        } else {
            renderer.sync(sim, &[view]);
        }
    }

    /// Whether input waits for an unpaused tick or a view would draw anything new;
    /// none, once poisoned.
    pub fn wants(&self) -> bool {
        !self.poisoned
            && ((!self.seeded(Seed::FutureInputRests)
                && (!self.arriving || self.seeded(Seed::ArrivingInputPolls))
                && self
                    .sim
                    .as_ref()
                    .is_some_and(|sim| sim.input_waits() && !sim.is_paused()))
                || self.wanting())
    }

    pub(super) fn wanting(&self) -> bool {
        if self.arriving {
            return false;
        }
        let Some((renderer, sim)) = self.renderer.as_ref().zip(self.sim.as_ref()) else {
            return false;
        };
        if self.seeded(Seed::FutureInputDraws) && sim.input_waits() && !sim.is_paused() {
            return true;
        }
        let wants = |view| {
            #[cfg(debug_assertions)]
            self.visit_view();
            sim.tracks_moving(view) || renderer.wants_frame(sim, view)
        };
        match self
            .view_slots
            .indexed()
            .and_then(|index| index.0.as_deref())
            .and_then(|slots| slots.dirty_views(renderer.view_epoch()))
        {
            Some(dirty) => renderer.writing() || dirty.iter().any(|&at| wants(&self.views[at])),
            None => self.views.iter().any(wants),
        }
    }

    /// Whether view `id` would draw anything new: its renderer says so, or a look's
    /// track it shows still moves in a world not paused (`Sim::tracks_moving`).
    /// Refuses a view not attached.
    #[inline]
    pub fn wants_frame(&self, id: ViewId) -> Result<bool, Refusal> {
        self.healthy()?;
        self.ready()?;
        let view = &self.views[self.at(id)?];
        #[cfg(debug_assertions)]
        self.visit_view();
        let (renderer, sim) = self
            .renderer
            .as_ref()
            .zip(self.sim.as_ref())
            .expect("ready");
        let moving = sim.tracks_moving(view);
        Ok(!self.arriving && (moving || renderer.wants_frame(sim, view)))
    }

    pub(super) fn invalidate_view_work(&mut self) {
        if let Some(slots) = self
            .view_slots
            .indexed_mut()
            .and_then(|index| index.0.as_mut())
        {
            slots.invalidate();
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn visit_view(&self) {
        self.view_visits.set(self.view_visits.get() + 1);
    }

    /// Key comparisons made by the renderer's optional pixel view lookup.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn pixel_view_comparisons(&self) -> usize {
        self.renderer
            .as_ref()
            .map_or(0, |r| r.pixel_view_comparisons())
    }

    /// Records and blended orders the renderer visited forgetting views, in
    /// development builds.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn renderer_forget_visits(&self) -> u64 {
        self.renderer
            .as_ref()
            .map_or(0, |r| r.counters().forget_visits)
    }

    /// Geometry scope keys probed by the renderer in development builds.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn geometry_scope_probes(&self) -> u64 {
        self.renderer
            .as_ref()
            .map_or(0, |r| r.counters().geometry_scope_probes)
    }

    /// Renderer seat stamps and attachment sizes visited during target updates.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn renderer_target_visits(&self) -> u64 {
        self.renderer
            .as_ref()
            .map_or(0, |r| r.counters().target_visits)
    }

    /// The number of views visited to refresh, draw, or find work in development builds.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn view_visits(&self) -> usize {
        self.view_visits.get()
    }

    /// View index entries rewritten by detaching views, while the index lives,
    /// in development builds.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn view_index_rewrites(&self) -> usize {
        self.view_slots
            .indexed()
            .and_then(|index| index.0.as_deref())
            .map_or(0, |slots| slots.rewrites())
    }

    /// Dirty-list entries visited by detaching views, while the index lives, in
    /// development builds.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn view_dirty_visits(&self) -> usize {
        self.view_slots
            .indexed()
            .and_then(|index| index.0.as_deref())
            .map_or(0, |slots| slots.dirty_visits())
    }

    /// Seeds the removal that scans the whole dirty list for the detached and the
    /// moved view.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed_scanned_dirty_removal(&mut self) {
        self.view_slots
            .indexed_mut()
            .and_then(|index| index.0.as_mut())
            .expect("an index of several views")
            .seed_dirty_scan();
    }

    /// Seeds the removal that shifts every later view down a slot and rewrites
    /// its index entry.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed_shifted_view_removal(&mut self) {
        self.view_slots
            .indexed_mut()
            .and_then(|index| index.0.as_mut())
            .expect("an index of several views")
            .seed_shifts();
    }
}

#[cfg(test)]
#[path = "../tests/unit/views.rs"]
mod tests;
