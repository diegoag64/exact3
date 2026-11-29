//! Offscreen Vulkan implementation of the device interface (LLP 1187).
#![cfg(any(target_os = "linux", target_os = "android", target_os = "windows"))]
#![deny(unsafe_code, unsafe_op_in_unsafe_fn)]

mod convert;
mod encode;
mod ffi;
mod hazards;
mod legacy;
mod preflight;
mod profile;
mod render;
mod resources;
mod transfer;

use ash::vk;
use exact_gpu_device::*;
use exact_gpu_manifest::vulkan::BakedVulkanShader;
pub use profile::{Path, Profile};
use resources::{Object, Objects, Resources, Shader};
use std::{
    collections::{BTreeMap, VecDeque},
    rc::Rc,
    time::{Duration, Instant},
};
use transfer::{Belt, Transfers};

macro_rules! counters {
    ($($field:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct Counters {
            #[cfg(debug_assertions)]
            pub validation_entries: u64,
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
    command_buffers,
    queue_submissions,
    completion_signals,
    passes,
    draws,
    draw_vertices,
    draw_indices,
    draw_instances,
    pipeline_binds,
    group_lookups,
    descriptor_binds,
    vertex_binds,
    index_binds,
    resources,
    views,
    pipelines,
    render_passes,
    framebuffers,
    barrier_calls,
    image_barriers,
    buffer_barriers,
    buffer_copies,
    staging_allocations,
    upload_bytes,
    retired,
);

struct Flight {
    serial: u64,
    id: SubmissionId,
    _encoder: ffi::Encoder,
    _unaccepted_passes: Option<legacy::Cache>,
    transfers: Transfers,
}

/// A session-owned graphics queue. Use it on the session's GPU thread.
pub struct VulkanDevice {
    cx: Rc<ffi::Context>,
    table: ResourceTable,
    shaders: BTreeMap<ShaderKey, Rc<Shader>>,
    flight: VecDeque<Flight>,
    passes: legacy::Cache,
    objects: Objects,
    hazards: hazards::Hazards,
    formats: preflight::Formats,
    replies: Vec<Reply>,
    retired: VecDeque<(u64, Object)>,
    belt: Belt,
    serial: u64,
    /// The last view identity given.
    view_ids: u64,
    completed: u64,
    validation: bool,
    timeline: bool,
    lost: bool,
    /// How long the fourth frame waits for the oldest before the device is taken as lost.
    wait_limit: Duration,
    counters: Counters,
}

impl VulkanDevice {
    pub fn new(requested: Capabilities) -> Result<Self, String> {
        Self::open(requested, false, true)
    }

    pub fn with_validation(requested: Capabilities) -> Result<Self, String> {
        Self::open(requested, true, true)
    }

    fn open(requested: Capabilities, validation: bool, timeline: bool) -> Result<Self, String> {
        let cx = ffi::Context::open(validation, timeline, requested)?;
        let adapter = identity(&cx);
        let formats = preflight::formats(&cx);
        Ok(Self {
            cx,
            formats,
            table: ResourceTable::new(1, requested).with_adapter(adapter),
            shaders: BTreeMap::new(),
            objects: Objects::new(),
            passes: Default::default(),
            hazards: Default::default(),
            replies: vec![],
            flight: VecDeque::new(),
            retired: VecDeque::new(),
            belt: Default::default(),
            serial: 0,
            view_ids: 0,
            completed: 0,
            validation,
            timeline,
            lost: false,
            wait_limit: Duration::from_secs(10),
            counters: Counters::default(),
        })
    }

    /// Registers the call's records together, or none of them. A record is checked for
    /// corruption, shape and device limits before any driver call, and a key already
    /// registered, or named twice, with another record is refused.
    fn register(&mut self, artifacts: Vec<BakedVulkanShader>) -> Result<(), String> {
        let limits = self.cx.properties.limits;
        let mut checked: BTreeMap<_, BakedVulkanShader> = BTreeMap::new();
        for artifact in artifacts {
            artifact.verify()?;
            let key = artifact.reflection.key;
            let previous = checked
                .get(&key)
                .or_else(|| self.shaders.get(&key).map(|s| &s.artifact));
            if previous.is_some_and(|old| *old != artifact) {
                return Err(
                    "conflicting Vulkan artifact for shader key; fix: bake one record with all vertex layouts".into(),
                );
            }
            if artifact.reflection.entries.iter().any(|entry| {
                entry
                    .bindings
                    .iter()
                    .any(|b| b.group >= limits.max_bound_descriptor_sets)
                    || entry
                        .vertex_inputs
                        .iter()
                        .any(|&v| v >= limits.max_vertex_input_attributes)
            }) {
                return Err("Vulkan shader slot limit; fix: reduce shader binding groups or vertex locations".into());
            }
            checked.insert(key, artifact);
        }
        let mut staged = BTreeMap::new();
        for (key, artifact) in checked {
            if self.shaders.contains_key(&key) {
                continue;
            }
            let modules = artifact
                .modules
                .iter()
                .map(|words| {
                    let info = vk::ShaderModuleCreateInfo::default().code(words);
                    self.cx.shader(&info).map_err(ffi::failure)
                })
                .collect::<Result<_, _>>()?;
            staged.insert(key, Rc::new(Shader { artifact, modules }));
        }
        self.shaders.extend(staged);
        Ok(())
    }

    pub fn profile(&self) -> Profile {
        self.cx.profile
    }

    pub fn adapter_identity(&self) -> AdapterIdentity {
        identity(&self.cx)
    }

    pub fn take_validation_messages(&self) -> Vec<String> {
        self.cx.take_diagnostics()
    }

    #[cfg(debug_assertions)]
    pub fn counters(&self) -> Counters {
        self.counters
    }

    #[cfg(debug_assertions)]
    pub fn reset_counters(&mut self) {
        self.counters = Counters::default();
    }

    pub fn recover_device(&mut self) -> Result<(), String> {
        if !self.lost {
            return Err("device is live; fix: recover after loss".into());
        }
        let generation = self
            .generation()
            .checked_add(1)
            .ok_or("Vulkan generation exhausted")?;
        let mut next = Self::open(self.capabilities(), self.validation, self.timeline)?;
        next.register(self.shaders.values().map(|s| s.artifact.clone()).collect())?;
        next.table.reset(generation);
        next.replies = std::mem::take(&mut self.replies);
        *self = next;
        Ok(())
    }

    fn check(&self, frame: &Frame) -> Result<ResourceChanges, Refusal> {
        if self.lost {
            return Err(Refusal {
                command_index: 0,
                reason: "Vulkan device lost; fix: recover and rebuild".into(),
            });
        }
        let mut checks = preflight::Preflight::new(self, frame);
        validate_native(frame, &self.table, |c, view| checks.command(c, view))
    }

    fn reply(&mut self, id: SubmissionId, body: ReplyBody) {
        self.replies.push(Reply {
            submission: id,
            generation: self.generation(),
            body,
        });
    }

    /// The one path for device loss, wherever it is met: publishes what had completed, faults
    /// the oldest submission still in flight and reports the loss. Work that may have reached
    /// the queue stays owned until teardown, and recovery is available.
    fn lose(&mut self, reason: String) {
        if self.lost {
            return;
        }
        let _ = self.reap();
        self.lost = true;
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
        self.reply(
            SubmissionId(0),
            ReplyBody::DeviceLost {
                generation: self.generation(),
            },
        );
    }

    /// Turns a failure into the refusal of the command that met it, taking the loss path
    /// first when the failure is device loss.
    fn stopped(&mut self, index: u32, error: ffi::Error) -> Refusal {
        let lost = error.lost();
        let reason = error.reason();
        if lost {
            self.lose(reason.clone());
        }
        Refusal {
            command_index: index,
            reason,
        }
    }

    /// Publishes what completed; a failure to read completion is device loss.
    fn settle(&mut self) {
        if !self.lost
            && let Err(e) = self.reap()
        {
            self.lose(ffi::failure(e));
        }
    }

    fn reap(&mut self) -> Result<(), vk::Result> {
        while let Some(next) = self.flight.front() {
            if !self.cx.completed(next.serial)? {
                break;
            }
            #[cfg(test)]
            if self.cx.trace.borrow().hold_completion() {
                break;
            }
            let f = self.flight.pop_front().unwrap();
            self.completed = f.serial;
            for body in self.belt.finish(f.transfers) {
                self.reply(f.id, body);
            }
        }
        while self
            .retired
            .front()
            .is_some_and(|(serial, _)| *serial <= self.completed)
        {
            if let Some((_, Object::TextureView(view))) = self.retired.pop_front()
                && self.cx.profile.rendering == Path::Legacy
                && view
                    .texture
                    .desc
                    .usage
                    .contains(TextureUsage::RENDER_ATTACHMENT)
            {
                self.passes.retire(view.id);
            }
            self.counters.retired(1);
        }
        self.passes.evict(self.completed);
        Ok(())
    }

    /// Waits for the oldest submission: a bounded poll, then timed waits that recheck
    /// completion and device loss, then a fault and device loss after `WAIT_LIMIT`.
    fn wait_oldest(&mut self) -> Result<(), String> {
        let serial = self.flight[0].serial;
        let spin_until = Instant::now() + Duration::from_micros(100);
        for _ in 0..4096 {
            if self.cx.completed(serial).map_err(ffi::failure)? {
                return Ok(());
            }
            if Instant::now() >= spin_until {
                break;
            }
            std::hint::spin_loop();
        }
        let limit = Instant::now() + self.wait_limit;
        loop {
            match self.cx.wait(serial, 20_000_000) {
                Ok(()) => return Ok(()),
                Err(vk::Result::TIMEOUT) if Instant::now() < limit => {}
                Err(vk::Result::TIMEOUT) => {
                    return Err("Vulkan completion timed out; fix: recover the device".into());
                }
                Err(e) => return Err(ffi::failure(e)),
            }
        }
    }

    /// Records and submits one frame's work. `Err((refusal, true))` means the work may have
    /// reached the queue, so what it uses must outlive it.
    fn submit_work(
        &mut self,
        id: SubmissionId,
        frame: &Frame,
        staged: &Objects,
        pass_delta: &mut legacy::Cache,
    ) -> Result<(), (Refusal, bool)> {
        let unavailable = |reason: String| {
            (
                Refusal {
                    command_index: 0,
                    reason,
                },
                false,
            )
        };
        self.settle();
        if !self.lost && self.flight.len() == 3 {
            match self.wait_oldest() {
                Ok(()) => self.settle(),
                Err(reason) => self.lose(reason),
            }
        }
        if self.lost {
            return Err(unavailable(
                "Vulkan device lost; fix: recover and rebuild".into(),
            ));
        }
        if self.flight.len() == 3 {
            return Err(unavailable(
                "Vulkan queue unavailable; fix: advance or recover completion".into(),
            ));
        }
        let serial = self
            .serial
            .checked_add(1)
            .ok_or_else(|| unavailable("Vulkan serial exhausted".into()))?;
        let encoder = match self.cx.begin() {
            Ok(encoder) => encoder,
            Err(e) => return Err((self.stopped(0, e.into()), false)),
        };
        self.counters.command_buffers(1);
        let mut recording = encode::Recording::new(&self.hazards);
        let resources = Resources {
            live: &self.objects,
            staged,
        };
        let mut passes = legacy::Passes {
            live: &self.passes,
            pending: pass_delta,
        };
        let recorded = recording.run(
            &encoder,
            frame,
            &resources,
            &mut self.belt,
            &mut passes,
            &mut self.counters,
        );
        let encode::Recording { access, transfers } = recording;
        let hazards = access.changes;
        let ended = recorded.and_then(|()| self.cx.end(&encoder).map_err(|e| (0, e.into())));
        if let Err((index, e)) = ended {
            drop(encoder);
            self.belt.abort(transfers);
            return Err((self.stopped(index, e), false));
        }
        match self.cx.submit(&encoder, serial) {
            Ok(()) => {}
            Err(vk::Result::ERROR_DEVICE_LOST) => {
                // The submission counts as made: it is refused, and kept until lost-device
                // teardown behind the older submissions the loss faults.
                let refusal = self.stopped(0, vk::Result::ERROR_DEVICE_LOST.into());
                self.serial = serial;
                self.flight.push_back(Flight {
                    serial,
                    id,
                    _encoder: encoder,
                    _unaccepted_passes: Some(std::mem::take(pass_delta)),
                    transfers,
                });
                return Err((refusal, true));
            }
            Err(e) => {
                drop(encoder);
                self.belt.abort(transfers);
                return Err((self.stopped(0, e.into()), false));
            }
        }
        self.counters.queue_submissions(1);
        self.counters.completion_signals(1);
        self.serial = serial;
        self.hazards.commit(hazards);
        self.belt.accepted(&transfers);
        #[cfg(test)]
        if self.cx.trace.borrow().seed == trace::Seed::OneIdleChunk {
            self.belt.quota.values_mut().for_each(|q| *q /= 3);
        }
        self.flight.push_back(Flight {
            serial,
            id,
            _encoder: encoder,
            _unaccepted_passes: None,
            transfers,
        });
        Ok(())
    }

    fn run(&mut self, id: SubmissionId, frame: &Frame) -> Result<(), Refusal> {
        let changes = self.check(frame)?;
        #[cfg(debug_assertions)]
        {
            self.counters.validation_entries += changes.entries_visited();
        }
        let mut pass_delta = legacy::Cache::default();
        let staged = match self.stage(frame, &mut pass_delta) {
            Ok(staged) => staged,
            Err((index, e)) => return Err(self.stopped(index, e)),
        };
        if encode::has_work(frame) {
            if let Err((refusal, submitted)) = self.submit_work(id, frame, &staged, &mut pass_delta)
            {
                if submitted {
                    let serial = self.serial;
                    self.retired
                        .extend(staged.into_values().map(|object| (serial, object)));
                }
                drop(pass_delta);
                return Err(refusal);
            }
            #[cfg(test)]
            if self.cx.trace.borrow().seed == trace::Seed::ExtraSubmit {
                let empty = Frame {
                    commands: vec![],
                    bytes: vec![],
                };
                self.submit_work(id, &empty, &staged, &mut pass_delta)
                    .map_err(|(r, _)| r)?;
            }
        }
        self.passes.commit(pass_delta, self.serial);
        self.objects.extend(staged);
        self.table.commit(changes);
        for c in &frame.commands {
            match c {
                Command::Destroy(kind, h) => {
                    let object = self
                        .objects
                        .remove(&(*kind as u32, h.index))
                        .expect("validated live resource");
                    match &object {
                        Object::Texture(t) => self.hazards.remove_image(h.index, t),
                        Object::Buffer(_) => self.hazards.remove_buffer(h.index),
                        _ => {}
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

fn identity(cx: &ffi::Context) -> AdapterIdentity {
    AdapterIdentity {
        backend: 3,
        vendor: cx.properties.vendor_id,
        device: cx.properties.device_id,
    }
}

impl Device for VulkanDevice {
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

impl Drop for VulkanDevice {
    /// Releases in-flight work once the queue is idle or the device is lost. When neither is
    /// established, everything the queue may still use, and the device, is kept.
    fn drop(&mut self) {
        if self.flight.is_empty() && self.retired.is_empty() {
            return;
        }
        match self.cx.idle() {
            Ok(()) | Err(vk::Result::ERROR_DEVICE_LOST) => {}
            Err(_) => {
                std::mem::forget(std::mem::take(&mut self.flight));
                std::mem::forget(std::mem::take(&mut self.retired));
                std::mem::forget(std::mem::take(&mut self.objects));
                std::mem::forget(std::mem::take(&mut self.passes));
                std::mem::forget(std::mem::take(&mut self.belt));
                std::mem::forget(self.cx.clone());
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/support/model.rs"]
mod model;
#[cfg(test)]
#[path = "../tests/support/profile_tests.rs"]
mod profile_tests;
#[cfg(test)]
#[path = "../tests/support/tests.rs"]
mod tests;
#[cfg(test)]
#[path = "../tests/support/trace.rs"]
mod trace;

#[cfg(all(test, feature = "corpus"))]
#[path = "../tests/support/corpus.rs"]
mod corpus;
#[cfg(all(test, feature = "corpus"))]
#[path = "../tests/support/fixtures.rs"]
mod fixtures;
#[cfg(all(test, feature = "corpus"))]
#[path = "../tests/support/lifetimes.rs"]
mod lifetimes;
#[cfg(all(test, feature = "corpus"))]
#[path = "../tests/support/qualification.rs"]
mod qualification;
