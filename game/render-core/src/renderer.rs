//! The renderer: what it keeps of one simulation and its views, and how it reads
//! them after each present. `frame.rs` turns what is kept into frames.

use crate::frame::Stamp;
use crate::gpu::Gpu;
use crate::looks::Place;
use crate::pixel::PixelHook;
use crate::poses::{encode_into, Poses, Scope, ScopeKey, ViewKey, POSE_BYTES};
use crate::producer::{Changes, LookRow, Producer, Records, Registered, Registrar};
use crate::records::Store;
use crate::shader::Shader;
use exact_game_core::data::{KeyMap, KeySet, OrderedSet};
use exact_game_core::math::Pose;
use exact_game_core::{
    Camera, Change, Component, Lifetime, Looks, Owner, PresentReport, Revision, Settings, Sim,
    Tick, View, ViewId, WorldPose,
};
use exact_gpu_device::Capabilities;

/// Work the renderer has done since it was made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RenderCounters {
    /// Bytes syncs marked for upload: poses, records, payloads, the draw order and
    /// rewritten vertices.
    pub bytes_uploaded: u64,
    /// Pose slots syncs wrote from the world.
    pub poses_written: u64,
    /// Marked pose rows inspected, including removals, in development builds.
    pub pose_rows_visited: u64,
    /// Relevant owner poses visited for producer sync, in development builds.
    pub producer_pose_visits: u64,
    /// Ownership probes for pose notifications, in development builds.
    pub producer_pose_probes: u64,
    /// Pose-order keys evaluated, in development builds.
    pub order_keys_evaluated: u64,
    /// Order-buffer entries rewritten by pose ordering, in development builds.
    pub order_entries_written: u64,
    /// Comparisons in the record key index, in development builds.
    pub record_key_comparisons: u64,
    /// Uses of payloads and pose runs counted again, in development builds.
    pub record_uses_counted: u64,
    /// Sparse pose-set visits during pose updates and finishes, in development builds.
    pub pose_set_visits: u64,
    /// Keyed operations on the pose membership ordered maps (each `get`, `get_mut`,
    /// `first_key_value`, `insert` and `remove`), in development builds.
    pub pose_set_lookups: u64,
    /// Pose mirror write calls during pose sync and finish, in development builds.
    pub pose_mirror_writes: u64,
    /// Logical pose rows retained for readers, in development builds.
    pub logical_pose_writes: u64,
    /// Free-run index steps during pose-run releases, in development builds.
    pub free_run_steps: u64,
    /// Records producers set, the world's and every view's overlay's.
    pub records_written: u64,
    /// Records producers removed.
    pub records_removed: u64,
    /// Payload records producers allocated or rewrote.
    pub payloads_written: u64,
    /// Payload allocations still held by producers, in development builds.
    #[cfg(debug_assertions)]
    pub payloads_live: u64,
    /// Bytes frames wrote to buffers and textures: what syncs marked, what a frame
    /// that makes or grows a buffer writes whole, and each pass's uniforms.
    pub frame_bytes: u64,
    /// Frames whose byte arena grew past what was reserved for it: what the
    /// view's last frame wrote.
    pub arenas_grown: u64,
    pub draws: u64,
    pub passes: u64,
    pub named_targets_made: u64,
    pub named_targets_released: u64,
    /// Named targets examined while retiring a view, in development builds.
    pub named_targets_visited: u64,
    /// Bytes frames wrote into array layers, in development builds.
    pub layer_bytes: u64,
}

/// A behaviour broken on purpose, for a check to refuse (LLP 1177.010 W1). A fault
/// can be injected in a development build only.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderFault {
    /// A sync writes every pose, changed or not.
    UploadWhole,
    /// A slot that did not change keeps the pose it had two syncs ago.
    StalePose,
    /// A look instance is given an entity's pose slot.
    InstanceTakesEntitySlot,
    /// A frame draws every view's overlay.
    OverlayOfEveryView,
    /// A frame holds the renderer's address.
    AddressInFrame,
    /// Records are drawn in the order they were made.
    Unsorted,
    /// A rebuild keeps the handles of the generation that ended.
    RebuildKeepsHandles,
    /// A pose that is removed stays in its slot.
    KeepsRemovedPose,
    /// The generations turn at every present, whatever its tick.
    CountsPresents,
    /// An advance does not read a simulation that started over before it steps.
    AdvanceUnread,
    /// Every view is taken for view zero.
    AllViewsOne,
    /// A retired target keeps what was made for it.
    RetireKeeps,
    /// A change to the draw order rewrites it from the changed place to its end.
    OrderToItsEnd,
    /// A view's overlay is read whole at every sync.
    OverlayReadWhole,
    /// Every pass is drawn from the view's camera.
    PassFromViewCamera,
    /// A depth-only pipeline writes no depth.
    DepthOnlyDry,
    /// Nothing is tested against depth: what is drawn later covers.
    DepthUntested,
    /// Break membership scans the sorted list instead of searching it.
    LinearBreakSearch,
    /// An alpha-blended pipeline replaces what is there.
    BlendIgnored,
    /// A producer's own pose is written into both generations.
    OwnPosesSnap,
    /// An advance runs each view once, after its last present.
    ViewsRunOnce,
    /// A forgotten view keeps its records.
    ForgetKeeps,
    /// A view is drawn and reported upside down.
    ViewMirrored,
    SharedDepth,
    ReadsTwoMatrices,
    PassNamesIgnored,
    ReportFixedSchedule,
    UncheckedAllocation,
    SharedAsleep,
    RemovedSpans,
    PayloadNotUploaded,
    FrameWhole,
    PrepareBeforeCheck,
    TargetAliases,
    OverlayWakesAll,
    TieBySlot,
    PoseScan,
    AddAlphaChanges,
    PhysicalPoseComparison,
    SharedPoseList,
    ProbeEveryMover,
    AllocatingPoseSets,
    EvaluatePoseBeforeLook,
    DensePoseSets,
    ScanFreeRuns,
    AllocateSort,
    PoseRunSlotBySlot,
    OmitMapWriteLookups,
    ExtraPoseLookup,
    PoseRunRepeatsFirst,
    /// A changed look's value is searched for by its key.
    SearchChangedLook,
    /// A world record of an entity is found through the ordered key index.
    RecordKeySearch,
    /// A record that names the payload it named counts that use again.
    RenameUnchanged,
    PixelOptionsAsleep,
    /// A scope's keys are listed from the ordered map alone.
    KeysFromMap,
    /// A frame's byte arena starts empty, whatever the last frame wrote.
    ArenaUnreserved,
    /// A view's frame reserves what the last frame of any view wrote.
    ArenaShared,
    /// A composed schedule omits every effect.
    PostSkipped,
    /// A composed schedule runs effects in reverse declaration order.
    PostReversed,
    /// A composed schedule discards its targets before every frame.
    PostTargetsEveryFrame,
    /// A view with effects asks for a frame while nothing changed.
    PostAlwaysWantsFrame,
    /// An effect-free frame scans and sweeps every retained post target.
    PostSweepEveryFrame,
    /// Sampling pipelines allocate their retained view list before comparing it.
    PostInputsAllocateBeforeCompare,
    /// A producer reads an unsubscribed owner's retained logical pose.
    CachedOwnerPose,
    /// Pose upload ranges are split into individual poses.
    PoseUploadPerRow,
    /// Run encoding probes each row's presence.
    PosePresencePerRow,
    /// Dense sync asks the allocator about each row.
    PoseAllocatorPerRow,
    /// A y-only order rule is evaluated for changes to other pose fields.
    PoseOrderEveryMove,
    /// Dense absence visits are not counted.
    UncountedPoseAbsences,
    /// Latest-generation pending membership reads are not counted.
    UncountedPoseReads,
    /// A dense marked page copies unmarked present rows too.
    PoseDenseAllPresent,
    /// A cached entity owner resolves without checking its generation.
    StaleOwnerGeneration,
    /// A layer write is sent whole in one frame, whatever the bound.
    LayerWriteWhole,
    /// A rebuild asks no producer to write its layers again.
    RebuildAsksNobody,
    /// A frame that writes layer bytes leaves the epoch, so other views do not redraw.
    LayerEpochStill,
    /// Every row of a layer write is taken from the rectangle's first row.
    LayerRowFirst,
    /// The queue of layer writes gives back its room as it drains.
    LayerQueueShrinks,
    /// A rebuild writes each layer in whole rows, whatever the bound.
    RebuildWholeRows,
    /// A blended phase draws its records in the order their batches gave them.
    BlendedUnsorted,
    /// A blended phase orders its records again at every frame.
    BlendedEachFrame,
    /// A blended phase clones each deferred batch's spans to find whether its
    /// order holds.
    BlendedSpansCloned,
    /// A blended phase keeps its orders when a producer's revision wraps.
    BlendedKeptAcrossWrap,
    /// A record moved in its list by its pose leaves the revision.
    RekeyUnrevised,
    /// Not a fault: each producer's revision is set two short of its limit.
    RevisionNearItsLimit,
}

