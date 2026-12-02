//! Spatial ordering and per-pass visibility of the draw order's chunks.
mod cell;
mod geometry;
pub(crate) use geometry::{Box3, Planes};

use crate::order::{Entry, CHUNK};
use crate::poses::Poses;
use crate::records::Store;
use crate::{Records, Registrar, Renderer};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::Owner;

/// A shared mesh-local bounding box belonging to one producer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundId(u64, u32, u32);

impl BoundId {
    pub(crate) fn index(self) -> usize {
        self.2 as usize
    }
}

/// A chunk is usually pure. Only boundaries between sort bands need extra boxes.
#[derive(Default)]
struct ChunkBox {
    first: Band,
    rest: Vec<Band>,
    dirty: bool,
    representative: Option<u32>,
}

#[derive(Default)]
struct Band {
    key: u64,
    end: u32,
    bounds: Option<Box3>,
}

impl Band {
    fn grow(&mut self, b: Option<Box3>) {
        if let (Some(all), Some(b)) = (&mut self.bounds, b) {
            all.union(b);
        } else {
            self.bounds = None;
        }
    }
}

#[cfg(all(test, debug_assertions))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Seek {
    #[default]
    ByEnd,
    Prefix,
    Last,
}

#[derive(Default)]
pub(crate) struct Boxes {
    #[cfg(debug_assertions)]
    pub(crate) filter_work: std::cell::Cell<[u64; 3]>,
    output: std::cell::RefCell<Vec<(u32, u32)>>,
    #[cfg(all(test, debug_assertions))]
    pub(crate) scan_instances: bool,
    #[cfg(all(test, debug_assertions))]
    shift_spans: bool,
    #[cfg(all(test, debug_assertions))]
    seek: Seek,
    chunks: Vec<ChunkBox>,
    dirty: Vec<u32>,
    #[cfg(debug_assertions)]
    work: std::cell::Cell<[u64; 3]>,
}

impl Boxes {
    #[cfg(all(test, debug_assertions))]
    pub(crate) fn take_work(&self) -> [u64; 3] {
        self.work.replace([0; 3])
    }

