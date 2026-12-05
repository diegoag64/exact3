use super::{Memory, Owned, vk};

pub(crate) struct Buffer {
    pub(super) handle: Owned<vk::Buffer>,
    pub(super) memory: Memory,
    pub size: u64,
}

impl Buffer {
    pub fn raw(&self) -> vk::Buffer {
        self.handle.raw
    }
    pub fn write(&mut self, offset: usize, length: usize) -> &mut [u8] {
        &mut self
            .memory
            .allocation
            .as_mut()
            .unwrap()
            .mapped_slice_mut()
            .expect("staging allocation is mapped")[offset..offset + length]
    }
    pub fn read(&self, offset: usize, length: usize) -> &[u8] {
        #[cfg(all(test, feature = "surface-tests"))]
        {
            self.memory.cx.trace.borrow_mut().readback_bytes += length as u64;
        }
        &self
            .memory
            .allocation
            .as_ref()
            .unwrap()
            .mapped_slice()
            .expect("readback allocation is mapped")[offset..offset + length]
    }
}
