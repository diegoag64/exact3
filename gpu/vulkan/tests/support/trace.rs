//! The barriers and copy regions the executor recorded, and seeded removals through the same
//! encoder path, for the generated check.
// The generated and corpus checks, built with the `corpus` feature, are what use the records
// and seeds; the library's own tests use the fault points and completion double alone.
#![cfg_attr(not(feature = "corpus"), allow(dead_code))]
use crate::hazards::{Access, Layout, Scope, Stage};
use ash::vk;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Seed {
    #[default]
    None,
    /// Drops every image layout transition after initialization.
    Transition,
    /// Drops image barriers that keep their layout.
    ImageVisibility,
    /// Drops buffer barriers whose destination is a shader read.
    BufferVisibility,
    /// Drops the transfer-to-host barrier before readback completion.
    HostRead,
    /// Leaves discarded contents in place.
    KeepDiscarded,
    /// Copies each buffer write as one region.
    LongCopy,
    /// Makes and releases a sampler at each pass.
    ObjectPerPass,
    /// Submits a second, empty command buffer for each frame with work.
    ExtraSubmit,
    /// Reuses what held completion still guards.
    IgnoreHold,
    /// Keeps one idle staging chunk per size in use instead of three.
    OneIdleChunk,
}

/// How many observations (completion reads and timed waits) each submission reads as
/// unfinished before the driver's own answer is consulted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Delay {
    #[default]
    None,
    Fixed(u32),
    /// Zero to three observations per submission, drawn from the seed and the serial.
    Seeded(u64),
}

impl Delay {
    /// `EXACT_VULKAN_LATE` = `1`, `2`, `3` or `seed:<n>` delays every device a test opens.
    fn from_env() -> Self {
        let Some(text) = std::env::var("EXACT_VULKAN_LATE")
            .ok()
            .filter(|t| !t.is_empty())
        else {
            return Self::None;
        };
        match text.strip_prefix("seed:") {
            Some(seed) => Self::Seeded(seed.parse().expect("EXACT_VULKAN_LATE=seed:<u64>")),
            None => Self::Fixed(text.parse().expect("EXACT_VULKAN_LATE=<observations>")),
        }
    }

    fn draw(self, serial: u64) -> u32 {
        match self {
            Self::None => 0,
            Self::Fixed(n) => n,
            Self::Seeded(seed) => {
                let mut z = (seed ^ serial.wrapping_mul(0x9e37_79b9_7f4a_7c15))
                    .wrapping_add(0x9e37_79b9_7f4a_7c15);
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                ((z ^ (z >> 31)) % 4) as u32
            }
        }
    }
}

/// Completion observed late, as a GPU reports it: a submission reads as unfinished for its
/// first observations, never before an older one finishes, and never again once finished.
/// A wait without a timeout blocks until the submission finished, so it finishes it, as does
/// a wait that returned.
#[derive(Default)]
pub(super) struct Late {
    pub delay: Delay,
    remaining: BTreeMap<u64, u32>,
    finished: u64,
    /// Observations that read a submission as unfinished.
    pub withheld: u64,
}

impl Late {
    /// Whether this delay withholds any observation.
    pub fn delays(&self) -> bool {
        !matches!(self.delay, Delay::None | Delay::Fixed(0))
    }

    fn pending(&mut self, serial: u64, timeout: Option<u64>) -> bool {
        if serial <= self.finished {
            return false;
        }
        let older = self.remaining.range(..serial).any(|(_, &n)| n > 0);
        let delay = self.delay;
        let left = self
            .remaining
            .entry(serial)
            .or_insert_with(|| delay.draw(serial));
        if timeout == Some(u64::MAX) || (!older && *left == 0) {
            self.finish(serial);
            return false;
        }
        *left = left.saturating_sub(1);
        self.withheld += 1;
        true
    }

    /// A wait that returned finished the submission and every older one.
    fn finish(&mut self, serial: u64) {
        self.finished = self.finished.max(serial);
        self.remaining = self.remaining.split_off(&(self.finished + 1));
    }
}

