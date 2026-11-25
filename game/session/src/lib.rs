//! One session: a world, its renderer, its views and what leaves the world (LLP 1183
//! D10, D11; LLP 1183.000 F2, F3, F8). The browser's shell and the window's shell
//! each hold one, and reach the world only through it. It holds no window, browser,
//! clock source or thread, and is `!Send`, as a `Sim` is.
//!
//! Every operation runs under one driver: a panic poisons the session, the call that
//! panicked returns its message, and every later call the poisoned refusal. A host
//! that cannot catch a panic (a page whose panics abort) reads `poisoned` after it.
#![forbid(unsafe_code)]
mod clock;
mod deliver;
#[doc(hidden)]
pub mod refusal;
mod report;

pub use arrive::{Arrive, BOUND};
pub use clock::Clock;
pub use deliver::Seed as DeliverySeed;
pub use deliver::{Entry, Reader, Unread, KEPT};
pub use devices::PointerButton;
pub use devices::{At, Bindings, DeviceEvent, GamepadAxis, GamepadButton, Held, Pad};
pub use exact_game_core as core;
pub use exact_game_render_core::Renderer;
pub use refusal::Refusal;

use exact_game_core::{data, Game, Identity, InputEvent, Settings, Sim, Size, Tick, View, ViewId};
use exact_game_render_core::{LookReport, HANDLE_BASE, TARGET_FORMAT};
use exact_gpu_device::{Capabilities, Command, Frame, Handle, Kind, PresentTarget, SampleCount};
use exact_gpu_device::{SurfaceId, TextureDesc, TextureUsage};
#[cfg(not(target_arch = "wasm32"))]
use std::panic::{catch_unwind, AssertUnwindSafe};

#[cfg(not(target_arch = "wasm32"))]
type NativeNew = fn(Box<dyn std::any::Any>, u64, Identity) -> Result<Sim, Refusal>;
/// A native start's producer registration, retained until the session is made.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub type NativeProducers = std::sync::Arc<dyn Fn(&mut Renderer) + Send + Sync>;

/// The ticks one reading of the clock may run: after a stall, no more.
pub const CAP: u64 = 4;
/// The most pixels a view's target has a side.
pub const MOST: u32 = 8192;

/// A mutation a check must refuse, kept as a test (LLP 1177.010 W1). A release
/// build ignores it.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    /// Sizes are pixels that must be whole, divided by the scale for points.
    OldSizeRule,
    /// A target's side is truncated, not rounded.
    Truncates,
    /// A target is as many pixels as its view has points.
    TargetInPoints,
    /// A resize keeps the old scale.
    ResizeIgnoresScale,
    /// The world is made without the game's identity.
    IdentityDropped,
    /// A load takes a save of any game.
    LoadAnyIdentity,
    /// A load starts the game over.
    LoadStartsOver,
    /// A frame's phase is read from the wall clock.
    WallPhase,
    /// A poisoned session's next call runs.
    ClearsPoison,
    /// The clock's readings may go back.
    ReadsGoBack,
    /// The cap is applied to the sum owed, and the fraction is dropped.
    CapsTheSum,
    /// Rest does not stop the clock: the time at rest is played after it.
    RestKeepsTime,
    /// The time owed is summed without saturating.
    SumOverflows,
    /// A game's identity is the default, zero, whatever the game states.
    DefaultIdentity,
    /// A resize to the size and scale a view has makes its target again.
    ResizeRemakes,
    /// The browser's shell runs a game's inspection outside the session's guard.
    Unguarded,
    /// The browser's shell drops the part of a millisecond of the time it is given.
    TimeTruncated,
    /// A load replaces the world before the readers' queue learns which it replaces.
    LateBind,
    /// A device event is stamped with the tick after the next.
    StampLate,
    /// A loss of focus releases nothing.
    FocusKeepsHeld,
    /// A pointer's half sixty-fourth rounds away from zero.
    PointerRoundsAway,
    /// A contact is kept where it was pressed, not where it was last read.
    ContactKeepsPress,
    /// A gamepad's buttons and axes go to the keyboard's connection.
    PadOnKeys,
    /// A gamepad that leaves releases nothing.
    LeaveForgets,
    /// A rebinding admits none of the releases it causes.
    RebindDropsReleases,
    /// Resumed controls are admitted as presses again.
    ResumeAdmits,
    /// A load keeps the device rules of the world it replaced.
    LoadKeepsDevices,
    /// A rewind forgets what is held.
    RewindForgetsHeld,
    /// A device rebuilt forgets what is held.
    RebuildForgetsHeld,
    /// The hub visits every binding for each event.
    HubScansAll,
    /// What the hub makes of an event is a list of its own.
    RawAllocates,
    /// A held contact is resumed as it was last read, not as a contact begun.
    ContactResumedAsRead,
    /// A pad's buttons are not held.
    PadButtonsNotHeld,
    /// A pad's axes are not held.
    PadAxesNotHeld,
    /// What a pad held is held after it leaves.
    LeftPadHeld,
    /// Resumed pads join player zero.
    PadsResumedOnePlayer,
    /// A rebinding keeps a pad's axes held that the hub lets go of.
    RebindKeepsAxes,
    /// Resume data is told the hub unchecked.
    ResumeDataUnchecked,
    /// Resume data made under other bindings is resumed as if made under these.
    ResumeIgnoresBindings,
    /// Resume data is checked after the rules start over.
    ResumeChecksLate,
    /// A restored world is not reconciled with the hub.
    RestoreCallsNobody,
    /// A reconciliation presses what the hub holds and the world does not.
    ReconcilePresses,
    /// A reconciliation leaves the world's axes as they are.
    ReconcileSkipsAxes,
    /// A reconciliation leaves the world's contacts as they are.
    ReconcileSkipsContacts,
    /// Device rules are installed as if the world were reconciled with them.
    InstalledSettled,
    /// A live start leaves the controls held by its save stuck.
    LiveResumeDoesNothing,
    /// A live resume chooses releases at the first tick instead of when marked.
    LiveResumeAtTick,
    /// The rules keep one pointer read for every view.
    OnePointer,
    /// A record arrives whatever its bytes hash to.
    DigestUnchecked,
    /// The world presents and a frame is drawn before `start` has arrived.
    ShowsArriving,
    /// A rebuilt device's layers are not written again from what the producers kept.
    LayersNotReplayed,
    /// The world presents once the rows of `start` are in the producers, and its
    /// frames write them to the device: no upload writes any.
    OpensAtCopy,
    /// A record's data is checked again at each step of its arrival.
    ChecksEachStep,
    /// A rebuilt device's layers are written again with the world presenting.
    RebuildLeavesGateOpen,
}
/// Where a world comes from: the game's identity (the digests of its logic and its
/// simulation content, LLP 1183.000 F7), its arguments in the core's encoding, its
/// seed, and the game's own functions, so one session serves every game.
pub struct Origin {
    pub identity: Identity,
    pub args: Vec<u8>,
    pub seed: u64,
    new: fn(&[u8], u64, Identity) -> Result<Sim, Refusal>,
    load: fn(&[u8]) -> Result<Sim, Refusal>,
    accepts: Option<fn(&Sim, Identity, Identity) -> bool>,
    producers: fn(&mut Renderer),
    #[cfg(not(target_arch = "wasm32"))]
    typed: Option<Box<dyn std::any::Any>>,
    #[cfg(not(target_arch = "wasm32"))]
    typed_new: Option<NativeNew>,
    #[cfg(not(target_arch = "wasm32"))]
    native_producers: Option<NativeProducers>,
}