/// One producer, what it registered and its records.
pub(crate) struct Slot {
    pub producer: Box<dyn Producer>,
    pub registered: Registered,
    pub shader: Shader,
    pub store: Store,
    moved: Vec<(Scope, Owner)>,
}

/// What the renderer keeps of one view, under its id.
#[derive(Default)]
pub(crate) struct Seat {
    /// The serial of the view's overlay the renderer has read up to.
    pub serial: Option<u64>,
    /// The rows of the overlay that a producer was given.
    known: OrderedSet<(Owner, u64)>,
    /// The tick the view was last read at.
    pub tick: Option<Tick>,
    pub pixels: [u32; 2],
    /// The view's camera at the tick it was read at, and at the tick before.
    pub camera: Option<Camera>,
    pub before: Option<Camera>,
    pub rig_moving: bool,
    pub presentation: Option<Lifetime>,
    /// Advances when a read changed what the view alone shows.
    pub epoch: u64,
    /// The last frame drawn for the view.
    pub stamp: Option<Stamp>,
    /// The bytes the view's last frame wrote, reserved for its next.
    pub arena: usize,
    pub schedule: Vec<crate::ScheduledPass>,
    pub linear_scene: Option<bool>,
}

/// Turns one world's changed poses and looks into frames of device commands. It is
/// not generic over a game: it reads a `Sim` through the core's public interface.
pub struct Renderer {
    pub(crate) identity: u64,
    pub(crate) capabilities: Capabilities,
    pub(crate) slots: Vec<Slot>,
    /// The optional producer that installs post scheduling.
    pub(crate) post: Option<(usize, &'static crate::post::PostHooks)>,
    /// The producer that draws each look, by the look's id.
    /// Bounded by the look kinds registered by the renderer's capability crates.
    pub(crate) producer_of: KeyMap<u64, u32>,
    pub(crate) poses: Poses,
    /// What the renderer has read of the simulation: its history, its revision,
    /// its tick and its look store's serial.
    pub(crate) lifetime: Option<Lifetime>,
    revision: Revision,
    pub(crate) tick: Tick,
    pub(crate) serial: u64,
    /// The rows of the simulation's looks that a producer was given.
    known: OrderedSet<(Owner, u64)>,
    /// Bounded by the views currently attached to this renderer.
    pub(crate) seats: KeyMap<ViewKey, Seat>,
    pub(crate) gpu: Gpu,
    pub(crate) counters: RenderCounters,
    pub(crate) last_sync: u64,
    /// Reused by synchronization and frame sorts after their largest call.
    pub(crate) sort: exact_game_core::data::SortScratch,
    breaks: Vec<u32>,
    /// Advances at each sync that changed what every view shows, and at a rebuild.
    pub(crate) epoch: u64,
    state: PoseMap,
    moved_entities: Vec<u32>,
    faults: u128,
    pub(crate) pixel: Option<Box<dyn PixelHook>>,
    pub(crate) retired_post_views: Vec<u32>,
    /// What a producer that registered an array installed.
    layers: Option<&'static crate::layers::LayerHooks>,
    /// The producer that declared depth passes, and the post producer's frame
    /// with them merged.
    pub(crate) depth: Option<usize>,
    pub(crate) merged: Option<crate::phases::Draw>,
    /// What draws a pass with its blended phase, and the phase, once a
    /// producer declares it.
    pub(crate) blended: Option<(crate::phases::Phase, Box<dyn crate::phases::Blended>)>,
}

impl Renderer {
    /// A renderer for a device in `generation`. It holds no handle until its
    /// first frame. The host assigns `identity` once per renderer lifetime, never
    /// reusing it while any token from that lifetime can remain. It is independent
    /// of the device generation and is never encoded in a frame.
    pub fn new(capabilities: Capabilities, generation: u32, identity: u64) -> Renderer {
        Renderer {
            identity,
            capabilities,
            slots: Vec::new(),
            post: None,
            producer_of: KeyMap::new(),
            poses: Poses::default(),
            lifetime: None,
            revision: Revision(0),
            tick: Tick(0),
            serial: 0,
            known: OrderedSet::new(),
            seats: KeyMap::new(),
            gpu: Gpu::new(generation),
            counters: RenderCounters::default(),
            last_sync: 0,
            sort: exact_game_core::data::SortScratch::new(),
            breaks: Vec::new(),
            epoch: 0,
            state: PoseMap::default(),
            moved_entities: Vec::new(),
            faults: 0,
            pixel: None,
            retired_post_views: Vec::new(),
            layers: None,
            depth: None,
            merged: None,
            blended: None,
        }
    }

