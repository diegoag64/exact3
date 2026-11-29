//! Offscreen Direct3D 12 implementation of the device interface (LLP 1187 D1, D2, §10).
#![cfg(target_os = "windows")]
#![deny(unsafe_code, unsafe_op_in_unsafe_fn)]

mod convert;
mod encode;
mod ffi;
mod objects;
mod preflight;

use exact_gpu_device::*;
use exact_gpu_manifest::dxil::BakedDxilShader;
pub use ffi::DebugLayer;
use objects::{Object, Objects, Slots};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::Rc,
    time::{Duration, Instant},
};

macro_rules! counters {
    ($($field:ident),+ $(,)?) => {
        /// Development counts of native calls, read by the call-count laws.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct Counters {
            $(#[cfg(debug_assertions)] pub $field: u64,)+
        }
        impl Counters {$(
            fn $field(&mut self, _n: u64) {
                #[cfg(debug_assertions)]
                { self.$field += _n; }
            }
        )+}
    };
}
counters!(
    command_lists,
    submissions,
    resources,
    pipelines,
    root_signatures,
    draws,
    barriers,
    upload_chunks,
    readback_buffers,
    upload_bytes,
);

/// A submitted frame: its fence value, what its list and copies hold until then, and the
/// readbacks it delivers.
struct Flight {
    serial: u64,
    id: SubmissionId,
    encoder: ffi::Encoder,
    chunk: Option<Rc<ffi::Resource>>,
    readbacks: Vec<encode::Readback>,
}

/// The frames in flight, retired objects, live objects and pools of a device.
type Held = (
    VecDeque<Flight>,
    VecDeque<(u64, Object)>,
    Objects,
    Vec<ffi::Encoder>,
    Vec<Rc<ffi::Resource>>,
    Vec<Rc<ffi::Resource>>,
);

/// A device's native state that a submitted list may still reach: its frames in flight,
/// objects and pools, then its context (device, queue, fence and descriptor heaps), dropped
/// in that order.
struct Parked {
    _held: Held,
    serial: u64,
    cx: Rc<ffi::Context>,
}

impl Parked {
    /// Whether everything it holds may be released: its fence has reached its last value or
    /// its device's removal is confirmed. A short fence is signalled again on the queue,
    /// after every list executed there, and waited for.
    fn finished(&self) -> bool {
        let cx = &self.cx;
        if cx.completed() >= self.serial || cx.removed_reason().is_some() {
            return true;
        }
        if cx.signal_queue(self.serial).is_err() {
            return false;
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match cx.wait(self.serial, 20) {
                Ok(true) => return true,
                Ok(false) if Instant::now() < deadline => {}
                _ => return false,
            }
        }
    }
}

/// A session-owned direct queue. Use it on the session's GPU thread.
pub struct D3d12Device {
    /// The device, its queue, fence and descriptor heaps. Absent only after a recovery
    /// whose reopening failed.
    cx: Option<Rc<ffi::Context>>,
    /// Lost devices' state that a submitted list may still reach, kept reachable until its
    /// fence completes or removal is confirmed; it is released before the adapter is
    /// opened again.
    parked: Vec<Parked>,
    /// The adapter's name and identity, and the debug layer's report of its configuration,
    /// readable whether or not a device is open.
    adapter: (String, AdapterIdentity),
    startup: Vec<String>,
    debug: DebugLayer,
    table: ResourceTable,
    shaders: BTreeMap<ShaderKey, Rc<BakedDxilShader>>,
    objects: Objects,
    /// Each texture's state at the end of the last accepted frame; buffers decay to the
    /// common state after every submission, so only textures are kept.
    states: BTreeMap<u32, encode::State>,
    slots: Rc<RefCell<Slots>>,
    flight: VecDeque<Flight>,
    retired: VecDeque<(u64, Object)>,
    encoders: Vec<ffi::Encoder>,
    chunks: Vec<Rc<ffi::Resource>>,
    readback_buffers: Vec<Rc<ffi::Resource>>,
    replies: Vec<Reply>,
    serial: u64,
    completed: u64,
    lost: bool,
    counters: Counters,
    #[cfg(test)]
    seed: tests::Seed,
}

const OPEN: &str = "a device is open except while recovery replaces it";

/// What this executor grants: base instances only. Indirect draws stay ungranted until
/// their first vertex and instance reach the shader through a command signature.
const GRANTED: Capabilities = Capabilities::BASE_INSTANCE;

impl D3d12Device {
    /// Opens the high-performance hardware adapter without the debug layer.
    pub fn new(requested: Capabilities) -> Result<Self, String> {
        Self::open(
            requested,
            DebugLayer {
                layer: false,
                gpu_validation: false,
                break_on_error: false,
            },
        )
    }