impl Origin {
    /// Game `G` from `args` in the core's encoding, drawn by what `producers` adds.
    pub fn of<G: Game>(
        identity: Identity,
        args: Vec<u8>,
        seed: u64,
        producers: fn(&mut Renderer),
    ) -> Origin {
        Origin {
            identity,
            args,
            seed,
            new: |args, seed, identity| {
                let args = data::decode::<G::Args>(args)
                    .map_err(|e| refusal::bad_args(refusal::decode_error(e)))?;
                Sim::new::<G>(args, seed, identity).map_err(refusal::sim_error)
            },
            accepts: None,
            load: |bytes| {
                Sim::load::<G>(bytes).map_err(|e| refusal::load_failed(refusal::load_error(e)))
            },
            producers,
            #[cfg(not(target_arch = "wasm32"))]
            typed: None,
            #[cfg(not(target_arch = "wasm32"))]
            typed_new: None,
            #[cfg(not(target_arch = "wasm32"))]
            native_producers: None,
        }
    }

    /// Game `G`, which supplies content (LLP 1183.004 K19). A new history's
    /// `args` are the content it starts from, then its arguments in the core's
    /// encoding; a save to load is followed by the content it may name and that
    /// content's length as a `u32`. The content is a count, and for each a key
    /// (a resource, for a start) and its bytes as a length and the bytes.
    pub fn supplied<G: Game>(
        identity: Identity,
        args: Vec<u8>,
        seed: u64,
        producers: fn(&mut Renderer),
    ) -> Origin {
        let mut origin = Origin::of::<G>(identity, args, seed, producers);
        origin.new = |bytes, seed, identity| {
            let (source, starts, args) = supplied(bytes)?;
            let args = data::decode::<G::Args>(args)
                .map_err(|e| refusal::bad_args(refusal::decode_error(e)))?;
            Sim::new_with::<G>(args, seed, identity, &source, &starts).map_err(refusal::sim_error)
        };
        origin.load = |bytes| {
            let refused = |e| refusal::load_failed(refusal::load_error(e));
            let at = bytes.len().saturating_sub(4);
            let n = bytes[at..].try_into().map_or(0, u32::from_le_bytes) as usize;
            let save = at
                .checked_sub(n)
                .ok_or(exact_game_core::LoadError::NotASave);
            let save = save.map_err(refused)?;
            let (source, _, _) = supplied(&bytes[save..at])?;
            Sim::load_with::<G>(&bytes[..save], &source).map_err(refused)
        };
        origin
    }