    /// The device capabilities the renderer was made for.
    pub fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    /// Attaches one virtual pixel grid to one view.
    #[doc(hidden)]
    pub fn pixel_view(
        &mut self,
        view: ViewId,
        virtual_size: [u32; 2],
        integer_scale: bool,
        bars: [u8; 4],
        snapping: bool,
    ) {
        let asleep = self.fault(RenderFault::PixelOptionsAsleep);
        let Some(pixel) = &mut self.pixel else {
            crate::refusal::pixel_missing();
        };
        let changed = pixel.attach(view, virtual_size, integer_scale, bars, snapping);
        if changed && !asleep {
            if let Some(seat) = self.seats.get_mut(ViewKey(view)) {
                seat.epoch = seat.epoch.wrapping_add(1);
            }
        }
    }

    /// A capability registers once, before the first sync.
    ///
    /// # Panics
    /// After the first sync; when the producer registers no name, no pipeline, or
    /// a payload record that is not a multiple of four bytes; and when a look it
    /// declares is already drawn by another producer.
    pub fn add<P: Producer>(&mut self, producer: P) {
        self.add_boxed(Box::new(producer));
    }

    #[inline(never)]
    fn add_boxed(&mut self, mut producer: Box<dyn Producer>) {
        if self.lifetime.is_some() {
            crate::refusal::producer_after_sync();
        }
        let mut registered = Registered {
            renderer: self.identity,
            owner: self.slots.len() as u32,
            ..Registered::default()
        };
        producer.register(&mut Registrar {
            registered: &mut registered,
        });
        if let Some(hooks) = registered.post {
            assert!(self.post.is_none(), "add one post producer to the renderer");
            self.post = Some((self.slots.len(), hooks));
        }
        let name = registered.name;
        if name.is_empty() {
            crate::refusal::producer_unnamed();
        }
        if registered.pipelines.is_empty() {
            crate::refusal::producer_no_pipeline(name);
        }
        if !registered.payload.is_multiple_of(4) {
            crate::refusal::producer_payload_align(name, registered.payload);
        }
        if let Some(hooks) = registered.layers {
            (hooks.admit)(&self.slots, &registered);
            self.layers = Some(hooks);
        }
        if let Some(admit) = registered.admit[0] {
            admit(self, &registered);
        }
        if let Some(admit) = registered.admit[1] {
            admit(self, &registered);
        }
        if let Some((init, cfg)) = registered.pixel {
            init(registered.owner as usize, cfg, &mut self.pixel);
        }
        for (id, look) in &registered.looks {
            if let Some(&taken) = self.producer_of.get(*id) {
                crate::refusal::duplicate_look(
                    name,
                    look,
                    self.slots[taken as usize].registered.name,
                );
            }
            self.producer_of.set(*id, self.slots.len() as u32);
        }
        let mut store = Store::new(registered.payload);
        store.track_poses = registered.wants_poses;
        store.pose_order = registered.pose_order;
        self.slots.push(Slot {
            producer,
            shader: Shader::assemble(name, &registered.shader),
            store,
            moved: Vec::new(),
            registered,
        });
    }

    /// Every shader the renderer can assemble: the core's text, then a producer's.
    pub fn shaders(&self) -> Vec<Shader> {
        self.slots.iter().map(|slot| slot.shader.clone()).collect()
    }

    /// Whether a fault was injected. A delivery build has none unless it is a
    /// seeded check build.
    pub(crate) fn fault(&self, fault: RenderFault) -> bool {
        cfg!(any(debug_assertions, exact_post_seed)) && self.faults & (1 << fault as u32) != 0
    }

    /// Breaks a behaviour on purpose, for a check to refuse.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn inject(&mut self, fault: RenderFault) {
        self.faults |= 1 << fault as u32;
        self.gpu.faults = self.faults;
        for slot in &mut self.slots {
            slot.store.faults = self.faults;
            if fault == RenderFault::RevisionNearItsLimit {
                slot.store.revision = u64::MAX - 2;
            }
        }
        self.poses.seed_sets(
            self.fault(RenderFault::AllocatingPoseSets),
            self.fault(RenderFault::DensePoseSets),
        );
        self.poses.instances.collide = self.fault(RenderFault::InstanceTakesEntitySlot);
        self.poses
            .seed_reads(self.fault(RenderFault::UncountedPoseReads));
        self.poses.set_faults(
            self.fault(RenderFault::ScanFreeRuns),
            self.fault(RenderFault::OmitMapWriteLookups),
            self.fault(RenderFault::ExtraPoseLookup),
        );
        self.sort
            .set_fault(if self.fault(RenderFault::AllocateSort) {
                exact_game_core::data::SortFault::Allocate
            } else {
                exact_game_core::data::SortFault::None
            });
    }

    /// Breaks the browser post picture in its seeded release build.
    #[doc(hidden)]
    #[cfg(all(not(debug_assertions), exact_post_seed))]
    pub fn inject(&mut self, fault: RenderFault) {
        assert_eq!(fault, RenderFault::PostSkipped);
        self.faults |= 1 << fault as u32;
    }

    /// The seat a view is kept under.
    pub(crate) fn id(&self, view: &View) -> ViewId {
        match self.fault(RenderFault::AllViewsOne) {
            true => ViewId(0),
            false => view.id(),
        }
    }

    /// Whether the simulation is another, or its look store started over (a
    /// restore, a load), since the renderer last read it.
    #[inline(always)]
    fn starts_over(&self, sim: &Sim) -> bool {
        self.lifetime.as_ref() != Some(sim.lifetime()) || sim.looks().starts_over(self.serial)
    }

    /// After each present, and after each run of a view: reads what changed since
    /// the last sync (poses by marks, looks by their stores' changes, breaks) and
    /// marks the uploads, which the next frame carries. Its work is in proportion
    /// to what changed. A sync with nothing presented and no view run since the
    /// last does nothing.
    ///
    /// A new tick turns the upload buffers; a same-tick present replaces only
    /// the current buffer. Breaks write both. Logical poses remain independent
    /// of that rotation, so comparisons and producer reads see the latest value.
    /// Changed owners are routed to their record subscriptions and retained per
    /// producer and scope until consumed. Each supplied view has run `Sim::view`.
    ///
    /// # Panics
    /// When the simulation presented twice since the last sync, so the pose
    /// before would be an older tick's; nothing is read then.
    pub fn sync(&mut self, sim: &Sim, views: &[&View]) {
        self.read(sim, &mut views.iter().copied());
    }

    fn read(&mut self, sim: &Sim, views: &mut dyn Iterator<Item = &View>) {
        let looks = sim.looks();
        let same = self.lifetime.as_ref() == Some(sim.lifetime());
        // An emptied store is read from its start; any other second present was missed.
        let restored = looks.starts_over(looks.serial().saturating_sub(2));
        if same && looks.serial() > self.serial + 1 && !restored {
            crate::refusal::missed_present(looks.serial() - self.serial);
        }
        let before = self.counters;
        self.moved_entities.clear();
        if self.fault(RenderFault::SharedPoseList) {
            for slot in &mut self.slots {
                slot.moved.clear();
                slot.store.clear_pending();
            }
        }
        if !same || looks.serial() != self.serial {
            self.read_world(sim, same);
        }
        let world = self.counters;
        for view in views {
            self.read_view(sim, view);
        }
        let views = self.counters;
        self.counters.bytes_uploaded += self.poses.finish(
            self.fault(RenderFault::StalePose),
            self.fault(RenderFault::PoseRunSlotBySlot),
        );
        self.last_sync = self.counters.bytes_uploaded - before.bytes_uploaded;
        // A record removed marks no byte of its own and still changes the picture.
        if world != before || self.counters != views {
            self.epoch += 1;
        }
    }

