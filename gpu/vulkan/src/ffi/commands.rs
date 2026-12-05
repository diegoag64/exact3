//! Allocate and recycle command buffers on the owning graphics queue.
use super::{Context, Point, Rc, Result, vk};
use crate::presentation_mode::{Mode, Plain};
use ash::vk::Handle;
use std::{cell::RefCell, mem::size_of};

pub struct SharedPool {
    // Keep pointer alignment on ABIs with wider Vulkan handle alignment.
    pool: [u8; 8],
    free: Vec<vk::CommandBuffer>,
}

const _: () = assert!(
    size_of::<RefCell<SharedPool>>()
        == size_of::<(vk::CommandPool, RefCell<Vec<vk::CommandBuffer>>)>()
);

impl SharedPool {
    pub(super) fn new(pool: vk::CommandPool) -> Self {
        Self {
            pool: pool.as_raw().to_ne_bytes(),
            free: Vec::new(),
        }
    }

    pub(super) fn handle(&self) -> vk::CommandPool {
        vk::CommandPool::from_raw(u64::from_ne_bytes(self.pool))
    }
}

pub trait PoolCache: Clone + Default {
    type InFlight;

    fn take(&self, shared: &RefCell<SharedPool>) -> Option<(vk::CommandBuffer, vk::CommandPool)>;
    fn hold(&self, pool: vk::CommandPool) -> Self::InFlight;
    fn recycle(
        owner: &Self::InFlight,
        shared: &RefCell<SharedPool>,
        cmd: vk::CommandBuffer,
    ) -> Option<vk::CommandPool>;
    fn destroy_cached(&mut self, destroy: impl FnMut(vk::CommandPool));
}

impl PoolCache for () {
    type InFlight = ();

    fn take(&self, shared: &RefCell<SharedPool>) -> Option<(vk::CommandBuffer, vk::CommandPool)> {
        let mut shared = shared.borrow_mut();
        shared.free.pop().map(|cmd| (cmd, shared.handle()))
    }

    fn hold(&self, _: vk::CommandPool) {}

    fn recycle(
        _: &(),
        shared: &RefCell<SharedPool>,
        cmd: vk::CommandBuffer,
    ) -> Option<vk::CommandPool> {
        let mut shared = shared.borrow_mut();
        if shared.free.len() == 4 {
            return Some(shared.handle());
        }
        shared.free.push(cmd);
        None
    }

    fn destroy_cached(&mut self, _: impl FnMut(vk::CommandPool)) {}
}

#[cfg(any(target_os = "android", feature = "frame-pacing", test))]
mod paced {
    use super::*;

    #[derive(Clone, Default)]
    pub struct DedicatedPools(Rc<RefCell<Vec<(vk::CommandBuffer, vk::CommandPool)>>>);

    impl PoolCache for DedicatedPools {
        type InFlight = (Self, vk::CommandPool);

        fn take(&self, _: &RefCell<SharedPool>) -> Option<(vk::CommandBuffer, vk::CommandPool)> {
            self.0.borrow_mut().pop()
        }

        fn hold(&self, pool: vk::CommandPool) -> Self::InFlight {
            (self.clone(), pool)
        }

        fn recycle(
            (cache, pool): &Self::InFlight,
            _: &RefCell<SharedPool>,
            cmd: vk::CommandBuffer,
        ) -> Option<vk::CommandPool> {
            let mut free = cache.0.borrow_mut();
            if free.len() == 4 {
                return Some(*pool);
            }
            free.push((cmd, *pool));
            None
        }

        fn destroy_cached(&mut self, mut destroy: impl FnMut(vk::CommandPool)) {
            for (_, pool) in self.0.borrow_mut().drain(..) {
                destroy(pool);
            }
        }
    }
}

#[cfg(any(target_os = "android", feature = "frame-pacing", test))]
pub use paced::DedicatedPools;