    /// This origin drawn natively by `producers`, before any the session adds
    /// when it is given a catalogue ([`Session::shelve`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn drawn_by(self, producers: NativeProducers) -> Origin {
        let native_producers = Some(producers);
        Origin {
            native_producers,
            ..self
        }
    }

    /// Native game `G`, retaining its arguments for the first construction while
    /// keeping their encoding for a seeded restart and its save schema.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn native<G: Game>(
        identity: Identity,
        args: G::Args,
        seed: u64,
        producers: NativeProducers,
    ) -> Origin {
        Origin {
            identity,
            args: data::encode(&args),
            seed,
            new: |args, seed, identity| {
                let args = data::decode::<G::Args>(args)
                    .map_err(|e| refusal::bad_args(refusal::decode_error(e)))?;
                Sim::new::<G>(args, seed, identity).map_err(refusal::sim_error)
            },
            accepts: None,
            load: |bytes| {
                Sim::load::<G>(bytes).map_err(|e| refusal::load_failed(refusal::load_error(e)))
            },
            producers: |_| {},
            typed: Some(Box::new(args)),
            typed_new: Some(|args, seed, identity| {
                let args = *args
                    .downcast::<G::Args>()
                    .expect("the native origin keeps its game's arguments");
                Sim::new::<G>(args, seed, identity).map_err(refusal::sim_error)
            }),
            native_producers: Some(producers),
        }
    }
}

/// Content ahead of a supplying game's arguments or save ([`Origin::supplied`]):
/// the source holding it, each key with its digest, and the bytes after it.
type Supplied<'a> = (exact_game_core::Content, Vec<(u64, u64)>, &'a [u8]);

fn supplied(bytes: &[u8]) -> Result<Supplied<'_>, Refusal> {
    let refused = |e| refusal::bad_args(refusal::decode_error(e));
    let (source, mut keys) = (exact_game_core::Content::default(), Vec::new());
    let mut r = data::Reader::new(bytes);
    for _ in 0..r.count().map_err(refused)? {
        let key = r.u64().map_err(refused)?;
        keys.push((key, source.add(r.bytes().map_err(refused)?)));
    }
    Ok((source, keys, r.rest()))
}

/// A view's size in points, its pixels a point, and the target it draws to.
#[derive(Clone, Copy)]
pub struct Seat {
    pub size: Size,
    pub scale: f32,
    target: Handle<()>,
}

/// What one reading of a live clock did: the ticks it ran, the phase to draw at,
/// and whether a view wants that frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub ticks: u64,
    pub phase: f32,
    pub draw: bool,
}

/// One world, the renderer with the game's producers, the views with their targets,
/// the commands pending for the next frame, the device generation, where the world
/// came from, its live clock and its deliveries.
pub struct Session {
    sim: Option<Sim>,
    renderer: Option<Renderer>,
    /// The views, and beside each its seat.
    views: Vec<View>,
    seats: Vec<Seat>,
    pending: Vec<Command>,
    targets: u32,
    generation: u32,
    lifetime: u64,
    origin: Option<Origin>,
    clock: Clock,
    nudged: bool,
    poisoned: bool,
    sort: data::SortScratch,
    // Installed by making a reader, so a session nothing reads links no delivery.
    deliver: Option<fn(&mut Session)>,
    queue: Option<Box<dyn std::any::Any>>,
    // Installed by `devices`, so a session no host gives device events links none.
    devices: Option<Box<dyn std::any::Any>>,
    // Installed with them: reconciles a restored world with them (`rewound`), or
    // before a tick one a load left due.
    restored: Option<Restored>,
    // Installed only by a host restoring from its durable store. Taking it queues
    // the saved controls' releases before input admitted after the restore.
    resume: Option<(Resume, Vec<InputEvent>)>,
    #[cfg(not(target_arch = "wasm32"))]
    volumes: Vec<Volume>,
    // Installed by `shelve`: a step of its arrival, and what it steps; kept once
    // `start` has arrived, which `arriving` says has not.
    arrive: Option<(Step, Box<dyn std::any::Any>)>,
    arriving: bool,
    /// A seeded failure; a release build ignores it.
    #[doc(hidden)]
    pub seed: Option<Seed>,
}

/// A step of an arrival that has not finished.
type Step = fn(&mut Session) -> Result<(), Refusal>;

/// Reconciles controls after a durable restore.
type Resume = fn(&mut Session, Vec<InputEvent>) -> Result<(), Refusal>;

/// What the device rules do after a rewind (`true`) and before each tick.
type Restored = fn(&mut Session, bool) -> Result<(), Refusal>;

/// Runs `$body` with `$s` as one call of the session. A poisoned session refuses
/// it. Natively a panic in it is caught: the session stays poisoned and the call
/// returns the panic's message. In a page panics abort, and the host reads that
/// the session is poisoned.
macro_rules! call {
    ($session:expr, |$s:ident| $body:block) => {{
        let $s: &mut Session = $session;
        $s.call_driver()?;
        #[cfg(target_arch = "wasm32")]
        let done: Result<_, Refusal> = (|| $body)();
        #[cfg(not(target_arch = "wasm32"))]
        let done: Result<_, Refusal> = match catch_unwind(AssertUnwindSafe(|| $body)) {
            Ok(done) => done,
            Err(payload) => return Err(panicked(&*payload)),
        };
        $s.poisoned = false;
        done
    }};
}

mod arrive;
mod devices;
#[cfg(not(target_arch = "wasm32"))]
mod settings;
#[cfg(not(target_arch = "wasm32"))]
pub use settings::{PlayerSettings, Volume};

/// The refusal of a call that panicked, with the panic's text.
#[cfg(not(target_arch = "wasm32"))]
fn panicked(payload: &(dyn std::any::Any + Send)) -> Refusal {
    let text = payload.downcast_ref::<String>().map(String::as_str);
    let text = text.or_else(|| payload.downcast_ref::<&str>().copied());
    refusal::panicked_with(text.unwrap_or("a panic with no text").into())
}

