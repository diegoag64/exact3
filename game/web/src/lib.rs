//! A session-owned plain wasm boundary (LLP 1183 D10, D11).
#![deny(unsafe_code)]
mod deliver;
mod exports;
#[cfg(any(target_arch = "wasm32", test))]
#[doc(hidden)]
pub mod panic;
mod refusal;
mod report;

use core::{data, Game, Identity, InputEvent, Settings, Sim, Size, Tick, View, ViewId};
#[cfg(debug_assertions)]
pub use deliver::Seed as DeliverySeed;
pub use deliver::{Entry, Reader, Unread, KEPT};
pub use exact_game_core as core;
pub use exact_game_render_core::Renderer;
use exact_gpu_device::{
    Capabilities, Command, Frame, Handle, PresentTarget, SurfaceId, TextureDesc, TextureUsage,
};
use refusal::WebRefusal;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Supplies the game's drawing capabilities before the renderer first reads it.
pub trait WebGame: Game {
    fn producers(renderer: &mut Renderer);
    /// Optional game-specific inspection, as a JSON object; never changes the world.
    fn inspect(_: &Sim) -> String {
        "{}".into()
    }
}

/// One world and its rendering boundary. All input and output allocations belong here.
/// The host serializes calls; the ring consumes or owns a frame before returning.
#[rustfmt::skip]
pub struct Session {
    pub bytes: Vec<u8>, pub output: Vec<u8>, pub message: String, refusal: Vec<u8>,
    sim: Option<Sim>, renderer: Option<Renderer>, views: Vec<View>, pending: Vec<Command>,
    generation: u32, target_index: u32, identity: u64, poisoned: bool, arena: u32, staged: bool,
    inspect: fn(&Sim) -> String, sort: core::data::SortScratch,
    // Installed by making a reader, so a session nothing reads links no delivery.
    deliver: Option<fn(&mut Session)>, queue: Option<Box<dyn std::any::Any>>,
}

#[rustfmt::skip]
impl Session {
    /// Allocates an empty session; `make` admits arguments and the seed.
    pub fn new(generation: u32, identity: u64) -> Self {
        Self {
            bytes: vec![], output: vec![], message: String::new(), refusal: vec![],
            sim: None, renderer: None, views: vec![], pending: vec![],
            generation, target_index: 0, identity, poisoned: false, arena: 0,
            staged: false, inspect: |_| "{}".into(), sort: core::data::SortScratch::new(),
            deliver: deliver::NEW, queue: None,
        }
    }

    /// Bytes exported for the last refusal: UTF-8 in development, typed wire data in delivery.
    #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
    pub fn message_bytes(&self) -> &[u8] { &self.refusal }
    /// Bytes exported for the last refusal: UTF-8 in development, typed wire data in delivery.
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub fn message_bytes(&self) -> &[u8] { self.message.as_bytes() }

    #[inline(never)]
    fn call_driver(&mut self, f: &mut dyn FnMut(&mut Self) -> Result<(), WebRefusal>) -> u32 {
        if self.poisoned { return 2; }
        self.poisoned = true;
        // A panic that aborts at once runs no hook: this code is all the host reads.
        #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
        { self.refusal.clear(); self.refusal.extend_from_slice(if cfg!(panic = "immediate-abort") { b"E0003" } else { b"E0001" }); }
        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
        { self.message = "game panicked; fix: discard this poisoned session and load its last save".into(); }
        match catch_unwind(AssertUnwindSafe(|| f(self))) {
            Ok(Ok(())) => { self.poisoned = false; self.message.clear(); self.refusal.clear(); 0 }
            Ok(Err(error)) => {
                self.poisoned = false;
                #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
                { error.write_into(&mut self.refusal); }
                #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
                { self.message = error.sentence; }
                1
            }
            Err(payload) => {
                #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
                { let _ = payload; self.refusal.clear(); self.refusal.extend_from_slice(b"E0001"); }
                #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
                {
                    let text = payload.downcast_ref::<String>().map(String::as_str)
                        .or_else(|| payload.downcast_ref::<&str>().copied()).unwrap_or("non-text panic");
                    self.message = format!("{text}; poisoned; fix: open a new session from a save");
                }
                2
            }
        }
    }

