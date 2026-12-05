//! Where one frame's time goes on its thread, for the frame reading (`probe_frame.rs`).
//!
//! A device's context holds one record, and nothing is read while it is off, which is how
//! every other test runs. On, a lap gives the thread's CPU time and the elapsed time since
//! the lap before it to the phase it ends, so a frame's phases sum to the time from its
//! `submit` to the end of its `poll`. Each native call is counted by its kind, and one call
//! in `STRIDE` of a kind is timed by the elapsed clock alone: two readings of a clock around
//! each of 2,000 draws would cost more than a tenth of the frame they read. A lap reads the
//! thread's CPU clock, which is a system call, so a frame takes a lap only where a phase
//! ends that the reading names, and none for a surface where the device has none.
#![cfg_attr(not(feature = "corpus"), allow(dead_code))]
use crate::profile::{Path, Profile};
use std::{cell::Cell, time::Instant};

/// Of a kind's native calls, each one in this many is timed.
pub(crate) const STRIDE: u64 = 64;

macro_rules! kinds {
    ($(#[$doc:meta])* $name:ident, $count:ident: $($kind:ident = $text:literal),+ $(,)?) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum $name { $($kind),+ }
        pub(crate) const $count: usize = [$($name::$kind),+].len();
        impl $name {
            pub const ALL: [Self; $count] = [$(Self::$kind),+];
            fn text(self) -> &'static str {
                match self { $(Self::$kind => $text),+ }
            }
        }
    };
}

kinds! {
    /// The phases of a frame on its thread, in the order a frame meets them.
    Phase, PHASES:
    Check = "check the commands against the table and the device",
    Stage = "make the objects the frame creates",
    Completion = "read completion before recording",
    Wait = "wait for the oldest of three frames in flight",
    Acquire = "acquire surface images",
    Record = "begin the command buffer and record up to a pass",
    Scopes = "pass: attachments, buffer scopes and barriers",
    PassBegin = "pass: begin, viewport and scissor",
    Commands = "pass: its binds and draws",
    PassEnd = "pass: end",
    End = "record after the last pass and end the command buffer",
    Submit = "submit to the queue",
    Commit = "commit the tables and enqueue the replies",
    Present = "present",
    Poll = "poll: read completion and release finished frames",
}

kinds! {
    /// The kinds of native call a frame makes. Where the paths of a profile differ, the
    /// core path's call is named first and the legacy path's after the stroke.
    Call, CALLS:
    CreatePool = "vkCreateCommandPool",
    ResetPool = "vkResetCommandPool",
    ResetBuffer = "vkResetCommandBuffer",
    Allocate = "vkAllocateCommandBuffers",
    BeginBuffer = "vkBeginCommandBuffer",
    Barrier = "vkCmdPipelineBarrier2|vkCmdPipelineBarrier",
    Clear = "vkCmdFillBuffer, vkCmdClearColorImage, vkCmdClearDepthStencilImage",
    Copy = "vkCmdCopy*2 and vkCmdBlitImage|vkCmdCopy* and vkCmdBlitImage",
    BeginPass = "vkCmdBeginRendering|vkCmdBeginRenderPass",
    Viewport = "vkCmdSetViewport",
    Scissor = "vkCmdSetScissor",
    BlendConstants = "vkCmdSetBlendConstants",
    BindPipeline = "vkCmdBindPipeline",
    BindSets = "vkCmdBindDescriptorSets",
    BindVertex = "vkCmdBindVertexBuffers2|vkCmdBindVertexBuffers",
    BindIndex = "vkCmdBindIndexBuffer2|vkCmdBindIndexBuffer",
    Draw = "vkCmdDraw",
    DrawIndexed = "vkCmdDrawIndexed",
    DrawIndirect = "vkCmdDrawIndirect, vkCmdDrawIndexedIndirect",
    EndPass = "vkCmdEndRendering|vkCmdEndRenderPass",
    EndBuffer = "vkEndCommandBuffer",
    ResetFences = "vkResetFences",
    Submit = "vkQueueSubmit",
    Status = "vkWaitSemaphores, no timeout|vkWaitForFences, no timeout",
    Wait = "vkWaitSemaphores, one second|vkWaitForFences, one second",
    Free = "vkFreeCommandBuffers",
    DestroyPool = "vkDestroyCommandPool",
    Acquire = "vkAcquireNextImageKHR",
    Present = "vkQueuePresentKHR",
}

impl Phase {
    pub fn name(self) -> &'static str {
        self.text()
    }
}