impl Session {
    /// An empty session for a device in `generation`; `lifetime` names its renderer
    /// (`Renderer::new`). `make` gives it a world.
    pub fn new(generation: u32, lifetime: u64) -> Session {
        Session {
            sim: None,
            renderer: None,
            views: vec![],
            seats: vec![],
            pending: vec![],
            targets: 0,
            generation,
            lifetime,
            origin: None,
            clock: Clock::default(),
            nudged: false,
            poisoned: false,
            sort: data::SortScratch::new(),
            deliver: deliver::NEW,
            queue: None,
            devices: None,
            restored: None,
            resume: None,
            #[cfg(not(target_arch = "wasm32"))]
            volumes: vec![],
            arrive: None,
            arriving: false,
            seed: None,
        }
    }

    #[doc(hidden)]
    pub fn seeded(&self, _seed: Seed) -> bool {
        #[cfg(debug_assertions)]
        return self.seed == Some(_seed);
        #[cfg(not(debug_assertions))]
        false
    }

    /// Enters a call: refuses it if a panic poisoned the session, and marks the
    /// session poisoned until the call returns ([`call!`]).
    #[inline(never)]
    fn call_driver(&mut self) -> Result<(), Refusal> {
        self.healthy()?;
        self.poisoned = true;
        Ok(())
    }

    /// Refuses if a panic poisoned the session: a host checks this before a refusal
    /// of its own, so a poisoned session refuses every call alike.
    #[inline]
    pub fn healthy(&self) -> Result<(), Refusal> {
        match self.poisoned && !self.seeded(Seed::ClearsPoison) {
            true => Err(refusal::panicked()),
            false => Ok(()),
        }
    }

    /// Whether a panic poisoned the session.
    #[inline]
    pub fn poisoned(&self) -> bool {
        self.poisoned
    }

    fn ready(&self) -> Result<(), Refusal> {
        self.sim
            .as_ref()
            .map(drop)
            .ok_or_else(refusal::world_absent)
    }

    fn sim_mut(&mut self) -> &mut Sim {
        self.sim.as_mut().expect("checked ready")
    }

    /// Makes the world the origin `of` gives, which it calls under the session's
    /// guard, as it calls everything of the game's; refuses a second world, or
    /// what `of` or the core refuses.
    #[inline]
    pub fn make(&mut self, of: impl FnOnce() -> Result<Origin, Refusal>) -> Result<(), Refusal> {
        call!(self, |s| {
            if s.sim.is_some() {
                return Err(refusal::world_exists());
            }
            let mut origin = of()?;
            if s.seeded(Seed::DefaultIdentity) {
                origin.identity = Identity::default();
            }
            let dropped = s.seeded(Seed::IdentityDropped);
            let identity = [origin.identity, Identity::default()][usize::from(dropped)];
            #[cfg(not(target_arch = "wasm32"))]
            let sim = match origin.typed.take() {
                Some(args) => origin.typed_new.take().expect("typed with its constructor")(
                    args,
                    origin.seed,
                    identity,
                )?,
                None => (origin.new)(&origin.args, origin.seed, identity)?,
            };
            #[cfg(target_arch = "wasm32")]
            let sim = (origin.new)(&origin.args, origin.seed, identity)?;
            origin.accepts = sim.identity_acceptance();
            let mut renderer = Renderer::new(Capabilities::default(), s.generation, s.lifetime);
            #[cfg(not(target_arch = "wasm32"))]
            match origin.native_producers.take() {
                Some(producers) => producers(&mut renderer),
                None => (origin.producers)(&mut renderer),
            }
            #[cfg(target_arch = "wasm32")]
            (origin.producers)(&mut renderer);
            #[cfg(web_seed_devices)]
            {
                s.devices = Some(devices::installed(Bindings::new(), &sim));
                s.restored = Some(devices::restored);
            }
            s.clock = Clock::rated(sim.world().hz());
            s.clock.seed = s.seed;
            (s.sim, s.renderer, s.origin) = (Some(sim), Some(renderer), Some(origin));
            // The start is an input: a live clock runs at least until the first tick.
            s.nudged = true;
            Ok(())
        })
    }

    /// The target a view of `[width, height]` points at `scale` pixels a point
    /// draws: `round(points × scale)` pixels a side, as `View::size_pixels` makes
    /// it. Refuses a side of no pixels or more than [`MOST`], or a size or scale
    /// that is not finite and positive.
    pub fn pixels(&self, points: [f32; 2], scale: f32) -> Result<[u32; 2], Refusal> {
        let size = self.size(points, scale)?;
        within(self.sides(&View::new(ViewId(0), size, scale), size, scale))
    }

    /// The sides of the target of `view`, of `size` points at `scale`: the view's
    /// own rule.
    fn sides(&self, view: &View, size: Size, scale: f32) -> [u32; 2] {
        match self.seeded(Seed::Truncates) {
            true => [size.width, size.height].map(|v| (v * scale) as u32),
            false => view.size_pixels(),
        }
    }