    fn observed(&self, slot: u32) -> Pose {
        if self.fault(RenderFault::PhysicalPoseComparison) {
            self.poses.pair(slot).1
        } else {
            self.state.get(slot)
        }
    }

    fn write_pose(&mut self, slot: u32, pose: Pose, breaks: bool) {
        if self.state.used(slot) {
            self.state.set(slot, pose);
            if cfg!(debug_assertions) {
                self.counters.logical_pose_writes += 1;
            }
        }
        self.counters.bytes_uploaded += self.poses.write(slot, &pose, breaks);
    }

    fn moved(&mut self, slot: u32, pose: &Pose) {
        if self.fault(RenderFault::ProbeEveryMover) {
            self.moved_entities.push(slot);
        }
        self.state
            .notify(slot, pose, &mut self.slots, &mut self.counters, self.faults);
    }

    fn write_entity_pose(&mut self, index: u32, pose: Pose, breaks: bool, check_moved: bool) {
        if check_moved && self.observed(index) != pose {
            self.moved(index, &pose);
        }
        self.write_pose(index, pose, breaks);
        self.counters.poses_written += 1;
    }

    fn write_present_run(&mut self, start: u32, values: &[WorldPose], breaks: bool) {
        let (at, len, faults) = (start as usize, values.len(), self.faults);
        let notify = self.state.sub_count > 0
            && (at < self.state.world_sub.len() || at < self.state.extra[0].len());
        if notify && self.state.logical[0].len() < at + len {
            self.state.logical[0].resize(at + len, Pose::IDENTITY);
        }
        let (state, slots, counters) = (&mut self.state, &mut self.slots, &mut self.counters);
        #[cfg(debug_assertions)]
        let repeat_first = faults & (1 << RenderFault::PoseRunRepeatsFirst as u32) != 0;
        let marked = self
            .poses
            .write_entity_run(start, len as u32, breaks, |dst| {
                for (k, (value, out)) in values
                    .iter()
                    .zip(dst.chunks_exact_mut(POSE_BYTES))
                    .enumerate()
                {
                    #[cfg(debug_assertions)]
                    let value = if repeat_first { &values[0] } else { value };
                    let pose = &value.0;
                    if notify && state.used((at + k) as u32) {
                        if state.logical[0][at + k] != *pose {
                            state.notify((at + k) as u32, pose, slots, counters, faults);
                        }
                        state.logical[0][at + k] = *pose;
                        if cfg!(debug_assertions) {
                            counters.logical_pose_writes += 1;
                        }
                    }
                    encode_into(pose, out);
                }
            });
        self.counters.bytes_uploaded += marked;
        self.counters.poses_written += len as u64;
    }

    /// Reads the simulation's poses and looks.
    fn read_world(&mut self, sim: &Sim, same: bool) {
        let looks = sim.looks();
        // A restore rereads every look and breaks every replaced pose.
        let over = !same || looks.starts_over(self.serial);
        if over || sim.tick() != self.tick || self.fault(RenderFault::CountsPresents) {
            self.poses.turn();
        }
        if !same {
            self.lifetime = Some(sim.lifetime().clone());
            self.revision = Revision(0);
            self.poses.forget_entities();
            self.state.logical[0].fill(Pose::IDENTITY);
        }
        let world = sim.world();
        let wants_poses = self
            .slots
            .iter()
            .any(|s| s.registered.wants_poses || s.registered.pose_order.is_some());
        let mut breaks = std::mem::take(&mut self.breaks);
        breaks.clear();
        breaks.extend(looks.breaks().iter().map(|entity| entity.index));
        exact_game_core::data::shared_sort_by_key_with(&mut breaks, &mut self.sort, |&i| i as u64);
        breaks.dedup();
        let pages = world.pages::<WorldPose>();
        #[cfg(debug_assertions)]
        if self.fault(RenderFault::RemovedSpans) {
            for (page, span) in world.changed_pages::<WorldPose>(self.revision) {
                for row in span {
                    std::hint::black_box(pages.page(page).and_then(|p| p.get(row)));
                    self.counters.pose_rows_visited += 1;
                }
            }
        }
        let uncounted_absences = self.fault(RenderFault::UncountedPoseAbsences);
        #[cfg(debug_assertions)]
        let allocator_probe = self.fault(RenderFault::PoseAllocatorPerRow);
        #[cfg(debug_assertions)]
        let presence_probe = self.fault(RenderFault::PosePresencePerRow);
        let all_present = self.fault(RenderFault::PoseDenseAllPresent);
        let linear = self.fault(RenderFault::LinearBreakSearch);
        let slot_by_slot = linear
            || self.fault(RenderFault::PoseRunSlotBySlot)
            || self.fault(RenderFault::PhysicalPoseComparison)
            || self.fault(RenderFault::ProbeEveryMover)
            || self.fault(RenderFault::InstanceTakesEntitySlot);
        #[cfg(debug_assertions)]
        if self.fault(RenderFault::UploadWhole) {
            world.query::<&WorldPose>().for_each_entity(|e, pose| {
                if cfg!(debug_assertions) {
                    self.counters.pose_rows_visited += 1;
                }
                let broken = break_search(&breaks, e.index, linear).0;
                self.write_entity_pose(e.index, pose.0, over || broken, wants_poses);
            });
        }
        if !self.fault(RenderFault::UploadWhole) {
            let (per, mut break_at) = (pages.rows(), 0);
            for (number, words, whole) in pages.changed(self.revision) {
                let page = pages.page(number);
                // Sixteen changed rows amortize run dispatch on a partial page.
                let dense = !slot_by_slot
                    && (whole || words.iter().map(|w| w.count_ones()).sum::<u32>() >= 16);
                let mut visit = |index: u32, values: &[WorldPose]| {
                    let present = !values.is_empty();
                    let count = values.len().max(1) as u32;
                    #[cfg(debug_assertions)]
                    if allocator_probe {
                        for index in index..index + count {
                            std::hint::black_box(world.alive(exact_game_core::Entity {
                                index,
                                generation: 0,
                            }));
                        }
                    }
                    #[cfg(debug_assertions)]
                    if presence_probe {
                        for index in index..index + count {
                            std::hint::black_box(pages.get(index));
                        }
                    }
                    if (!dense || !present && !uncounted_absences) && cfg!(debug_assertions) {
                        self.counters.pose_rows_visited += 1;
                    }
                    if !present {
                        if !self.fault(RenderFault::KeepsRemovedPose) && self.poses.holds(index) {
                            if wants_poses {
                                self.moved(index, &Pose::IDENTITY);
                            }
                            self.write_pose(index, Pose::IDENTITY, true);
                        }
                    } else if slot_by_slot {
                        let pose = pages.get(index).expect("a present marked pose").0;
                        let broken = break_search(&breaks, index, linear).0;
                        self.write_entity_pose(index, pose, over || broken, wants_poses);
                    } else {
                        let first = index;
                        let mut index = index;
                        let end = index + count;
                        while index < end {
                            while break_at < breaks.len() && breaks[break_at] < index {
                                break_at += 1;
                            }
                            let broken = over || breaks.get(break_at) == Some(&index);
                            let next = if over {
                                end
                            } else if broken {
                                index + 1
                            } else {
                                end.min(breaks.get(break_at).copied().unwrap_or(end))
                            };
                            self.write_present_run(
                                index,
                                &values[(index - first) as usize..(next - first) as usize],
                                broken,
                            );
                            index = next;
                        }
                    }
                };
                for (w, &word) in words[..per / 64].iter().enumerate() {
                    let presence = page.as_ref().map_or(0, |p| p.word(w));
                    let mut bits = if dense { word & !presence } else { word };
                    while bits != 0 {
                        let row = bits.trailing_zeros() as usize;
                        visit(
                            (number * per + w * 64 + row) as u32,
                            if presence >> row & 1 != 0 {
                                std::slice::from_ref(
                                    page.as_ref()
                                        .unwrap()
                                        .get(w * 64 + row)
                                        .expect("a present marked pose"),
                                )
                            } else {
                                &[]
                            },
                        );
                        bits &= bits - 1;
                    }
                }
                if dense {
                    if let Some(page) = page {
                        let mut copy = |range| {
                            page.for_each_run(range, |row, values| {
                                visit((number * per + row) as u32, values);
                            })
                        };
                        if whole || all_present {
                            copy(0..per);
                        } else {
                            let mut run = 0..0;
                            for (w, &word) in words[..per / 64].iter().enumerate() {
                                let mut bits = word;
                                while bits != 0 {
                                    let bit = bits.trailing_zeros() as usize;
                                    let len = (bits >> bit).trailing_ones() as usize;
                                    let start = w * 64 + bit;
                                    if run.end != start {
                                        if !run.is_empty() {
                                            copy(run);
                                        }
                                        run = start..start;
                                    }
                                    run.end = start + len;
                                    bits &= !(u64::MAX >> (64 - len) << bit);
                                }
                            }
                            if !run.is_empty() {
                                copy(run);
                            }
                        }
                    }
                }
            }
        }
        self.breaks = breaks;
        drop(pages);
        self.revision = world.revision();
        let since = same.then_some(self.serial);
        let mut known = std::mem::take(&mut self.known);
        self.read_looks(None, looks, since, &mut known, over, &world);
        self.known = known;
        (self.serial, self.tick) = (looks.serial(), sim.tick());
    }