impl Context {
    pub(super) fn command_pool_info(
        &self,
        flags: vk::CommandPoolCreateFlags,
    ) -> vk::CommandPoolCreateInfo<'static> {
        let info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(self.family)
            .flags(flags);
        #[cfg(all(test, feature = "surface-tests"))]
        self.trace.borrow_mut().command_pool_flags.push(info.flags);
        info
    }

    pub fn begin<M: Mode>(self: &Rc<Self>, pools: &M::PoolCache) -> Result<OwnedEncoder<M>> {
        self.inject(Point::AllocateCommand)?;
        // SAFETY: Each pool belongs to this queue family. A recycled buffer
        // has completed or was never submitted. A paced pool holds only that buffer.
        unsafe {
            let recycled = pools.take(&self.commands);
            let (cmd, pool) = match recycled {
                Some(pair) => pair,
                None => {
                    let pool = if M::PACED {
                        let flags = vk::CommandPoolCreateFlags::empty();
                        #[cfg(all(test, feature = "surface-tests"))]
                        let flags =
                            if self.trace.borrow().seed == crate::trace::Seed::PacedPoolReset {
                                vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER
                            } else {
                                flags
                            };
                        native!(self, CreatePool);
                        self.raw
                            .create_command_pool(&self.command_pool_info(flags), None)?
                    } else {
                        self.commands.borrow().handle()
                    };
                    let info = vk::CommandBufferAllocateInfo::default()
                        .command_pool(pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1);
                    native!(self, Allocate);
                    match self.raw.allocate_command_buffers(&info) {
                        Ok(commands) => (commands[0], pool),
                        Err(error) => {
                            if M::PACED {
                                native!(self, DestroyPool);
                                self.raw.destroy_command_pool(pool, None);
                            }
                            return Err(error);
                        }
                    }
                }
            };
            self.count(true);
            let encoder = OwnedEncoder {
                pool: pools.hold(pool),
                commands: Encoder {
                    cmd,
                    cx: self.clone(),
                },
            };
            if recycled.is_some() {
                if M::PACED {
                    native!(self, ResetPool);
                    self.raw
                        .reset_command_pool(pool, vk::CommandPoolResetFlags::empty())?;
                } else {
                    native!(self, ResetBuffer);
                    self.raw
                        .reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())?;
                }
            }
            self.inject(Point::Begin)?;
            native!(self, BeginBuffer);
            self.raw.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;
            Ok(encoder)
        }
    }
}

pub(crate) struct Encoder {
    pub(super) cmd: vk::CommandBuffer,
    pub cx: Rc<Context>,
}

pub(crate) struct OwnedEncoder<M: Mode> {
    pub commands: Encoder,
    pool: <M::PoolCache as PoolCache>::InFlight,
}

const _: () =
    assert!(size_of::<OwnedEncoder<Plain>>() == size_of::<(vk::CommandBuffer, Rc<Context>)>());

impl<M: Mode> Drop for OwnedEncoder<M> {
    fn drop(&mut self) {
        let Encoder { cmd, cx } = &self.commands;
        if let Some(pool) = M::PoolCache::recycle(&self.pool, &cx.commands, *cmd) {
            cx.release_commands::<M>(pool, *cmd);
        }
        cx.count(false);
    }
}

impl Context {
    pub(crate) fn destroy_cached_commands<M: Mode>(&self, pools: &mut M::PoolCache) {
        pools.destroy_cached(|pool| self.release_commands::<M>(pool, vk::CommandBuffer::null()));
    }

    #[inline]
    fn release_commands<M: Mode>(&self, pool: vk::CommandPool, cmd: vk::CommandBuffer) {
        // SAFETY: Only completed or unsubmitted buffers reach this path. A
        // dedicated pool holds only the one buffer being released.
        unsafe {
            if M::PACED {
                native!(self, DestroyPool);
                self.raw.destroy_command_pool(pool, None);
            } else {
                native!(self, Free);
                self.raw.free_command_buffers(pool, &[cmd]);
            }
        }
    }
}

const _: () = assert!(size_of::<<Plain as Mode>::PoolCache>() == 0);

#[test]
fn command_pool_ownership_adds_no_plain_queue_storage() {
    let mut shared = SharedPool::new(vk::CommandPool::from_raw(1));
    shared.free.push(vk::CommandBuffer::null());
    assert_eq!(size_of_val(&shared.free[0]), size_of::<vk::CommandBuffer>());
    assert_eq!(shared.handle().as_raw(), 1);
}