    fn size(&self, [width, height]: [f32; 2], scale: f32) -> Result<Size, Refusal> {
        if self.seeded(Seed::OldSizeRule) {
            let whole = |v: f32| v.is_finite() && v > 0. && v <= 8192. && v.fract() == 0.;
            if whole(width) && whole(height) && scale.is_finite() && scale > 0. {
                let (width, height) = (width / scale, height / scale);
                return Ok(Size { width, height });
            }
            return Err(refusal::invalid_size());
        }
        let positive = |v: f32| v.is_finite() && v > 0.;
        match positive(width) && positive(height) && positive(scale) {
            true => Ok(Size { width, height }),
            false => Err(refusal::invalid_size()),
        }
    }

    fn at(&self, id: ViewId) -> Result<usize, Refusal> {
        let at = self.views.iter().position(|v| v.id() == id);
        at.ok_or_else(refusal::view_absent)
    }

    /// A view's size and scale.
    pub fn seat(&self, id: ViewId) -> Result<&Seat, Refusal> {
        Ok(&self.seats[self.at(id)?])
    }

    /// A view.
    pub fn view(&self, id: ViewId) -> Result<&View, Refusal> {
        Ok(&self.views[self.at(id)?])
    }

    /// A target index no view has held; refuses once they are exhausted.
    fn fresh(&mut self) -> Result<u32, Refusal> {
        if self.targets + 1 >= HANDLE_BASE {
            return Err(refusal::targets_exhausted());
        }
        self.targets += 1;
        Ok(self.targets - 1)
    }

    /// Makes view `at` a target at `index` in the session's generation.
    fn make_target(&mut self, at: usize, index: u32) {
        let points = self.seeded(Seed::TargetInPoints);
        let Seat { size, scale, .. } = self.seats[at];
        let [width, height] = match points {
            true => [size.width as u32, size.height as u32],
            false => self.sides(&self.views[at], size, scale),
        };
        self.seats[at].target = Handle::new(index, self.generation);
        let usage = TextureUsage::RENDER_ATTACHMENT
            | TextureUsage::COPY_SRC
            | TextureUsage::TEXTURE_BINDING;
        let desc = TextureDesc {
            size: exact_gpu_device::Size { width, height },
            format: TARGET_FORMAT,
            samples: SampleCount::One,
            usage,
            layers: 0,
        };
        let handle = Handle::new(index, self.generation);
        self.pending.push(Command::CreateTexture(handle, desc));
    }

    fn sync(&mut self, n: u64) {
        if self.arriving && !self.seeded(Seed::ShowsArriving) {
            return;
        }
        let mut views: Vec<&mut View> = self.views.iter_mut().collect();
        let (renderer, sim) = (self.renderer.as_mut(), self.sim.as_mut());
        let (renderer, sim) = renderer.zip(sim).expect("checked ready");
        renderer.advance(sim, &mut views, n, &Settings::default());
    }

    fn retire(&mut self, at: usize) {
        let target = self.target_of(at);
        let renderer = self.renderer.as_mut().expect("checked ready");
        let frame = renderer.retire(target);
        assert!(frame.bytes.is_empty(), "retirement carries no arena");
        self.pending.extend(frame.commands);
        let old = self.seats[at].target;
        self.pending.push(Command::Destroy(Kind::Texture, old));
    }

    fn target_of(&self, at: usize) -> PresentTarget {
        let handle = self.seats[at].target;
        PresentTarget::Surface {
            surface: SurfaceId(self.views[at].id().0),
            texture: Handle::new(handle.index, handle.generation),
        }
    }

    /// The target a view's frame is presented as.
    pub fn target(&self, id: ViewId) -> Result<PresentTarget, Refusal> {
        Ok(self.target_of(self.at(id)?))
    }

    /// Attaches a view of `[width, height]` points at `scale` pixels a point, and
    /// makes its target before the next frame: the target's pixels.
    #[inline]
    pub fn attach(
        &mut self,
        id: ViewId,
        points: [f32; 2],
        scale: f32,
    ) -> Result<[u32; 2], Refusal> {
        call!(self, |s| {
            s.ready()?;
            let size = s.size(points, scale)?;
            let view = View::new(id, size, scale);
            let pixels = within(s.sides(&view, size, scale))?;
            if s.at(id).is_ok() {
                return Err(refusal::view_attached());
            }
            let index = s.fresh()?;
            let target = Handle::new(0, 0);
            s.views.push(view);
            s.seats.push(Seat {
                size,
                scale,
                target,
            });
            s.make_target(s.seats.len() - 1, index);
            s.sync(0);
            Ok(pixels)
        })
    }

    /// Follows a new size or scale: the old target is retired in submission order,
    /// and a new one made before the next frame draws to it; the target's pixels.
    /// The size and scale a view has already are no work.
    #[inline]
    pub fn resize(
        &mut self,
        id: ViewId,
        points: [f32; 2],
        scale: f32,
    ) -> Result<[u32; 2], Refusal> {
        call!(self, |s| {
            s.ready()?;
            let (at, size) = (s.at(id)?, s.size(points, scale)?);
            let was = (s.seats[at].size, s.seats[at].scale);
            let scale = [scale, was.1][usize::from(s.seeded(Seed::ResizeIgnoresScale))];
            if was == (size, scale) && !s.seeded(Seed::ResizeRemakes) {
                return Ok(s.sides(&s.views[at], size, scale));
            }
            // The view is sized to see its target; a refusal sizes it back.
            s.views[at].resize(size, scale);
            let index = within(s.sides(&s.views[at], size, scale)).and_then(|_| s.fresh());
            let index = index.inspect_err(|_| s.views[at].resize(was.0, was.1))?;
            s.retire(at);
            (s.seats[at].size, s.seats[at].scale) = (size, scale);
            s.make_target(at, index);
            s.sync(0);
            Ok(s.sides(&s.views[at], size, scale))
        })
    }