    /// Reads one view's changed overlay, size and camera.
    fn read_view(&mut self, sim: &Sim, view: &View) {
        let id = self.id(view);
        let mut seat = self.seats.remove(ViewKey(id)).unwrap_or_default();
        let before = self.counters;
        let (looks, whole) = (view.looks(), self.fault(RenderFault::OverlayReadWhole));
        let (reset, changed) = self.post.map_or((false, true), |(_, hooks)| {
            (hooks.check)(self, sim, view, &mut seat)
        });
        let was = (seat.pixels, seat.camera, seat.before);
        seat.pixels = view.size_pixels();
        let moved = self
            .slots
            .iter()
            .any(|s| s.moved.binary_search_by_key(&Some(id), |m| m.0).is_ok());
        if seat.serial != Some(looks.serial()) || whole || moved || reset {
            let since = seat.serial.filter(|_| !whole && !reset);
            self.read_looks(Some(id), looks, since, &mut seat.known, false, &sim.world());
            seat.serial = Some(looks.serial());
        }
        seat.tick = Some(sim.tick());
        (seat.camera, seat.before) = view
            .camera()
            .map_or((None, None), |(now, before)| (Some(*now), before.copied()));
        seat.rig_moving = view.rig_moving();
        if let Some((_, hooks)) = self.post {
            (hooks.schedule)(self, id, &mut seat);
        }
        if (self.counters != before && (changed || moved))
            || was != (seat.pixels, seat.camera, seat.before)
        {
            seat.epoch += 1;
        }
        self.seats.set(ViewKey(id), seat);
    }

    /// Reads the rows of one look store that changed since `since`, or every row
    /// when the store started over, and has each row's producer draw it. `known`
    /// is the rows a producer was given: when the store started over, each is
    /// given again, with its value now or as gone.
    fn read_looks(
        &mut self,
        scope: Scope,
        looks: &Looks,
        since: Option<u64>,
        known: &mut OrderedSet<(Owner, u64)>,
        breaks: bool,
        world: &exact_game_core::Read,
    ) {
        let tick = world.tick();
        let over = since.is_none_or(|since| looks.starts_over(since));
        let given = match over {
            true => std::mem::take(known),
            false => OrderedSet::new(),
        };
        let mut rows = Rows::new();
        for (owner, look) in given.iter() {
            rows.push(&self.producer_of, LookRow::Known(owner, *look));
        }
        for change in looks.changes(since.unwrap_or(0)) {
            if change.look() != Place::ID && !self.producer_of.contains_key(change.look()) {
                continue;
            }
            match change.change() {
                Change::Added => drop(known.insert((change.owner().clone(), change.look()))),
                Change::Removed => drop(known.remove(&(change.owner().clone(), change.look()))),
                Change::Changed => {}
            }
            rows.push(&self.producer_of, LookRow::Changed(change));
        }
        if over {
            for rows in &mut rows.by {
                exact_game_core::data::shared_sort_by_with(rows, &mut self.sort, |a, b| {
                    a.order().cmp(&b.order())
                });
                rows.dedup_by(|a, b| a.key() == b.key());
            }
        }
        // With no changed look, a producer is still synced when one of its owners moved.
        if rows.by.iter().all(Vec::is_empty)
            && rows.placed.is_empty()
            && self.slots.iter().all(|slot| {
                slot.moved.is_empty() && !(scope.is_some() && slot.registered.post.is_some())
            })
            && !self.fault(RenderFault::ProbeEveryMover)
        {
            self.reorder_scope(scope);
            return;
        }
        self.draw_looks(
            scope,
            looks,
            rows,
            breaks,
            (false, over),
            (tick, Some(world)),
        );
        self.reorder_scope(scope);
    }