impl Call {
    /// The native call of this kind on the profile's path.
    pub fn name(self, profile: &Profile) -> &'static str {
        let path = match self {
            Self::Barrier => profile.barriers,
            Self::Copy => profile.copies,
            Self::BeginPass | Self::EndPass => profile.rendering,
            Self::BindVertex => profile.vertex_binding,
            Self::BindIndex if profile.maintenance5 => Path::Core,
            Self::BindIndex => Path::Legacy,
            Self::Status | Self::Wait => profile.completion,
            _ => Path::Core,
        };
        let (core, legacy) = self.text().split_once('|').unwrap_or((self.text(), ""));
        if path == Path::Legacy && !legacy.is_empty() {
            legacy
        } else {
            core
        }
    }

    /// The one phase a call of this kind is made in, where there is one.
    pub fn phase(self) -> Option<Phase> {
        Some(match self {
            Self::CreatePool | Self::ResetPool | Self::ResetBuffer => Phase::Record,
            Self::Allocate | Self::BeginBuffer => Phase::Record,
            Self::BeginPass => Phase::PassBegin,
            Self::BlendConstants | Self::BindPipeline | Self::BindSets => Phase::Commands,
            Self::BindVertex | Self::BindIndex => Phase::Commands,
            Self::Draw | Self::DrawIndexed | Self::DrawIndirect => Phase::Commands,
            Self::EndPass => Phase::PassEnd,
            Self::EndBuffer => Phase::End,
            Self::ResetFences | Self::Submit => Phase::Submit,
            Self::Wait => Phase::Wait,
            Self::Acquire => Phase::Acquire,
            Self::Present => Phase::Present,
            // A barrier, a clear or a copy is recorded in or outside a pass's preparation,
            // a viewport or a scissor at a pass's start or among its commands, and
            // completion is read and a finished frame's buffer or pool released wherever
            // the frame settles.
            Self::Barrier | Self::Clear | Self::Copy | Self::Viewport | Self::Scissor => {
                return None;
            }
            Self::Status | Self::Free | Self::DestroyPool => return None,
        })
    }
}

/// What a seed has the record do wrong, to show that the reading's check refuses it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Fault {
    #[default]
    None,
    /// Calls of a kind are not counted.
    Uncounted(Call),
    /// A lap is not taken, so its time is given to the phase after it.
    Skipped(Phase),
    /// A phase's time is given to no phase.
    Lost(Phase),
}

/// The thread's CPU time in nanoseconds, where the system has that clock.
pub(crate) fn cpu_ns() -> u64 {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    {
        let t = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
        t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
    }
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    0
}

/// What a record held over the frames it was on for: nanoseconds, and counts.
#[derive(Clone, Debug)]
pub(crate) struct Sums {
    pub frames: u64,
    /// Each phase's CPU and elapsed time.
    pub phases: [[u64; 2]; PHASES],
    pub calls: [u64; CALLS],
    /// Of each kind, the calls that were timed and their elapsed time.
    pub timed: [[u64; 2]; CALLS],
}

#[derive(Default)]
pub(crate) struct Laps {
    on: Cell<bool>,
    /// The thread's CPU time and the instant at the last lap.
    last: Cell<Option<(u64, Instant)>>,
    frames: Cell<u64>,
    phases: [[Cell<u64>; 2]; PHASES],
    calls: [Cell<u64>; CALLS],
    timed: [[Cell<u64>; 2]; CALLS],
    pub fault: Cell<Fault>,
    /// The device's frames are a reading: each draw is checked once, as a product checks
    /// it, and not a second time whole for the tests' comparison (`preflight_tests.rs`),
    /// nor held to a device model as it is recorded (`render.rs`).
    pub product: Cell<bool>,
}

fn add(cell: &Cell<u64>, n: u64) {
    cell.set(cell.get() + n);
}

impl Laps {
    /// Forgets what it held and reads from the next frame on.
    pub fn start(&self) {
        let phases = self.phases.iter().flatten();
        let calls = self.calls.iter().chain(self.timed.iter().flatten());
        for cell in phases.chain(calls).chain([&self.frames]) {
            cell.set(0);
        }
        self.last.set(None);
        self.on.set(true);
    }

    /// Whether a frame's phases are being timed.
    pub fn timing(&self) -> bool {
        self.on.get()
    }

    /// Stops reading, and returns what was read.
    pub fn stop(&self) -> Sums {
        self.on.set(false);
        Sums {
            frames: self.frames.get(),
            phases: std::array::from_fn(|p| [0, 1].map(|clock| self.phases[p][clock].get())),
            calls: std::array::from_fn(|c| self.calls[c].get()),
            timed: std::array::from_fn(|c| [0, 1].map(|part| self.timed[c][part].get())),
        }
    }

    /// A frame begins: its first phase's time is counted from here.
    pub fn mark(&self) {
        if self.on.get() {
            add(&self.frames, 1);
            self.last.set(Some((cpu_ns(), Instant::now())));
        }
    }

    /// A phase ends: the time since the lap before it is its time.
    pub fn lap(&self, phase: Phase) {
        if !self.on.get() || self.fault.get() == Fault::Skipped(phase) {
            return;
        }
        let Some((cpu, at)) = self.last.get() else {
            return;
        };
        let now = (cpu_ns(), Instant::now());
        self.last.set(Some(now));
        if self.fault.get() != Fault::Lost(phase) {
            add(&self.phases[phase as usize][0], now.0 - cpu);
            add(
                &self.phases[phase as usize][1],
                (now.1 - at).as_nanos() as u64,
            );
        }
    }

    /// A native call of this kind begins, and ends where what this returns is dropped.
    pub fn native(&self, call: Call) -> Native<'_> {
        if !self.on.get() || self.fault.get() == Fault::Uncounted(call) {
            return Native(None);
        }
        let made = &self.calls[call as usize];
        add(made, 1);
        if !made.get().is_multiple_of(STRIDE) {
            return Native(None);
        }
        Native(Some((&self.timed[call as usize], Instant::now())))
    }
}

/// A native call in progress, and where its time is kept if it is one that is timed.
pub(crate) struct Native<'a>(Option<(&'a [Cell<u64>; 2], Instant)>);

impl Drop for Native<'_> {
    fn drop(&mut self) {
        if let Some((timed, from)) = self.0.take() {
            let nanos = from.elapsed().as_nanos() as u64;
            add(&timed[0], 1);
            add(&timed[1], nanos);
        }
    }
}