pub(super) struct Trace {
    pub seed: Seed,
    /// Calls at a point fail with a result, the given number of times.
    pub faults: Vec<(crate::ffi::Point, vk::Result, u32)>,
    /// A test double of the signalled value: serials above it read as pending, and each wait
    /// for one times out, until the given number of waits has passed.
    pub held: Option<(u64, u32)>,
    /// Completed submissions are not reaped while set.
    pub hold: bool,
    pub late: Late,
    /// Vulkan objects, memory blocks and command buffers made and released.
    pub created: u64,
    pub destroyed: u64,
    pub buffers: Vec<(Scope, Scope)>,
    pub images: Vec<(Layout, Layout, Scope, Scope)>,
    pub buffer_copy_bytes: Vec<u64>,
}

impl Default for Trace {
    fn default() -> Self {
        Self {
            seed: Seed::None,
            faults: vec![],
            held: None,
            hold: false,
            late: Late {
                delay: Delay::from_env(),
                ..Default::default()
            },
            created: 0,
            destroyed: 0,
            buffers: vec![],
            images: vec![],
            buffer_copy_bytes: vec![],
        }
    }
}

impl Trace {
    /// Takes the barrier and copy records and keeps the rest.
    pub fn take(&mut self) -> Self {
        Self {
            seed: self.seed,
            buffers: std::mem::take(&mut self.buffers),
            images: std::mem::take(&mut self.images),
            buffer_copy_bytes: std::mem::take(&mut self.buffer_copy_bytes),
            ..Default::default()
        }
    }

    pub fn hold_completion(&self) -> bool {
        self.hold && self.seed != Seed::IgnoreHold
    }

    pub fn count(&mut self, created: bool) {
        if created {
            self.created += 1;
        } else {
            self.destroyed += 1;
        }
    }

    pub fn fire(&mut self, point: crate::ffi::Point) -> Option<vk::Result> {
        let i = self.faults.iter().position(|f| f.0 == point)?;
        let result = self.faults[i].1;
        self.faults[i].2 -= 1;
        if self.faults[i].2 == 0 {
            let _ = self.faults.remove(i);
        }
        Some(result)
    }

    /// Whether an observation of `serial` (a read, or a wait with its timeout) withholds it.
    pub fn pending(&mut self, serial: u64, timeout: Option<u64>) -> bool {
        let Some((value, waits)) = &mut self.held else {
            return self.late.pending(serial, timeout);
        };
        if serial <= *value {
            return self.late.pending(serial, timeout);
        }
        if timeout.is_some() {
            if *waits == 0 {
                self.held = None;
                self.late.finish(serial);
                return false;
            }
            *waits -= 1;
        }
        true
    }

    pub fn barriers<'a>(
        &mut self,
        buffers: &[vk::BufferMemoryBarrier2<'a>],
        images: &[vk::ImageMemoryBarrier2<'a>],
    ) -> (
        Vec<vk::BufferMemoryBarrier2<'a>>,
        Vec<vk::ImageMemoryBarrier2<'a>>,
    ) {
        let shader = Stage::VERTEX_SHADER | Stage::FRAGMENT_SHADER;
        let buffers: Vec<_> = buffers
            .iter()
            .filter(|b| match self.seed {
                Seed::HostRead => !b.dst_access_mask.contains(Access::HOST_READ),
                Seed::BufferVisibility => !b.dst_stage_mask.intersects(shader),
                _ => true,
            })
            .copied()
            .collect();
        let images: Vec<_> = images
            .iter()
            .filter(|b| match self.seed {
                Seed::Transition => {
                    b.old_layout == b.new_layout || b.old_layout == Layout::UNDEFINED
                }
                Seed::ImageVisibility => b.old_layout != b.new_layout,
                _ => true,
            })
            .copied()
            .collect();
        let scope = |stage, access| Scope(stage, access);
        self.buffers.extend(buffers.iter().map(|b| {
            (
                scope(b.src_stage_mask, b.src_access_mask),
                scope(b.dst_stage_mask, b.dst_access_mask),
            )
        }));
        self.images.extend(images.iter().map(|b| {
            (
                b.old_layout,
                b.new_layout,
                scope(b.src_stage_mask, b.src_access_mask),
                scope(b.dst_stage_mask, b.dst_access_mask),
            )
        }));
        (buffers, images)
    }
}