    fn reorder_scope(&mut self, scope: Scope) {
        let to_end = self.fault(RenderFault::OrderToItsEnd);
        let state = &self.state;
        for slot in &mut self.slots {
            let (bytes, writes) = slot.store.reorder(scope, |pose| state.get(pose), to_end);
            self.counters.bytes_uploaded += bytes;
            self.counters.records_written += writes;
            #[cfg(debug_assertions)]
            {
                self.counters.order_entries_written += bytes / 4;
            }
        }
    }

    /// Has each row's producer turn it into records, then places the instances.
    fn draw_looks<'a>(
        &mut self,
        scope: Scope,
        looks: &'a Looks,
        rows: Rows<'a>,
        breaks: bool,
        state: (bool, bool),
        source: (Tick, Option<&exact_game_core::Read>),
    ) {
        let (tick, world) = source;
        let (gone, starts_over) = state;
        let Rows { mut by, mut placed } = rows;
        by.resize_with(self.slots.len(), Vec::new);
        for owner in &placed {
            if let Some(slot) = self.poses.slot(&(scope, owner.clone())) {
                let now = looks
                    .row::<Place>(owner)
                    .filter(|_| !gone)
                    .map_or(Pose::IDENTITY, |(place, _)| place.0);
                if self.observed(slot) != now {
                    self.moved(slot, &now);
                }
            }
        }
        let faults = [
            RenderFault::Unsorted,
            RenderFault::OrderToItsEnd,
            RenderFault::OwnPosesSnap,
            RenderFault::UncheckedAllocation,
        ];
        let faults = faults.map(|fault| self.fault(fault));
        let tie_by_slot = self.fault(RenderFault::TieBySlot);
        let scan = self.fault(RenderFault::PoseScan);
        #[cfg(debug_assertions)]
        let physical = self.fault(RenderFault::PhysicalPoseComparison);
        #[cfg(debug_assertions)]
        let probe_all = self.fault(RenderFault::ProbeEveryMover);
        let search = self.fault(RenderFault::SearchChangedLook);
        let cached = self.fault(RenderFault::CachedOwnerPose);
        let stale_owner = self.fault(RenderFault::StaleOwnerGeneration);
        // Bounded by the world's scope plus the renderer's attached views.
        let mut shared = KeySet::new();
        for (producer, (slot, rows)) in self.slots.iter_mut().zip(&by).enumerate() {
            #[cfg(debug_assertions)]
            let stale: Vec<_> = rows
                .iter()
                .filter(|_| physical)
                .filter_map(|row| match row.key().0 {
                    Owner::Entity(e) => Some((e.index, self.poses.pair(e.index).1)),
                    _ => None,
                })
                .collect();
            let pose = |owner: &Owner| match owner {
                Owner::Entity(e) if !stale_owner && !world.is_some_and(|world| world.alive(*e)) => {
                    Pose::IDENTITY
                }
                Owner::Entity(e) => {
                    #[cfg(debug_assertions)]
                    if let Some((_, pose)) = stale.iter().find(|s| s.0 == e.index) {
                        return *pose;
                    }
                    if cached || self.state.used(e.index) {
                        self.state.get(e.index)
                    } else {
                        self.poses.entities.latest(e.index)
                    }
                }
                Owner::Instance { .. } => looks
                    .row::<Place>(owner)
                    .filter(|_| !gone)
                    .map_or(Pose::IDENTITY, |(place, _)| place.0),
            };
            let mut moved = Vec::new();
            if slot.registered.wants_poses || slot.registered.pose_order.is_some() {
                #[cfg(debug_assertions)]
                if probe_all {
                    for index in &self.moved_entities {
                        std::hint::black_box(slot.store.get(&(
                            scope,
                            Owner::Entity(exact_game_core::Entity {
                                index: *index,
                                generation: 0,
                            }),
                            0,
                        )));
                        self.counters.producer_pose_probes += 1;
                    }
                }
                let start = slot.moved.partition_point(|m| m.0 < scope);
                let end = slot.moved.partition_point(|m| m.0 <= scope);
                moved.extend(
                    slot.moved
                        .drain(start..end)
                        .map(|(_, owner)| (owner.clone(), pose(&owner))),
                );
                if cfg!(debug_assertions) {
                    self.counters.producer_pose_visits += moved.len() as u64;
                    if scan && !moved.is_empty() {
                        for _ in slot.store.drawn(scope) {
                            self.counters.producer_pose_visits += 1;
                        }
                    }
                }
            }
            if rows.is_empty()
                && moved.is_empty()
                && !(scope.is_some() && slot.registered.post.is_some())
            {
                continue;
            }
            slot.store.tie_by_slot = tie_by_slot;
            let changes = Changes {
                looks,
                rows,
                gone,
                search,
                moved: &moved,
                pose: (slot.registered.wants_poses || slot.registered.pose_order.is_some())
                    .then_some(&pose as &dyn Fn(&Owner) -> Pose),
                tick,
                starts_over,
            };
            let mut records = Records {
                store: &mut slot.store,
                scope,
                poses: &mut self.poses.instances,
                geometry: &mut slot.registered.geometry,
                counters: &mut self.counters,
                producer: slot.registered.name,
                owner: slot.registered.owner,
                renderer: self.identity,
                payload: slot.registered.payload,
                faults,
                shared: &mut shared,
            };
            slot.producer.sync(&changes, &mut records);
            self.state.update(
                producer,
                &mut slot.store,
                &self.poses.entities,
                &mut self.counters,
            );
        }
        if !self.fault(RenderFault::SharedAsleep) {
            if !shared.is_empty() && self.fault(RenderFault::OverlayWakesAll) {
                shared.insert(ScopeKey(None));
            }
            for scope in shared.iter() {
                match scope.0 {
                    None => self.epoch = self.epoch.wrapping_add(1),
                    Some(id) => {
                        if let Some(seat) = self.seats.get_mut(ViewKey(id)) {
                            seat.epoch += 1;
                        }
                    }
                }
            }
        }
        // An instance's slot holds its `Place`: written when the place changes,
        // and when a record first takes the slot. One that has no place, or lost
        // it, holds the identity.
        placed.extend(self.poses.taken().into_iter().map(|(_, owner)| owner));
        exact_game_core::data::shared_sort_by_with(&mut placed, &mut self.sort, Ord::cmp);
        placed.dedup();
        for owner in placed {
            let Some(slot) = self.poses.slot(&(scope, owner.clone())) else {
                continue;
            };
            match looks.row::<Place>(&owner).filter(|_| !gone) {
                Some((place, _)) => self.write_pose(slot, place.0, breaks),
                None if self.fault(RenderFault::KeepsRemovedPose) => {}
                None => self.write_pose(slot, Pose::IDENTITY, true),
            }
        }
    }

    /// What a host calls: steps the simulation `n` ticks, and after each of the
    /// two presents runs each view's `view` (`Sim::view`) and syncs, so both
    /// generations of every pose and camera are the last two ticks'. A host then
    /// calls [`Renderer::frame`] for each view; nothing else is needed to draw.
    /// With `n` zero it presents the simulation as it is, which changes nothing
    /// when nothing was edited.
    ///
    /// When the simulation started over (a restore, a load, another simulation),
    /// it is read before it steps, so the first tick after is drawn between the
    /// restored poses and the next.
    pub fn advance(
        &mut self,
        sim: &mut Sim,
        views: &mut [&mut View],
        n: u64,
        settings: &Settings,
    ) -> PresentReport {
        let over = self.starts_over(sim) && !self.fault(RenderFault::AdvanceUnread);
        if over {
            for view in views.iter_mut() {
                sim.prepare_view(view, settings);
            }
            self.read(sim, &mut views.iter().map(|view| &**view));
        }
        let last = sim.tick().0 + n;
        let mut read = |sim: &Sim, views: &mut [&mut View]| {
            let skipped = sim.tick().0 != last && self.fault(RenderFault::ViewsRunOnce);
            for view in views.iter_mut().filter(|_| !skipped) {
                sim.view(view, settings);
            }
            self.read(sim, &mut views.iter().map(|view| &**view));
        };
        sim.advance_views(views, n, settings, &mut read)
    }

    /// Records the blended phase visited to order them, its sorts, the orders
    /// it keeps, and the batches it compared, spans it visited and allocations
    /// it made to find whether an order holds; development builds only.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn blended_work(&self) -> [u64; 6] {
        self.blended.as_ref().map_or([0; 6], |b| b.1.work())
    }

    /// As [`Renderer::advance`], with `around` called before and after each tick
    /// ([`Sim::advance_around`]): a host with a tape presents what one without presents.
    /// It is apart from `advance`, and generic over `around`, so a host with no tape
    /// compiles none of it.
    pub fn advance_around(
        &mut self,
        sim: &mut Sim,
        views: &mut [&mut View],
        n: u64,
        settings: &Settings,
        around: &mut impl FnMut(&mut Sim, bool) -> bool,
    ) -> PresentReport {
        let over = self.starts_over(sim) && !self.fault(RenderFault::AdvanceUnread);
        if over {
            for view in views.iter_mut() {
                sim.prepare_view(view, settings);
            }
            self.read(sim, &mut views.iter().map(|view| &**view));
        }
        let last = sim.tick().0 + n;
        let mut read = |sim: &Sim, views: &mut [&mut View]| {
            let skipped = sim.tick().0 != last && self.fault(RenderFault::ViewsRunOnce);
            for view in views.iter_mut().filter(|_| !skipped) {
                sim.view(view, settings);
            }
            self.read(sim, &mut views.iter().map(|view| &**view));
        };
        sim.advance_around(views, n, settings, &mut read, around)
    }

    /// Forgets a view: its overlay's records, their payloads and pose slots, and
    /// what was kept under its id. A host calls it when the view is gone.
    pub fn forget(&mut self, view: ViewId) {
        if let Some(pixel) = &mut self.pixel {
            pixel.forget(view);
        }
        let seat = self.seats.remove(ViewKey(view));
        let Some(seat) = seat.filter(|_| !self.fault(RenderFault::ForgetKeeps)) else {
            return;
        };
        if let Some((_, hooks)) = self.post {
            (hooks.forget)(self, view, &seat);
        }
        for slot in &mut self.slots {
            slot.producer.forget_view(view);
        }
        if let Some((_, blended)) = &mut self.blended {
            blended.forget(view.0);
        }
        let mut rows = Rows::new();
        for (owner, look) in seat.known.iter() {
            rows.push(&self.producer_of, LookRow::Known(owner, *look));
        }
        self.draw_looks(
            Some(view),
            &Looks::default(),
            rows,
            false,
            (true, true),
            (self.tick, None),
        );
        // What a producer left of the view goes too.
        for (producer, slot) in self.slots.iter_mut().enumerate() {
            for key in slot.store.keys(Some(view)) {
                slot.store.remove(&key, &mut self.poses.instances, false);
            }
            self.state.update(
                producer,
                &mut slot.store,
                &self.poses.entities,
                &mut self.counters,
            );
            slot.store.pending.erase(ScopeKey(Some(view)));
        }
        self.counters.bytes_uploaded += self.poses.finish(false, false);
    }

    /// After a lost device: forgets every handle and rebuilds in the new
    /// generation. The next frame makes everything again and writes every buffer
    /// whole.
    pub fn rebuild(&mut self, generation: u32) {
        if self.fault(RenderFault::RebuildKeepsHandles) {
            return;
        }
        let bound = self.gpu.bound;
        #[cfg(debug_assertions)]
        {
            self.counters.layer_bytes += self.gpu.layer_bytes;
        }
        self.gpu = Gpu::new(generation);
        (self.gpu.faults, self.gpu.bound) = (self.faults, bound);
        // The producers keep what was written: every layer is written again, in
        // rectangles whose rows fit the bound.
        if let Some(hooks) = self
            .layers
            .filter(|_| !self.fault(RenderFault::RebuildAsksNobody))
        {
            (hooks.rebuild)(&mut self.gpu, &self.slots);
        }
        if let Some(pixel) = &mut self.pixel {
            pixel.rebuild();
        }
        self.seats.for_each_mut(|_, seat| seat.stamp = None);
        self.epoch += 1;
    }

    /// Work done since the renderer was made.
    pub fn counters(&self) -> RenderCounters {
        #[allow(unused_mut)]
        let mut counters = self.counters;
        #[cfg(debug_assertions)]
        {
            counters.layer_bytes += self.gpu.layer_bytes;
        }
        #[cfg(debug_assertions)]
        {
            counters.order_keys_evaluated = self
                .slots
                .iter()
                .map(|s| s.store.order_keys_evaluated)
                .sum();
            counters.record_key_comparisons =
                self.slots.iter().map(|s| s.store.key_comparisons()).sum();
            let uses = self.slots.iter().map(|s| s.store.uses_counted.get());
            counters.record_uses_counted = uses.sum();
            let (v, l, w, s) = self.poses.counters();
            (counters.pose_set_visits, counters.pose_set_lookups) = (v, l);
            (counters.pose_mirror_writes, counters.free_run_steps) = (w, s);
        }
        #[cfg(debug_assertions)]
        {
            (
                counters.named_targets_made,
                counters.named_targets_released,
                counters.named_targets_visited,
            ) = self.gpu.named_counts();
        }
        counters
    }
}