    fn ready(&self) -> Result<(), WebRefusal> { if self.sim.is_none() { Err(refusal::world_absent()) } else { Ok(()) } }
    /// Reserves host input bytes; allocation failure leaves the old input intact.
    pub fn allocate(&mut self, len: u32) -> *mut u8 {
        if self.call_driver(&mut |s| {
            s.bytes.try_reserve((len as usize).saturating_sub(s.bytes.len())).map_err(|_| refusal::alloc_failed())?;
            s.bytes.resize(len as usize, 0); Ok(())
        }) != 0 { return std::ptr::null_mut(); }
        self.bytes.as_mut_ptr()
    }
    /// Reads canonical game arguments followed by a little-endian u64 seed.
    pub fn make<G: WebGame>(&mut self) -> u32 {
        self.call_driver(&mut |s| {
            if s.sim.is_some() { return Err(refusal::world_exists()); }
            let at = s.bytes.len().checked_sub(8).ok_or_else(refusal::missing_seed)?;
            let args = data::decode::<G::Args>(&s.bytes[..at]).map_err(|e| refusal::bad_args(refusal::decode_error(e)))?;
            let seed = u64::from_le_bytes(s.bytes[at..].try_into().unwrap());
            let sim = Sim::new::<G>(args, seed, Identity::default()).map_err(refusal::sim_error)?;
            let mut renderer = Renderer::new(Capabilities::default(), s.generation, s.identity);
            G::producers(&mut renderer);
            s.sim = Some(sim); s.renderer = Some(renderer); s.inspect = G::inspect; Ok(())
        })
    }
    fn extent(width: f32, height: f32, scale: f32) -> Result<Size, WebRefusal> {
        if ![width, height, scale].iter().all(|v| v.is_finite() && *v > 0.)
            || width > 8192. || height > 8192. || width.fract() != 0. || height.fract() != 0.
            || !(width / scale).is_finite() || !(height / scale).is_finite()
        { return Err(refusal::invalid_size()); }
        Ok(Size { width: width / scale, height: height / scale })
    }
    fn view(&self, id: u32) -> Result<usize, WebRefusal> {
        self.views.iter().position(|v| v.id() == ViewId(id)).ok_or_else(refusal::view_absent)
    }
    fn target(&self, id: u32) -> PresentTarget {
        PresentTarget::Surface { surface: SurfaceId(id), texture: Handle::new(self.target_index, self.generation) }
    }
    fn texture(&mut self, at: usize) {
        let [width, height] = self.views[at].size_pixels();
        self.pending.push(Command::CreateTexture(Handle::new(self.target_index, self.generation), TextureDesc {
            size: exact_gpu_device::Size { width, height }, format: exact_game_render_core::TARGET_FORMAT,
            samples: exact_gpu_device::SampleCount::One, usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
        }));
    }
    fn sync(&mut self, n: u64) {
        let mut views: Vec<_> = self.views.iter_mut().collect();
        self.renderer.as_mut().unwrap().advance(self.sim.as_mut().unwrap(), &mut views, n, &Settings::default());
    }
    /// Attaches one view with integer pixel dimensions; refuses duplicate ids and invalid sizes.
    pub fn attach(&mut self, id: u32, width: f32, height: f32, scale: f32) -> u32 {
        self.call_driver(&mut |s| {
            s.ready()?; let size = Self::extent(width, height, scale)?;
            if !s.views.is_empty() || id != 0 { return Err(refusal::one_view()); }
            s.views.push(View::new(ViewId(id), size, scale)); s.texture(0); s.sync(0); Ok(())
        })
    }
    fn retire(&mut self, id: u32) {
        let target = self.target(id);
        let frame = self.renderer.as_mut().unwrap().retire(target);
        assert!(frame.bytes.is_empty(), "retirement carries no arena");
        self.pending.extend(frame.commands);
        self.pending.push(Command::Destroy(exact_gpu_device::Kind::Texture, Handle::new(self.target_index, self.generation)));
    }
    /// Resizes the view and retires its old target in submission order.
    pub fn resize(&mut self, id: u32, width: f32, height: f32, scale: f32) -> u32 {
        self.call_driver(&mut |s| {
            s.ready()?; let at = s.view(id)?; let size = Self::extent(width, height, scale)?;
            if s.target_index + 1 >= exact_game_render_core::HANDLE_BASE { return Err(refusal::targets_exhausted()); }
            s.retire(id); s.target_index += 1; s.views[at].resize(size, scale); s.texture(at); s.sync(0); Ok(())
        })
    }
    /// Detaches a view, returning its retirement frame for submission.
    pub fn detach(&mut self, id: u32) -> u32 {
        self.call_driver(&mut |s| {
            s.ready()?; let at = s.view(id)?; s.retire(id);
            s.renderer.as_mut().unwrap().forget(ViewId(id)); s.views.remove(at); s.target_index += 1;
            let commands = std::mem::take(&mut s.pending); s.encode(Frame { commands, bytes: vec![] }); Ok(())
        })
    }
    /// Admits exactly one core event; malformed or past events are refused.
    pub fn input(&mut self) -> u32 {
        self.call_driver(&mut |s| {
            s.ready()?;
            let event: InputEvent = data::decode(&s.bytes).map_err(|e| refusal::bad_input(refusal::decode_error(e)))?;
            s.sim.as_mut().unwrap().input(event).map_err(refusal::refused_error)
        })
    }
    /// Advances logical time only, then delivers; no clock or GPU is read.
    pub fn advance(&mut self, n: u64) -> u32 {
        self.call_driver(&mut |s| { s.ready()?; s.sync(n); s.deliver(); Ok(()) })
    }
    /// Hands what left the ticks confirmed since the last delivery to the readers, if
    /// the session has any: the session is the host, and owns delivery.
    fn deliver(&mut self) { if let Some(deliver) = self.deliver { deliver(self) } }
    /// Makes a reader of the session's deliveries (LLP 1183.000 F2): from the next on,
    /// each is kept until every reader has read it, or [`KEPT`] more have followed.
    pub fn reader(&mut self) -> Reader { deliver::queue(self).reader() }
    /// Hands `reader` the world and what it has not read, once, in order: after
    /// leaving more than [`KEPT`] deliveries unread, how many it lost and all that is
    /// kept. Refuses a reader another session made.
    pub fn take(&mut self, reader: &Reader, f: &mut dyn FnMut(&Sim, Unread<'_>)) -> u32 {
        self.call_driver(&mut |s| { s.ready()?; deliver::take(s, reader, f).ok_or_else(refusal::reader_foreign) })
    }
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn seed_delivery(&mut self, seed: deliver::Seed) { deliver::queue(self).seed = Some(seed); }
    /// A test's rollback: holds confirmation and keeps a checkpoint to go back to. Only
    /// a check build exports this and the two after it.
    pub fn hold(&mut self) -> u32 {
        let Some(sim) = self.sim.as_mut().filter(|_| !self.poisoned) else { return 1 };
        sim.hold_confirmation(); let held = sim.checkpoint(); deliver::queue(self).checkpoint = Some(held); 0
    }
    /// Goes back to the held checkpoint; the host presents it before ticking again.
    pub fn rewind(&mut self) -> u32 {
        if self.poisoned || self.sim.is_none() { return 1 }
        deliver::rewind(self)
    }
    /// Confirms every tick run, and delivers what that confirmed.
    pub fn confirm(&mut self) -> u32 {
        let Some(sim) = self.sim.as_mut().filter(|_| !self.poisoned) else { return 1 };
        if sim.confirm(Tick(sim.tick().0.saturating_sub(1))).is_err() { return 1 }
        self.call_driver(&mut |s| { s.deliver(); Ok(()) })
    }
    fn encode(&mut self, frame: Frame) {
        use Command::*;
        self.arena = frame.bytes.len() as u32;
        self.staged = frame.commands.iter().any(|c| matches!(c,
            CreateBuffer(..) | CreateTexture(..) | CreateTextureView(..) | CreateSampler(..)
            | CreateShaderModule(..) | CreateBindGroupLayout(..) | CreateBindGroup { .. }
            | CreatePipelineLayout(..) | CreateRenderPipeline(..)));
        self.output = exact_gpu_device::encode(&frame);
    }
    /// Encodes a frame for the binding to consume or own before it returns.
    pub fn frame(&mut self, id: u32, phase: f32) -> u32 {
        self.call_driver(&mut |s| {
            s.ready()?; let at = s.view(id)?;
            if !(0.0..=1.0).contains(&phase) { return Err(refusal::invalid_frame_phase()); }
            let target = s.target(id);
            let frame = s.renderer.as_mut().unwrap().frame(s.sim.as_ref().unwrap(), &s.views[at], phase, target);
            let mut commands = std::mem::take(&mut s.pending); commands.extend(frame.commands);
            s.encode(Frame { commands, bytes: frame.bytes }); Ok(())
        })
    }
    /// Reports the renderer's rectangles and visible colour counts, without advancing.
    pub fn report(&mut self, id: u32, phase: f32) -> u32 {
        self.call_driver(&mut |s| {
            s.ready()?; let at = s.view(id)?;
            if !(0.0..=1.0).contains(&phase) { return Err(refusal::invalid_report_phase()); }
            let report = s.renderer.as_ref().unwrap().report(s.sim.as_ref().unwrap(), &s.views[at], phase);
            s.output = report::bytes(report, &mut s.sort); Ok(())
        })
    }
    /// Returns the simulation hash as hexadecimal UTF-8 bytes.
    pub fn hash(&mut self) -> u32 {
        self.call_driver(&mut |s| { s.ready()?; s.output = format!("{:016x}", s.sim.as_ref().unwrap().hash()).into_bytes(); Ok(()) })
    }
    /// Returns canonical save bytes; refuses a poisoned session.
    pub fn save(&mut self) -> u32 {
        self.call_driver(&mut |s| { s.ready()?; s.output = s.sim.as_ref().unwrap().save(); Ok(()) })
    }
    /// Loads a staged world, then refreshes the renderer and all attached views.
    pub fn load<G: WebGame>(&mut self) -> u32 {
        self.call_driver(&mut |s| {
            s.ready()?;
            let sim = Sim::load::<G>(&s.bytes).map_err(|e| refusal::load_failed(refusal::load_error(e)))?;
            s.sim = Some(sim); s.sync(0); s.deliver(); Ok(())
        })
    }
    /// Rebuilds all device resources after the ring recovers a lost generation.
    pub fn rebuild(&mut self, generation: u32) -> u32 {
        self.call_driver(&mut |s| {
            s.ready()?;
            if generation <= s.generation { return Err(refusal::stale_generation()); }
            s.generation = generation; s.pending.clear(); s.renderer.as_mut().unwrap().rebuild(generation);
            for at in 0..s.views.len() { s.texture(at); } Ok(())
        })
    }
    /// The read-only state used by a host; hash and inspection share no host facts.
    pub fn state(&mut self) -> u32 {
        self.call_driver(&mut |s| {
            s.ready()?; let sim = s.sim.as_ref().unwrap();
            s.output = format!("{{\"tick\":{},\"hash\":\"{:016x}\",\"game\":{}}}", sim.tick().0, sim.hash(), (s.inspect)(sim)).into_bytes(); Ok(())
        })
    }
    /// One means draw, zero means rest, two means refused; never polls a device.
    pub fn wants_frame(&self, id: u32) -> u32 {
        if self.poisoned || self.sim.is_none() { return 2; }
        let Ok(at) = self.view(id) else { return 2; };
        self.renderer.as_ref().unwrap().wants_frame(self.sim.as_ref().unwrap(), &self.views[at]) as u32
    }
    pub fn panicked(&self) -> bool { self.poisoned }
    /// The world, to read, for a reader's part of the shell; none before `make` or once poisoned.
    pub fn world(&self) -> Option<&Sim> { self.sim.as_ref().filter(|_| !self.poisoned) }
    /// The tick the next advance admits. Refused sessions return the u64 sentinel.
    pub fn next_tick(&self) -> u64 { self.sim.as_ref().filter(|_| !self.poisoned).map_or(u64::MAX, |sim| sim.tick().0) }
    pub fn arena_len(&self) -> u32 { self.arena }
    pub fn staged(&self) -> u32 { self.staged as u32 }
}