    pub(crate) fn drain(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.dirty)
    }
    pub(crate) fn reuse(&mut self, dirty: Vec<u32>) {
        self.dirty = dirty;
    }
    pub(crate) fn clean(&mut self, id: u32) -> Option<u32> {
        self.chunks[id as usize].dirty = false;
        self.chunks[id as usize].representative
    }
    pub fn touch(&mut self, id: u32, row: Option<u32>) {
        let i = id as usize;
        if i == self.chunks.len() {
            self.chunks.push(ChunkBox::default());
        }
        let chunk = &mut self.chunks[i];
        chunk.representative = row;
        if !chunk.dirty {
            self.dirty.push(id);
            chunk.dirty = true;
        }
    }

    pub(crate) fn refit(
        &mut self,
        id: u32,
        entries: &[Entry],
        mut bound: impl FnMut(u32) -> Option<Box3>,
    ) {
        let chunk = &mut self.chunks[id as usize];
        chunk.rest.clear();
        let mut current = &mut chunk.first;
        for (i, entry) in entries.iter().enumerate() {
            let key = entry.0 .0 >> 31;
            let b = bound(entry.1);
            if i == 0 || key != current.key {
                if i != 0 {
                    chunk.rest.push(Band::default());
                    current = chunk.rest.last_mut().unwrap();
                }
                *current = Band {
                    key,
                    end: 0,
                    bounds: b,
                };
            } else {
                current.grow(b);
            }
            current.end = i as u32 + 1;
        }
        #[cfg(debug_assertions)]
        {
            let [tests, fits, scans] = self.work.get();
            self.work
                .set([tests, fits + 1, scans + entries.len() as u64]);
        }
    }

    #[inline]
    fn filter_step(&self, _bands: u64, _copies: u64, _entries: u64) {
        #[cfg(debug_assertions)]
        {
            let [bands, copies, entries] = self.filter_work.get();
            self.filter_work
                .set([bands + _bands, copies + _copies, entries + _entries]);
        }
    }

    pub(crate) fn filter(&self, spans: &mut Vec<(u32, u32)>, planes: &Planes) {
        let visible = |band: &Band| band.bounds.is_none_or(|b| !planes.outside(b));
        let mut output = self.output.borrow_mut();
        output.clear();
        for &(a, b) in spans.iter() {
            let chunk = &self.chunks[(a / CHUNK) as usize];
            debug_assert!(!chunk.dirty);
            #[cfg(debug_assertions)]
            {
                let [tests, fits, scans] = self.work.get();
                self.work.set([tests + 1, fits, scans]);
            }
            #[cfg(all(test, debug_assertions))]
            if self.scan_instances {
                for index in a..b {
                    std::hint::black_box(index);
                    self.filter_step(0, 0, 1);
                }
            }
            let base = a / CHUNK * CHUNK;
            let offset = a - base;
            #[cfg(all(test, debug_assertions))]
            let offset = match self.seek {
                Seek::Prefix => 0,
                Seek::Last if offset != 0 => chunk.rest.last().map_or(offset, |band| band.end - 1),
                _ => offset,
            };
            let ends_before = |band: &Band| {
                self.filter_step(1, 0, 0);
                band.end <= offset
            };
            let (first, rest) = if offset != 0 && ends_before(&chunk.first) {
                let start = chunk.rest.partition_point(ends_before);
                (None, &chunk.rest[start..])
            } else {
                (Some(&chunk.first), &chunk.rest[..])
            };
            let mut lo = a;
            let mut run = None;
            for band in first.into_iter().chain(rest) {
                self.filter_step(1, 0, 0);
                let hi = base + band.end;
                let span = (lo.max(a), hi.min(b));
                if span.0 < span.1 {
                    if visible(band) {
                        run.get_or_insert(span.0);
                    } else if let Some(start) = run.take() {
                        self.emit(&mut output, (start, span.0));
                    }
                }
                lo = hi;
                if lo >= b {
                    break;
                }
            }
            if let Some(start) = run {
                self.emit(&mut output, (start, b));
            }
        }
        spans.clear();
        spans.extend_from_slice(&output);
        self.filter_step(0, output.len() as u64, 0);
    }

    fn emit(&self, output: &mut Vec<(u32, u32)>, span: (u32, u32)) {
        #[cfg(all(test, debug_assertions))]
        if self.shift_spans {
            // Insert at the front, then restore the required forward order.
            output.insert(0, span);
            output.rotate_left(1);
            self.filter_step(0, 2 * output.len() as u64, 0);
            return;
        }
        output.push(span);
        self.filter_step(0, 1, 0);
    }
}

#[derive(Default)]
struct Pending {
    queued: bool,
    settle: [bool; 2],
}

pub(crate) struct Spatial {
    pub boxes: Boxes,
    pub grid: cell::Grid,
    pub keep: bool,
    pub bounds: Vec<Box3>,
    pub ids: Vec<u32>,
    cells: Vec<Option<cell::Cell>>,
    pending: Vec<Pending>,
    pub fitted: Vec<Option<Box3>>,
    pub settle: [Vec<u32>; 2],
    pub changed: Vec<u32>,
}

type FilterPlans =
    fn(&Renderer, &[crate::ScheduledPass], &[f32; 16], &mut [Vec<crate::frame::Plan>]);

pub(crate) struct Hooks {
    pub write_run: fn(&mut Renderer, u32, &[exact_game_core::WorldPose], bool),
    pub plan: FilterPlans,
    pub report: fn(&Renderer, &crate::renderer::Slot, &mut crate::Pass<'_>, &[f32; 16], bool),
    pub sort: crate::phases::SpatialSort,
    pub sync: fn(&mut Renderer),
}

impl crate::order::Observer for Spatial {
    fn install(&self, renderer: &mut Renderer, store: &mut Store) {
        store.edits = &crate::records::SPATIAL_ORDER;
        renderer.notify_pose = crate::renderer::PoseMap::notify::<true>;
        renderer.culling = Some(&Hooks {
            write_run: Renderer::write_present_run::<true>,
            plan: Renderer::filter_plans,
            report: Renderer::count_visible,
            sort: crate::phases::spatial_sort,
            sync: Renderer::sync_spatial,
        });
    }

    fn touch(&mut self, id: u32, entries: &[Entry]) {
        self.boxes.touch(id, entries.first().map(|e| e.1));
    }
    fn changed(&mut self, i: u32, new: bool) {
        if i as usize == self.ids.len() {
            self.ids.push(u32::MAX);
            self.cells.push(None);
            self.pending.push(Pending::default());
            self.fitted.push(None);
        }
        if new {
            self.ids[i as usize] = u32::MAX;
        }
        self.queue(i);
    }
    fn moved(&mut self, index: u32, pose: &Pose) {
        if self.ids[index as usize] != u32::MAX
            && !self.cells[index as usize].is_some_and(|c| c.contains(pose))
        {
            self.queue(index);
        }
    }