fn break_search(breaks: &[u32], index: u32, linear: bool) -> (bool, u64) {
    if linear {
        let mut comparisons = 0;
        let found = breaks.iter().any(|value| {
            comparisons += 1;
            *value == index
        });
        return (found, comparisons);
    }
    let (mut low, mut high, mut comparisons) = (0, breaks.len(), 0);
    while low < high {
        let mid = low + (high - low) / 2;
        comparisons += 1;
        match breaks[mid].cmp(&index) {
            std::cmp::Ordering::Less => low = mid + 1,
            std::cmp::Ordering::Greater => high = mid,
            std::cmp::Ordering::Equal => return (true, comparisons),
        }
    }
    (false, comparisons)
}

#[cfg(all(test, debug_assertions))]
mod counted_membership {
    use super::break_search;

    fn law(linear: bool) -> Result<Vec<(usize, u64, u64)>, String> {
        [1_000usize, 64_000]
            .into_iter()
            .map(|n| {
                let breaks = (0..n as u32).collect::<Vec<_>>();
                let comparisons = (0..n as u32)
                    .map(|index| break_search(&breaks, index, linear).1)
                    .sum();
                let bound = n as u64 * (usize::BITS - n.leading_zeros()) as u64;
                if comparisons > bound {
                    return Err(format!("N = {n}: {comparisons} comparisons exceed {bound}"));
                }
                Ok((n, comparisons, bound))
            })
            .collect()
    }

