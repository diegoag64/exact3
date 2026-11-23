use std::sync::mpsc;
const RUN: usize = 2 * 1024 * 1024;
/// Session-owned mapped chunks. A chunk returns to the belt only after its copy completes.
pub(crate) struct UploadBelt {
    free: Vec<wgpu::Buffer>,
    tx: mpsc::Sender<wgpu::Buffer>,
    rx: mpsc::Receiver<wgpu::Buffer>,
    #[cfg(debug_assertions)]
    pub allocations: u64,
    #[cfg(debug_assertions)]
    pub written: u64,
    #[cfg(debug_assertions)]
    pub excess: bool,
}
impl UploadBelt {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            free: vec![],
            tx,
            rx,
            #[cfg(debug_assertions)]
            allocations: 0,
            #[cfg(debug_assertions)]
            written: 0,
            #[cfg(debug_assertions)]
            excess: false,
        }
    }
    pub fn write(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::Buffer,
        offset: u64,
        bytes: &[u8],
    ) {
        #[cfg(debug_assertions)]
        if self.excess {
            self.excess = false;
            self.write(device, queue, target, offset, bytes);
            self.excess = true;
        }
        if cfg!(target_arch = "wasm32") {
            // The browser binding reads the wasm slice directly; no JavaScript staging copy.
            queue.write_buffer(target, offset, bytes);
            #[cfg(debug_assertions)]
            {
                self.written += bytes.len() as u64;
            }
            return;
        }
        self.free.extend(self.rx.try_iter());
        for (run, data) in bytes.chunks(RUN).enumerate() {
            let buffer = self.free.pop().unwrap_or_else(|| {
                #[cfg(debug_assertions)]
                {
                    self.allocations += 1;
                }
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: RUN as u64,
                    usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: true,
                })
            });
            buffer
                .get_mapped_range_mut(..data.len() as u64)
                .expect("belt owns mapped chunk")
                .copy_from_slice(data);
            #[cfg(debug_assertions)]
            {
                self.written += data.len() as u64;
            }
            buffer.unmap();
            let mut encoder =
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            encoder.copy_buffer_to_buffer(
                &buffer,
                0,
                target,
                offset + (run * RUN) as u64,
                data.len() as u64,
            );
            queue.submit([encoder.finish()]);
            let tx = self.tx.clone();
            let ready = buffer.clone();
            buffer.map_async(wgpu::MapMode::Write, .., move |result| {
                // A failed mapping belongs to a lost device; its chunk cannot be reused.
                if result.is_ok() {
                    let _ = tx.send(ready);
                }
            });
        }
    }
}