    fn spatial(&self) -> Option<&Spatial> {
        Some(self)
    }
    fn spatial_mut(&mut self) -> Option<&mut Spatial> {
        Some(self)
    }
}

impl Spatial {
    pub fn queue(&mut self, i: u32) {
        if !std::mem::replace(&mut self.pending[i as usize].queued, true) {
            self.changed.push(i);
        }
    }
    pub fn dequeue(&mut self, index: u32) {
        self.pending[index as usize].queued = false;
    }

    pub fn settled(&mut self, now: usize) {
        let mut due = std::mem::take(&mut self.settle[now]);
        for i in due.drain(..) {
            self.pending[i as usize].settle[now] = false;
            self.queue(i);
        }
        self.settle[now] = due;
    }

    pub fn evaluate(&mut self, index: u32, pose: u32, poses: &Poses, current_only: bool) -> u32 {
        let i = index as usize;
        let p = match self.bounds.get(self.ids[i] as usize) {
            Some(b) => {
                let (a, z) = poses.drawn_pair(pose);
                self.grid.place(*b, (if current_only { z } else { a }, z))
            }
            None => cell::Placement::kept(),
        };
        self.cells[i] = p.cell;
        self.fitted[i] = p.bounds;
        let next = poses.now() ^ 1;
        if p.settle && !std::mem::replace(&mut self.pending[i].settle[next], true) {
            self.settle[next].push(index);
        }
        p.code
    }

    fn bound(&mut self, owner: (u64, u32), lo: Vec3, hi: Vec3) -> BoundId {
        let id = u32::try_from(self.bounds.len()).expect("mesh bound capacity");
        self.bounds.push(Box3 { lo, hi });
        BoundId(owner.0, owner.1, id)
    }
}

impl Registrar<'_> {
    /// Registers a shared mesh-local box before the producer's first sync.
    pub fn bound(&mut self, lo: Vec3, hi: Vec3) -> BoundId {
        self.registered
            .initial
            .as_mut()
            .and_then(|i| i.spatial.as_mut())
            .and_then(|s| s.spatial_mut())
            .expect("install spatial culling")
            .bound((self.registered.renderer, self.registered.owner), lo, hi)
    }

    /// Installs spatial ordering for this producer. Cell width must be positive and finite.
    pub fn spatial_cull(&mut self, cell: f32) {
        assert!(
            cell.is_finite() && cell > 0.0,
            "give a positive finite cell width"
        );
        let initial = self.registered.initial.get_or_insert_with(Default::default);
        assert!(
            initial.spatial.is_none(),
            "install spatial culling only once per producer"
        );
        initial.spatial = Some(Box::new(crate::records::OptionalRecords {
            counted: Vec::new(),
            observer: Spatial {
                boxes: Boxes::default(),
                grid: cell::Grid::new(cell),
                keep: false,
                bounds: Vec::new(),
                ids: Vec::new(),
                cells: Vec::new(),
                pending: Vec::new(),
                fitted: Vec::new(),
                settle: Default::default(),
                changed: Vec::new(),
            },
        }));
    }
}