    #[test]
    fn break_membership_is_logarithmic_at_both_sizes() {
        let readings = law(false).unwrap();
        eprintln!("break membership: {readings:?}");
    }
    #[test]
    fn seeded_linear_break_membership_is_refused() {
        assert!(law(true).unwrap_err().contains("comparisons exceed"));
    }
}

type PoseUser = (usize, Scope, Owner, Option<u32>, u32);
/// Logical poses and subscriptions kept separate from upload-buffer rotation.
/// A single world-scope pose-ordered record sits inline in `world_sub`.
#[derive(Default)]
struct PoseMap {
    logical: [Vec<Pose>; 2],
    world_sub: Vec<(u32, u32, u32)>,
    extra: [Vec<Vec<PoseUser>>; 2],
    sub_count: usize,
}

impl PoseMap {
    fn used(&self, slot: u32) -> bool {
        let (r, i) = ((slot >> 31) as usize, (slot & 0x7fff_ffff) as usize);
        (r == 0 && self.world_sub.get(i).is_some_and(|s| s.2 != 0))
            || self.extra[r].get(i).is_some_and(|users| !users.is_empty())
    }

    fn set(&mut self, slot: u32, pose: Pose) {
        let (r, i) = ((slot >> 31) as usize, (slot & 0x7fff_ffff) as usize);
        self.logical[r].resize(self.logical[r].len().max(i + 1), Pose::IDENTITY);
        self.logical[r][i] = pose;
    }

    fn get(&self, slot: u32) -> Pose {
        let (r, i) = ((slot >> 31) as usize, (slot & 0x7fff_ffff) as usize);
        self.logical[r].get(i).copied().unwrap_or(Pose::IDENTITY)
    }

    #[inline]
    fn notify(
        &self,
        slot: u32,
        pose: &Pose,
        slots: &mut [Slot],
        counters: &mut RenderCounters,
        faults: u128,
    ) {
        let has = |f: RenderFault| cfg!(debug_assertions) && faults & (1 << f as u32) != 0;
        let (scan, eager) = (
            has(RenderFault::PoseScan),
            has(RenderFault::EvaluatePoseBeforeLook),
        );
        let fire = |s: &mut [Slot], c: &mut RenderCounters, p: usize, sc: Scope, r: u32| {
            if s[p].registered.pose_order_y
                && self.get(slot).translation.y == pose.translation.y
                && !has(RenderFault::PoseOrderEveryMove)
            {
                return;
            }
            if cfg!(debug_assertions) {
                c.producer_pose_probes += 1;
                c.producer_pose_visits += 1 + u64::from(scan) * s[p].store.drawn(sc).count() as u64;
            }
            s[p].store.moved(sc, r, pose, eager);
        };
        let (range, idx) = ((slot >> 31) as usize, (slot & 0x7fff_ffff) as usize);
        if range == 0 && idx < self.world_sub.len() && self.world_sub[idx].2 != 0 {
            let (p, r, _) = self.world_sub[idx];
            fire(slots, counters, p as usize, None, r);
        }
        for (p, scope, owner, rec, _) in self.extra[range].get(idx).into_iter().flatten() {
            if let Some(r) = rec {
                fire(slots, counters, *p, *scope, *r);
            } else {
                if cfg!(debug_assertions) {
                    counters.producer_pose_probes += 1;
                }
                let key = (*scope, owner.clone());
                if let Err(at) = slots[*p].moved.binary_search(&key) {
                    slots[*p].moved.insert(at, key);
                }
            }
        }
    }

    fn update(
        &mut self,
        producer: usize,
        store: &mut Store,
        entities: &crate::poses::Generations,
        counters: &mut RenderCounters,
    ) {
        for (scope, owner, pose, record, added) in store.owner_changes.drain(..) {
            let (r, i) = ((pose >> 31) as usize, (pose & 0x7fff_ffff) as usize);
            if r == 0 && added && !self.used(pose) {
                self.set(pose, entities.latest(pose));
                if cfg!(debug_assertions) {
                    counters.logical_pose_writes += 1;
                }
            }
            let step = |c: u32| if added { c + 1 } else { c - 1 };
            if let (0, None, Some(rec)) = (r, scope, record) {
                let cur = self.world_sub.get(i).copied().unwrap_or((0, 0, 0));
                let empty = cur.2 == 0 && added && self.extra[0].get(i).is_none_or(Vec::is_empty);
                if empty || (cur.2 > 0 && cur.0 as usize == producer && cur.1 == rec) {
                    self.world_sub
                        .resize(self.world_sub.len().max(i + 1), (0, 0, 0));
                    let next = step(cur.2);
                    self.world_sub[i] = (producer as u32, rec, next);
                    self.sub_count = self.sub_count + usize::from(empty) - usize::from(next == 0);
                    continue;
                }
            }
            self.extra[r].resize_with(self.extra[r].len().max(i + 1), Vec::new);
            let users = &mut self.extra[r][i];
            let found = users
                .iter()
                .position(|u| u.0 == producer && u.1 == scope && u.2 == owner && u.3 == record);
            if let Some(p) = found {
                users[p].4 = step(users[p].4);
                if users[p].4 == 0 {
                    users.remove(p);
                    self.sub_count -= 1;
                }
            } else {
                assert!(added, "add a pose user before removing it");
                users.push((producer, scope, owner, record, 1));
                self.sub_count += 1;
            }
        }
    }
}

/// The rows a sync gives each producer, and the owners whose places changed.
struct Rows<'a> {
    by: Vec<Vec<LookRow<'a>>>,
    placed: Vec<Owner>,
}

impl<'a> Rows<'a> {
    /// Allocates nothing until a row is pushed.
    fn new() -> Rows<'a> {
        Rows {
            by: Vec::new(),
            placed: Vec::new(),
        }
    }
    fn push(&mut self, producer_of: &KeyMap<u64, u32>, row: LookRow<'a>) {
        match producer_of.get(row.key().1) {
            Some(&producer) => {
                let at = producer as usize;
                if self.by.len() <= at {
                    self.by.resize_with(at + 1, Vec::new);
                }
                self.by[at].push(row);
            }
            None => self.placed.push(row.key().0.clone()),
        }
    }
}