    /// Opens it with the debug layer and GPU-based validation, breaking on any error or
    /// corruption message.
    pub fn with_debug_layer(requested: Capabilities) -> Result<Self, String> {
        Self::open(
            requested,
            DebugLayer {
                layer: true,
                gpu_validation: true,
                break_on_error: true,
            },
        )
    }

    pub fn open(requested: Capabilities, debug: DebugLayer) -> Result<Self, String> {
        let ungranted = Capabilities(requested.0 & !GRANTED.0);
        if ungranted.0 != 0 {
            return Err(format!(
                "ungranted Direct3D 12 capabilities {ungranted:?}; fix: request only base instances"
            ));
        }
        let cx = ffi::Context::open(debug)?;
        let slots = Rc::new(RefCell::new(Slots::new(&cx)));
        let adapter = AdapterIdentity {
            backend: 4,
            vendor: cx.vendor,
            device: cx.device_id,
        };
        Ok(Self {
            adapter: (cx.name.clone(), adapter.clone()),
            startup: cx.startup.clone(),
            cx: Some(Rc::new(cx)),
            parked: vec![],
            debug,
            table: ResourceTable::new(1, requested).with_adapter(adapter),
            shaders: BTreeMap::new(),
            objects: Objects::new(),
            states: BTreeMap::new(),
            slots,
            flight: VecDeque::new(),
            retired: VecDeque::new(),
            encoders: vec![],
            chunks: vec![],
            readback_buffers: vec![],
            replies: vec![],
            serial: 0,
            completed: 0,
            lost: false,
            counters: Counters::default(),
            #[cfg(test)]
            seed: tests::Seed::None,
        })
    }

    /// Registers baked records together, or none of them. Each is checked for its seal and
    /// every container's signature digest before it is kept; a key registered with another
    /// record is refused.
    pub fn register_shaders(&mut self, artifacts: Vec<BakedDxilShader>) -> Result<(), String> {
        let mut checked = BTreeMap::new();
        for artifact in artifacts {
            artifact.verify()?;
            let key = artifact.reflection.key;
            let previous = checked
                .get(&key)
                .or_else(|| self.shaders.get(&key).map(|s| s.as_ref()));
            if previous.is_some_and(|old| *old != artifact) {
                return Err("conflicting DXIL artifact for shader key; fix: bake one record with all vertex layouts".into());
            }
            checked.insert(key, artifact);
        }
        for (key, artifact) in checked {
            self.shaders.entry(key).or_insert_with(|| Rc::new(artifact));
        }
        Ok(())
    }

    pub(crate) fn cx(&self) -> &ffi::Context {
        self.cx.as_deref().expect(OPEN)
    }

    /// The adapter's name, vendor and device identifiers.
    pub fn adapter(&self) -> (String, AdapterIdentity) {
        self.adapter.clone()
    }

    /// The debug layer's report of its configuration when the device was made.
    pub fn debug_startup(&self) -> &[String] {
        &self.startup
    }

    /// Takes the debug layer's stored messages. A test fails on any.
    pub fn take_debug_messages(&self) -> Vec<String> {
        self.cx
            .as_deref()
            .map_or_else(Vec::new, ffi::Context::messages)
    }

    #[cfg(debug_assertions)]
    pub fn counters(&self) -> Counters {
        self.counters
    }

    /// Opens a new device after a loss, keeps the registered shaders and the replies not yet
    /// polled, and advances the generation. Direct3D 12 gives a process one device per
    /// adapter and replaces a removed one only once nothing holds it, so the lost device's
    /// state is released first when its work completed or its removal is confirmed;
    /// otherwise it stays reachable, carried to the new device, and is released by a later
    /// recovery that finds it finished.
    pub fn recover_device(&mut self) -> Result<(), String> {
        if !self.lost {
            return Err("device is live; fix: recover after loss".into());
        }
        let generation = self
            .table
            .generation
            .checked_add(1)
            .ok_or("Direct3D 12 generation exhausted")?;
        self.park();
        self.parked.retain(|p| !p.finished());
        #[cfg(test)]
        if self.seed == tests::Seed::FailReopen {
            return Err("Direct3D 12 device: seeded reopening failure".into());
        }
        let mut next = Self::open(self.table.capabilities, self.debug)?;
        next.parked = std::mem::take(&mut self.parked);
        next.shaders = std::mem::take(&mut self.shaders);
        next.table.reset(generation);
        next.replies = std::mem::take(&mut self.replies);
        #[cfg(test)]
        {
            next.seed = self.seed;
        }
        *self = next;
        Ok(())
    }