impl Records<'_> {
    /// Registers a mesh-local box in this producer's spatial table. Requires spatial culling.
    pub fn bound(&mut self, lo: Vec3, hi: Vec3) -> BoundId {
        self.store
            .spatial_mut()
            .expect("install spatial culling")
            .bound((self.renderer, self.owner), lo, hi)
    }

    /// Assigns the shared box of a live part. A part without a box survives every pass.
    pub fn bound_part(&mut self, owner: &Owner, part: u32, bound: Option<BoundId>) {
        let i = self
            .store
            .find(&(self.scope, owner.clone(), part))
            .expect("give the part a draw record");
        let table = self.store.spatial_mut().expect("install spatial culling");
        let id = bound.map_or(u32::MAX, |id| {
            assert_eq!(
                (id.0, id.1),
                (self.renderer, self.owner),
                "use this producer's bound"
            );
            id.2
        });
        let had_bound = table.ids[i as usize] != u32::MAX;
        if table.ids[i as usize] != id {
            table.ids[i as usize] = id;
            table.queue(i);
            self.store.invalidate_bound(i);
            if had_bound != bound.is_some() {
                self.store.subscribe_bound(i, bound.is_some());
            }
        }
    }

    /// Replaces a shared local box, reclassifying every record that names it.
    pub fn set_bound(&mut self, id: BoundId, lo: Vec3, hi: Vec3) {
        assert_eq!(
            (id.0, id.1),
            (self.renderer, self.owner),
            "use this producer's bound"
        );
        self.store.replace_bound(id.2, Box3 { lo, hi });
    }

    /// The initial placement for a record at its owner's current pose.
    pub fn spatial_key(&self, id: BoundId, pose: Pose, sort: u64) -> u64 {
        assert_eq!(
            (id.0, id.1),
            (self.renderer, self.owner),
            "use this producer's bound"
        );
        let s = self.store.spatial().expect("install spatial culling");
        let pose = pose.admitted();
        (sort & !u64::from(u32::MAX)) | u64::from(s.grid.key(s.bounds[id.2 as usize], pose))
    }
}

impl Renderer {
    fn sync_spatial(&mut self) {
        for slot in &mut self.slots {
            if slot.store.spatial().is_some() {
                let (bytes, writes) = slot.store.sync_spatial(&self.poses);
                self.counters.bytes_uploaded += bytes;
                self.counters.records_written += writes;
            }
        }
    }

    fn pass_planes(&self, pass: &crate::ScheduledPass, view: &[f32; 16]) -> Planes {
        Planes::new(match &pass.camera {
            crate::frame::PassCamera::Matrix(m)
                if !self.fault(crate::RenderFault::CameraCullsShadows) =>
            {
                m
            }
            _ => view,
        })
    }

    fn filter_plans(
        &self,
        passes: &[crate::ScheduledPass],
        view: &[f32; 16],
        plans: &mut [Vec<crate::frame::Plan>],
    ) {
        for (pass, plans) in passes.iter().zip(plans) {
            let planes = self.pass_planes(pass, view);
            for plan in plans {
                let store = &self.slots[plan.producer].store;
                if store.spatial().is_some_and(|s| !s.keep) {
                    for batch in &mut plan.batches {
                        store.filter_spans(&mut batch.spans, &planes);
                    }
                }
            }
        }
    }

    fn count_visible(
        &self,
        slot: &crate::renderer::Slot,
        pass: &mut crate::Pass<'_>,
        view: &[f32; 16],
        phased: bool,
    ) {
        let filter = slot.store.spatial().is_some_and(|s| !s.keep);
        let planes = self.pass_planes(pass.pass, view);
        pass.count_batches(slot, phased, |b| {
            if filter {
                slot.store.filter_spans(&mut b.spans, &planes);
            }
        });
    }

    /// Keeps the spatial order and draws every span while enabled.
    pub fn keep_all(&mut self, enabled: bool) {
        for slot in &mut self.slots {
            if let Some(s) = slot.store.spatial_mut() {
                if s.keep != enabled {
                    s.keep = enabled;
                    slot.store.revision = slot.store.revision.wrapping_add(1);
                    self.epoch = self.epoch.wrapping_add(1);
                }
            }
        }
    }

    /// Replaces one producer's arriving bounds and refits each changed chunk before the next frame.
    pub fn set_bounds(&mut self, bounds: &[(BoundId, Vec3, Vec3)]) {
        let Some(&(first, _, _)) = bounds.first() else {
            return;
        };
        assert_eq!(first.0, self.identity, "use this renderer's bound");
        let store = &mut self.slots[first.1 as usize].store;
        let count = store
            .spatial()
            .expect("install spatial culling")
            .bounds
            .len();
        assert!(
            bounds
                .iter()
                .all(|&(id, _, _)| id.0 == first.0 && id.1 == first.1 && (id.2 as usize) < count),
            "give live bounds from one producer"
        );
        store.arriving_bounds(bounds);
        let (bytes, writes) = Store::sync_spatial(store, &self.poses);
        self.counters.bytes_uploaded += bytes;
        self.counters.records_written += writes;
        self.epoch = self.epoch.wrapping_add(1);
    }
}

#[cfg(all(test, debug_assertions))]
#[path = "../tests/unit/cull_edits.rs"]
mod edit_tests;
