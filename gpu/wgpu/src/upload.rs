use std::{collections::BTreeMap, sync::mpsc};
const RUN: usize = 2 * 1024 * 1024;
/// Retained pool ceiling: four 2 MiB chunks (8 MiB), holding two steady 2.5 MiB
/// frames across an in-flight map while dropping spikes.
pub(crate) const MAX_FREE_CHUNKS: usize = 4;
/// Retained CPU staging buffer ceiling (4 MiB, matching two chunks).
pub(crate) const MAX_STAGED_CAPACITY: usize = 2 * RUN;
/// Retained copy-op scratch ceiling (8,192 ops ~= 320 KiB, well above 10% scattered
/// dirty ranges at 64,000 entities while dropping one-off spikes).
pub(crate) const MAX_OPS_CAPACITY: usize = 8_192;
/// Session-owned mapped chunks. A chunk returns to the belt only after its copy
/// completes, and chunks or scratch capacity above the retained ceilings are dropped.
pub(crate) struct UploadBelt {
    free: Vec<wgpu::Buffer>,
    in_flight: usize,
    tx: mpsc::Sender<Option<wgpu::Buffer>>,
    rx: mpsc::Receiver<Option<wgpu::Buffer>>,
    staged: Vec<u8>,
    ops: Vec<(usize, u64, u32, u64, u64)>,
    #[cfg(debug_assertions)]
    pub stats: UploadStats,
}
#[cfg(debug_assertions)]
#[derive(Default)]
pub(crate) struct UploadStats {
    pub allocations: u64,
    pub encoders: u64,
    pub submissions: u64,
    pub written: u64,
    pub excess: bool,
    pub unpacked: bool,
    pub keep_all: bool,
}
impl UploadBelt {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            free: vec![],
            in_flight: 0,
            tx,
            rx,
            staged: vec![],
            ops: vec![],
            #[cfg(debug_assertions)]
            stats: UploadStats::default(),
        }
    }
    #[inline]
    fn keep_all(&self) -> bool {
        #[cfg(debug_assertions)]
        {
            self.stats.keep_all
        }
        #[cfg(not(debug_assertions))]
        {
            false
        }
    }
    pub fn pending(&self) -> bool {
        self.in_flight > 0
    }
    pub fn reclaim(&mut self) {
        let keep = self.keep_all();
        for returned in self.rx.try_iter() {
            self.in_flight -= 1;
            if let Some(buf) = returned
                && (keep || self.free.len() < MAX_FREE_CHUNKS)
            {
                self.free.push(buf);
            }
        }
        if !keep && self.free.len() > MAX_FREE_CHUNKS {
            self.free.truncate(MAX_FREE_CHUNKS);
        }
    }
    pub fn write(
        &mut self,
        queue: &wgpu::Queue,
        target_id: u32,
        target: &wgpu::Buffer,
        mut offset: u64,
        mut bytes: &[u8],
    ) {
        #[cfg(debug_assertions)]
        if self.stats.excess {
            self.stats.excess = false;
            self.write(queue, target_id, target, offset, bytes);
            self.stats.excess = true;
        }
        if bytes.is_empty() {
            return;
        }
        if cfg!(target_arch = "wasm32") {
            // The browser binding reads the wasm slice directly; no JavaScript staging copy.
            queue.write_buffer(target, offset, bytes);
            #[cfg(debug_assertions)]
            {
                self.stats.written += bytes.len() as u64;
            }
            return;
        }
        while !bytes.is_empty() {
            let (chunk, used) = (self.staged.len() / RUN, self.staged.len() % RUN);
            let take = bytes.len().min(RUN - used);
            self.staged.extend_from_slice(&bytes[..take]);
            self.ops
                .push((chunk, used as u64, target_id, offset, take as u64));
            bytes = &bytes[take..];
            offset += take as u64;
        }
    }
    pub fn flush(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        buffers: &BTreeMap<u32, wgpu::Buffer>,
    ) {
        if self.ops.is_empty() {
            return;
        }
        self.reclaim();
        let mut staging = Vec::with_capacity(self.staged.len().div_ceil(RUN));
        for data in self.staged.chunks(RUN) {
            let buf = self.free.pop().unwrap_or_else(|| {
                #[cfg(debug_assertions)]
                {
                    self.stats.allocations += 1;
                }
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: RUN as u64,
                    usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: true,
                })
            });
            buf.get_mapped_range_mut(..data.len() as u64)
                .expect("belt owns mapped chunk")
                .copy_from_slice(data);
            #[cfg(debug_assertions)]
            {
                self.stats.written += data.len() as u64;
            }
            buf.unmap();
            staging.push(buf);
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for (chunk, src, target, dst, len) in self.ops.drain(..) {
            encoder.copy_buffer_to_buffer(&staging[chunk], src, &buffers[&target], dst, len);
        }
        queue.submit([encoder.finish()]);
        #[cfg(debug_assertions)]
        {
            self.stats.encoders += 1;
            self.stats.submissions += 1;
        }
        let keep = self.keep_all();
        for buf in staging {
            if !keep && self.free.len() + self.in_flight >= MAX_FREE_CHUNKS {
                continue;
            }
            self.in_flight += 1;
            let (tx, ready) = (self.tx.clone(), buf.clone());
            buf.map_async(wgpu::MapMode::Write, .., move |result| {
                // A failed mapping belongs to a lost device; its chunk cannot be reused.
                let _ = tx.send(result.ok().map(|()| ready));
            });
        }
        self.staged.clear();
        if !keep {
            if self.staged.capacity() > MAX_STAGED_CAPACITY {
                self.staged = Vec::new();
            }
            if self.ops.capacity() > MAX_OPS_CAPACITY {
                self.ops = Vec::new();
            }
            if self.free.capacity() > MAX_FREE_CHUNKS * 2 {
                self.free.shrink_to(MAX_FREE_CHUNKS);
            }
        }
    }
    #[cfg(debug_assertions)]
    pub fn retained(&mut self) -> (usize, usize, usize) {
        self.reclaim();
        (
            self.free.len() + self.in_flight,
            self.staged.capacity(),
            self.ops.capacity(),
        )
    }
}