    /// Detaches a view: what retires its target, for submission.
    #[inline]
    pub fn detach(&mut self, id: ViewId) -> Result<Frame, Refusal> {
        call!(self, |s| {
            s.ready()?;
            let at = s.at(id)?;
            s.retire(at);
            s.renderer.as_mut().expect("checked ready").forget(id);
            s.views.remove(at);
            s.seats.remove(at);
            Ok(s.made())
        })
    }

    /// What was made or retired since it was last asked, for submission before the
    /// next frame.
    #[inline]
    pub fn made(&mut self) -> Frame {
        let commands = std::mem::take(&mut self.pending);
        Frame {
            commands,
            bytes: vec![],
        }
    }

    /// Admits one event; an event for a tick that has run is refused.
    #[inline]
    pub fn input(&mut self, event: InputEvent) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            s.run_resume_before_input()?;
            s.sim_mut().input(event).map_err(refusal::refused_error)?;
            s.nudged = true;
            Ok(())
        })
    }

    /// Runs `n` ticks, presents the last two to every view, and delivers what that
    /// confirmed. No clock is read.
    #[inline]
    pub fn advance(&mut self, n: u64) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            s.advance_by(n)
        })
    }

    fn advance_by(&mut self, n: u64) -> Result<(), Refusal> {
        if let Some(arrive) = self.arrive.as_ref().map(|a| a.0).filter(|_| self.arriving) {
            return arrive(self);
        }
        self.follow(false)?;
        self.sync(n);
        self.nudged &= n == 0;
        self.deliver();
        Ok(())
    }

    /// Reconciles a restored world with the device rules, if they are installed.
    fn follow(&mut self, rewound: bool) -> Result<(), Refusal> {
        self.run_resume()?;
        match self.restored {
            Some(restored) if !self.seeded(Seed::RestoreCallsNobody) => restored(self, rewound),
            _ => Ok(()),
        }
    }

    fn run_resume(&mut self) -> Result<(), Refusal> {
        match self.resume.take() {
            Some((resume, held)) => resume(self, held),
            None => Ok(()),
        }
    }

    fn run_resume_before_input(&mut self) -> Result<(), Refusal> {
        #[cfg(debug_assertions)]
        if self.seeded(Seed::LiveResumeAtTick) {
            return Ok(());
        }
        self.run_resume()
    }

    #[cfg(debug_assertions)]
    fn release_at_tick(&mut self, _: Vec<InputEvent>) -> Result<(), Refusal> {
        let held = self.sim.as_ref().expect("checked ready").holding();
        self.release_saved(held)
    }

    fn release_saved(&mut self, held: Vec<InputEvent>) -> Result<(), Refusal> {
        if self.seeded(Seed::LiveResumeDoesNothing) {
            return Ok(());
        }
        let at = self.sim.as_ref().expect("checked ready").tick();
        for event in held {
            use exact_game_core::{InputKind as K, PointerPhase};
            let kind = match event.kind {
                K::Pressed(name) | K::Released(name) => K::Released(name),
                K::Axis(name, _) => K::Axis(name, [0.0; 2]),
                K::Pointer(mut pointer) => {
                    pointer.phase = PointerPhase::Cancel;
                    K::Pointer(pointer)
                }
                _ => continue,
            };
            self.sim_mut()
                .input(InputEvent {
                    at,
                    player: event.player,
                    kind,
                })
                .map_err(refusal::refused_error)?;
        }
        self.nudged = true;
        Ok(())
    }

    /// Starts a live host from a loaded save. It queues releases for the save's
    /// held controls before later input.
    pub fn resume_live(&mut self) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            let held = s.sim.as_ref().expect("checked ready").holding();
            #[cfg(debug_assertions)]
            if s.seeded(Seed::LiveResumeAtTick) {
                s.resume = Some((Session::release_at_tick, vec![]));
                return Ok(());
            }
            s.resume = Some((Session::release_saved, held));
            Ok(())
        })
    }

    /// Reads the live clock at `now` (time since any fixed start) and runs the ticks
    /// due. The host draws at the turn's phase if it says so, then asks to `rest`.
    #[inline]
    pub fn live(&mut self, now: u64) -> Result<Turn, Refusal> {
        call!(self, |s| {
            s.ready()?;
            // While `start` arrives, a turn writes a step of it and runs no tick.
            let arriving = s.arriving;
            let (ticks, phase) = match arriving {
                true => (0, 1.0),
                false => s.clock.due(now),
            };
            if ticks > 0 || arriving {
                s.advance_by(ticks)?;
            }
            let draw = s.wanting();
            Ok(Turn { ticks, phase, draw })
        })
    }

    /// Rests the live clock unless something moves: a frame is `owed` (drawn and
    /// not shown), an input waits for its tick, or a view wants a frame. At rest
    /// the time until the next reading is not played. Returns whether it rests.
    #[inline]
    pub fn rest(&mut self, owed: bool) -> bool {
        let moving = owed || self.nudged || self.wants();
        self.clock.rest(moving)
    }

    /// Whether an input, or the start, waits for a tick to run.
    pub fn nudged(&self) -> bool {
        self.nudged
    }

    /// The live clock, which only `live` reads.
    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// Wakes the live clock: it does not rest until a tick runs.
    #[inline]
    pub fn wake(&mut self) {
        self.nudged = true;
    }

    /// Stops the live clock: suspension, or a change of clock. The time until the
    /// next reading is not played.
    #[inline]
    pub fn stop(&mut self) {
        self.clock.stop();
    }

    /// The frame that draws view `id` at `phase` between the last two ticks, after
    /// what was made or retired since the last frame (its first `made` commands),
    /// for one submission; a refusal changes nothing.
    #[inline]
    pub fn frame(&mut self, id: ViewId, phase: f32) -> Result<(Frame, usize), Refusal> {
        call!(self, |s| {
            s.ready()?;
            let at = s.at(id)?;
            if !(0.0..=1.0).contains(&phase) {
                return Err(refusal::invalid_frame_phase());
            }
            if s.arriving && !s.seeded(Seed::ShowsArriving) {
                return Err(refusal::arriving());
            }
            let phase = match s.seeded(Seed::WallPhase) {
                true => wall_phase(),
                false => phase,
            };
            let target = s.target_of(at);
            let (renderer, sim) = (s.renderer.as_mut(), s.sim.as_ref());
            let (renderer, sim) = renderer.zip(sim).expect("checked ready");
            let drawn = renderer.frame(sim, &s.views[at], phase, target);
            let mut commands = std::mem::take(&mut s.pending);
            let made = commands.len();
            commands.extend(drawn.commands);
            let bytes = drawn.bytes;
            Ok((Frame { commands, bytes }, made))
        })
    }

    /// What view `id` would draw at `phase`, as numbers; draws nothing.
    pub fn report(&mut self, id: ViewId, phase: f32) -> Result<LookReport, Refusal> {
        call!(self, |s| { s.report_of(id, phase) })
    }

    /// The look report as bytes: its rectangles and each colour's visible pixels,
    /// as JSON in a development build or a native host, in binary in a delivery.
    #[inline]
    pub fn report_bytes(&mut self, id: ViewId, phase: f32) -> Result<Vec<u8>, Refusal> {
        call!(self, |s| {
            let report = s.report_of(id, phase)?;
            Ok(report::bytes(report, &mut s.sort))
        })
    }

    fn report_of(&self, id: ViewId, phase: f32) -> Result<LookReport, Refusal> {
        self.ready()?;
        let at = self.at(id)?;
        if !(0.0..=1.0).contains(&phase) {
            return Err(refusal::invalid_report_phase());
        }
        let (renderer, sim) = (self.renderer.as_ref(), self.sim.as_ref());
        let (renderer, sim) = renderer.zip(sim).expect("checked ready");
        Ok(renderer.report(sim, &self.views[at], phase))
    }

    /// What `f` reads of the world, under the session's guard: `f` may be the
    /// game's, and a panic in it poisons the session.
    #[inline]
    pub fn read<T>(&mut self, f: impl FnOnce(&Sim) -> T) -> Result<T, Refusal> {
        call!(self, |s| {
            s.ready()?;
            Ok(f(s.sim.as_ref().expect("checked ready")))
        })
    }

    /// The world's hash.
    #[inline]
    pub fn hash(&mut self) -> Result<u64, Refusal> {
        call!(self, |s| {
            s.ready()?;
            Ok(s.sim.as_ref().expect("checked ready").hash())
        })
    }

    /// The world's save.
    #[inline]
    pub fn save(&mut self) -> Result<Vec<u8>, Refusal> {
        call!(self, |s| {
            s.ready()?;
            Ok(s.sim.as_ref().expect("checked ready").save())
        })
    }

    /// `save` followed by the content the world resolves from and that content's
    /// length: what a load takes for a game that supplies content
    /// ([`Origin::supplied`]), as its saves name content by digest.
    pub fn with_content(&self, save: &[u8]) -> Vec<u8> {
        let mut with = data::Writer::new();
        with.raw(save);
        let source = self.sim().and_then(Sim::content).unwrap_or_default();
        let mut n = 0;
        source.each(|_, _| n += 1);
        with.len(n);
        source.each(|digest, bytes| {
            with.u64(digest);
            with.bytes(bytes);
        });
        with.u32((with.as_bytes().len() - save.len()) as u32);
        with.into_bytes()
    }

    /// Replaces the world with a save of this game, presents it to every view and
    /// delivers; refuses a save of another game's logic or content by its identity,
    /// and leaves the world as it was.
    #[inline]
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            let origin = s.origin.as_ref().expect("made with the world");
            let saved = Sim::identity_of(bytes);
            let saved = saved.map_err(|e| refusal::load_failed(refusal::load_error(e)))?;
            let ours = origin.identity;
            if saved != ours
                && !origin.accepts.is_some_and(|accepts| {
                    accepts(s.sim.as_ref().expect("checked ready"), saved, ours)
                })
                && !s.seeded(Seed::LoadAnyIdentity)
            {
                let Identity { logic, content } = saved;
                return Err(refusal::load_identity(logic, content));
            }
            let sim = match s.seeded(Seed::LoadStartsOver) {
                true => (origin.new)(&origin.args, origin.seed, ours)?,
                false => (origin.load)(bytes)?,
            };
            // A queue that has delivered nothing yet learns the world it replaces.
            if !s.seeded(Seed::LateBind) {
                s.deliver();
            }
            s.sim = Some(sim);
            s.nudged = true;
            s.sync(0);
            s.deliver();
            Ok(())
        })
    }

    /// After a lost device: every resource is made again in `generation`, and a
    /// session given a catalogue arrives again until the device holds every row
    /// of `start`. Refuses a generation no later than the one it holds.
    #[inline]
    pub fn rebuild(&mut self, generation: u32) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            if generation <= s.generation {
                return Err(refusal::stale_generation());
            }
            (s.generation, s.pending) = (generation, vec![]);
            s.renderer
                .as_mut()
                .expect("checked ready")
                .rebuild(generation);
            // Each view's target is made again at its index, in the new generation.
            for at in 0..s.seats.len() {
                s.make_target(at, s.seats[at].target.index);
            }
            #[cfg(debug_assertions)]
            if s.seeded(Seed::RebuildForgetsHeld) {
                devices::forget(s);
            }
            // The producers' rows are written to the new device before it shows a
            // frame: `start` arrives again, and the clock stops until it has. With
            // nothing to write, the next step ends it.
            s.arriving |= s.arrive.is_some() && !s.seeded(Seed::RebuildLeavesGateOpen);
            Ok(())
        })
    }

    /// Whether any view would draw anything new; none, once poisoned.
    pub fn wants(&self) -> bool {
        !self.poisoned && self.wanting()
    }

    fn wanting(&self) -> bool {
        if self.arriving {
            return false;
        }
        let Some((renderer, sim)) = self.renderer.as_ref().zip(self.sim.as_ref()) else {
            return false;
        };
        self.views
            .iter()
            .any(|view| renderer.wants_frame(sim, view))
    }

    /// Whether view `id` would draw anything new; refuses a view not attached.
    #[inline]
    pub fn wants_frame(&self, id: ViewId) -> Result<bool, Refusal> {
        self.healthy()?;
        self.ready()?;
        let view = &self.views[self.at(id)?];
        let (renderer, sim) = self
            .renderer
            .as_ref()
            .zip(self.sim.as_ref())
            .expect("ready");
        Ok(!self.arriving && renderer.wants_frame(sim, view))
    }

    /// The world, to read; none before `make` or once poisoned.
    #[inline]
    pub fn sim(&self) -> Option<&Sim> {
        self.sim.as_ref().filter(|_| !self.poisoned)
    }

    /// The tick the next advance runs; none before `make` or once poisoned.
    #[inline]
    pub fn next_tick(&self) -> Option<Tick> {
        self.sim().map(Sim::tick)
    }

    /// Hands what left the ticks confirmed since the last delivery to the readers,
    /// if the session has any: the session is the host, and owns delivery.
    fn deliver(&mut self) {
        if let Some(deliver) = self.deliver {
            deliver(self)
        }
    }

    /// Whether a reader was made, so the session keeps what leaves the world.
    pub fn reading(&self) -> bool {
        self.queue.is_some()
    }

    /// Makes a reader of the session's deliveries (LLP 1183.000 F2): from the next
    /// on, each is kept until every reader has read it, or [`KEPT`] more followed.
    #[inline]
    pub fn reader(&mut self) -> Reader {
        deliver::queue(self).reader()
    }

    /// Hands `reader` the world and what it has not read, once, in order: after
    /// leaving more than [`KEPT`] deliveries unread, how many it lost and all that
    /// is kept. Refuses a reader another session made.
    #[inline]
    pub fn take(
        &mut self,
        reader: &Reader,
        f: &mut dyn FnMut(&Sim, Unread<'_>),
    ) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            deliver::take(s, reader, f).ok_or_else(refusal::reader_foreign)
        })
    }

    #[doc(hidden)]
    #[inline]
    pub fn seed_delivery(&mut self, seed: DeliverySeed) {
        deliver::seed(self, seed);
    }

    /// A check's rollback: holds confirmation and keeps a checkpoint to go back to.
    #[inline]
    pub fn hold(&mut self) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            deliver::hold(s);
            Ok(())
        })
    }

    /// Goes back to the held checkpoint and presents it to every view.
    #[inline]
    pub fn rewind(&mut self) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            deliver::rewind(s)?;
            s.follow(true)?;
            s.sync(0);
            Ok(())
        })
    }

    /// Confirms every tick run, and delivers what that confirmed.
    #[inline]
    pub fn confirm(&mut self) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            let sim = s.sim_mut();
            let through = Tick(sim.tick().0.saturating_sub(1));
            sim.confirm(through).map_err(refusal::refused_error)?;
            s.deliver();
            Ok(())
        })
    }
}

/// Refuses a target with a side of no pixels or more than [`MOST`].
#[inline(never)]
fn within(pixels: [u32; 2]) -> Result<[u32; 2], Refusal> {
    match pixels.iter().all(|p| (1..=MOST).contains(p)) {
        true => Ok(pixels),
        false => Err(refusal::invalid_size()),
    }
}

#[cfg(debug_assertions)]
fn wall_phase() -> f32 {
    let now = std::time::UNIX_EPOCH.elapsed();
    now.map_or(0, |t| t.subsec_nanos()) as f32 / 1e9
}
#[cfg(not(debug_assertions))]
fn wall_phase() -> f32 {
    0.0
}