    /// Waits until the queue has finished everything submitted, then publishes it. A lost
    /// device whose submitted work has neither completed nor been removed is an error: that
    /// work may still be running.
    pub fn wait_idle(&mut self) -> Result<(), String> {
        if !self.flight.is_empty() {
            let cx = self.cx();
            let confirmed = cx.completed() >= self.serial || cx.removed_reason().is_some();
            if self.lost && !confirmed {
                return Err("Direct3D 12 device lost with submitted work whose completion is unconfirmed; fix: recover the device".into());
            }
            if !self.lost && !self.reached(self.serial)? {
                return Err("Direct3D 12 completion timed out".into());
            }
        }
        self.settle();
        Ok(())
    }

    /// Whether the fence reaches `value` within ten seconds of 20 ms waits; a removed device
    /// reads as reached, and its removal is found by the caller.
    fn reached(&self, value: u64) -> Result<bool, String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if self
                .cx()
                .wait(value, 20)
                .map_err(|e| ffi::failure("wait", &e))?
            {
                return Ok(true);
            }
            if Instant::now() > deadline {
                return Ok(false);
            }
        }
    }

    /// Moves the open device's native state into `parked`.
    fn park(&mut self) {
        let Some(cx) = self.cx.take() else {
            return;
        };
        self.parked.push(Parked {
            _held: (
                std::mem::take(&mut self.flight),
                std::mem::take(&mut self.retired),
                std::mem::take(&mut self.objects),
                std::mem::take(&mut self.encoders),
                std::mem::take(&mut self.chunks),
                std::mem::take(&mut self.readback_buffers),
            ),
            serial: self.serial,
            cx,
        });
    }

    /// Releases every device state whose submitted work completed or whose removal is
    /// confirmed; what a submitted list may still reach is kept for the life of the process.
    fn release(&mut self) {
        self.park();
        self.parked.retain(|p| !p.finished());
        std::mem::forget(std::mem::take(&mut self.parked));
    }

    fn reply(&mut self, id: SubmissionId, body: ReplyBody) {
        self.replies.push(Reply {
            submission: id,
            generation: self.table.generation,
            body,
        });
    }

    /// The one path for device removal: publishes what completed, faults the oldest
    /// submission in flight and reports the loss. What the queue may still use stays owned.
    fn lose(&mut self, reason: String) {
        if self.lost {
            return;
        }
        self.lost = true;
        #[cfg(test)]
        if self.seed == tests::Seed::ReleaseOnLoss {
            self.flight.clear();
        }
        if let Some(oldest) = self.flight.front() {
            let id = oldest.id;
            self.reply(
                id,
                ReplyBody::Fault {
                    command_index: None,
                    reason,
                },
            );
        }
        let generation = self.table.generation;
        self.reply(SubmissionId(0), ReplyBody::DeviceLost { generation });
    }

    /// The refusal of the command a native failure met, carrying the debug layer's report of
    /// it when the layer is on.
    fn stopped(&mut self, index: u32, what: &str, error: ffi::Error) -> Refusal {
        let mut reason = ffi::failure(what, &error);
        for message in self.take_debug_messages() {
            reason.push_str("; ");
            reason.push_str(&message);
        }
        if ffi::removed(&error) {
            self.lose(reason.clone());
        }
        Refusal {
            command_index: index,
            reason,
        }
    }

    /// Publishes completed frames in order, then releases what retired before them. A fence
    /// that reads `u64::MAX` belongs to a removed device.
    fn settle(&mut self) {
        if self.lost {
            return;
        }
        let completed = self.cx().completed();
        #[cfg(test)]
        let completed = if self.seed == tests::Seed::Removed {
            u64::MAX
        } else {
            completed
        };
        if completed == u64::MAX {
            let reason = self
                .cx()
                .removed_reason()
                .map_or("Direct3D 12 device removed".into(), |e| {
                    ffi::failure("device removed", &e)
                });
            self.lose(reason);
            return;
        }
        #[cfg(test)]
        let completed = completed.min(self.seed.completion_limit());
        while self.flight.front().is_some_and(|f| f.serial <= completed) {
            let f = self.flight.pop_front().expect("checked front");
            self.completed = f.serial;
            for readback in f.readbacks {
                match readback.read(self.cx()) {
                    Ok(body) => self.reply(f.id, body),
                    Err(e) => self.reply(
                        f.id,
                        ReplyBody::Fault {
                            command_index: None,
                            reason: ffi::failure("readback", &e),
                        },
                    ),
                }
                #[cfg(test)]
                if self.seed == tests::Seed::DropReadbackBuffers {
                    continue;
                }
                self.readback_buffers.push(readback.buffer);
            }
            #[cfg(test)]
            let chunk = f.chunk.filter(|_| self.seed != tests::Seed::DropChunks);
            #[cfg(not(test))]
            let chunk = f.chunk;
            self.chunks.extend(chunk);
            self.encoders.push(f.encoder);
        }
        while self
            .retired
            .front()
            .is_some_and(|(serial, _)| *serial <= self.completed)
        {
            self.retired.pop_front();
        }
    }

    /// Waits for the oldest submission: timed waits that recheck removal, then a fault after
    /// ten seconds.
    fn wait_oldest(&mut self) -> Result<(), String> {
        let serial = self.flight[0].serial;
        if !self.reached(serial)? {
            return Err("Direct3D 12 completion timed out; fix: recover the device".into());
        }
        if self.cx().completed() == u64::MAX {
            return Err("Direct3D 12 device removed while waiting".into());
        }
        Ok(())
    }

    fn check(&self, frame: &Frame) -> Result<ResourceChanges, Refusal> {
        if self.lost {
            return Err(Refusal {
                command_index: 0,
                reason: "Direct3D 12 device lost; fix: recover and rebuild".into(),
            });
        }
        let mut checks = preflight::Preflight::new(self, frame);
        validate_native(frame, &self.table, |c, view| checks.command(c, view))
    }

    fn run(&mut self, id: SubmissionId, frame: &Frame) -> Result<(), Refusal> {
        let changes = self.check(frame)?;
        let staged = match objects::stage(self, frame) {
            Ok(staged) => staged,
            Err((index, what, e)) => return Err(self.stopped(index, what, e)),
        };
        if encode::has_work(frame) {
            self.settle();
            if !self.lost && self.flight.len() == 3 {
                match self.wait_oldest() {
                    Ok(()) => self.settle(),
                    Err(reason) => self.lose(reason),
                }
            }
            if self.lost {
                return Err(Refusal {
                    command_index: 0,
                    reason: "Direct3D 12 device lost; fix: recover and rebuild".into(),
                });
            }
            let encoder = match self.encoders.pop() {
                Some(encoder) => encoder,
                None => match self.cx().encoder() {
                    Ok(encoder) => encoder,
                    Err(e) => return Err(self.stopped(0, "command list", e)),
                },
            };
            self.counters.command_lists(1);
            let recorded = encode::record(self, &encoder, frame, &staged);
            let (states, chunk, readbacks) = match recorded {
                Ok(done) => done,
                // A list whose recording failed may still be open and never reached the
                // queue, so it is dropped rather than pooled.
                Err((index, what, e)) => return Err(self.stopped(index, what, e)),
            };
            let serial = self.serial + 1;
            if let Err(e) = self.cx().submit(&encoder, serial) {
                // The list may have reached the queue before its signal failed, so its
                // completion can no longer be read: the device is taken as lost, the frame is
                // refused, and everything the list reaches (its readback buffers too) is kept
                // until its value is reached or removal is confirmed.
                let refusal = self.stopped(0, "submit", e);
                self.lose(refusal.reason.clone());
                self.serial = serial;
                self.flight.push_back(Flight {
                    serial,
                    id,
                    encoder,
                    chunk,
                    readbacks,
                });
                self.retired
                    .extend(staged.into_values().map(|object| (serial, object)));
                return Err(refusal);
            }
            self.counters.submissions(1);
            self.serial = serial;
            self.states.extend(states);
            self.flight.push_back(Flight {
                serial,
                id,
                encoder,
                chunk,
                readbacks,
            });
        }
        self.objects.extend(staged);
        self.table.commit(changes);
        for c in &frame.commands {
            match c {
                Command::Destroy(kind, h) => {
                    let object = self
                        .objects
                        .remove(&(*kind as u32, h.index))
                        .expect("validated live resource");
                    if *kind == Kind::Texture {
                        self.states.remove(&h.index);
                    }
                    self.retired.push_back((self.serial, object));
                }
                Command::CreateRenderPipeline(h, _) => self.reply(id, ReplyBody::PipelineReady(*h)),
                Command::BeginRenderPass(pass) => self.reply(
                    id,
                    ReplyBody::PassTime {
                        pass: pass.pass,
                        nanos: None,
                    },
                ),
                _ => {}
            }
        }
        self.reply(id, ReplyBody::Committed);
        Ok(())
    }
}

impl Device for D3d12Device {
    fn capabilities(&self) -> Capabilities {
        self.table.capabilities
    }
    fn generation(&self) -> u32 {
        self.table.generation
    }
    fn compiles_source(&self) -> bool {
        false
    }
    fn submit(&mut self, submission: SubmissionId, frame: &Frame) {
        if let Err(refusal) = self.run(submission, frame) {
            self.reply(submission, ReplyBody::Refused(refusal));
        }
    }
    fn poll(&mut self) -> Vec<Reply> {
        self.settle();
        std::mem::take(&mut self.replies)
    }
}

impl Drop for D3d12Device {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
#[path = "../tests/support/tests.rs"]
mod tests;
