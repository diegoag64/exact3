//! Pipeline creation from several threads, and the pipeline cache's bytes.
use super::*;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

/// Creates pipelines from any thread. A device takes concurrent pipeline creation, and so
/// does a pipeline cache made without the externally-synchronized flag.
#[derive(Clone, Copy)]
pub(crate) struct Compiler<'a> {
    raw: &'a ash::Device,
    cache: vk::PipelineCache,
    #[cfg(test)]
    live: &'a AtomicI64,
    #[cfg(test)]
    first: &'a AtomicBool,
    #[cfg(test)]
    nanos: &'a AtomicU64,
}

/// The order a test holds two compilations of one batch to, whatever threads they run on.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Turn {
    #[default]
    Free,
    /// Returns, and only then lets the second return.
    First,
    /// Returns only after the first has.
    Second,
}

/// Says a compilation dealt the first turn has returned, when it is dropped.
#[cfg(test)]
pub(crate) struct Returned<'a>(Option<&'a AtomicBool>);

#[cfg(test)]
impl Drop for Returned<'_> {
    fn drop(&mut self) {
        if let Some(first) = self.0 {
            first.store(true, Ordering::Release);
        }
    }
}

/// A pipeline as the thread that created it returns it. It is destroyed with this value
/// unless the device's thread takes it, so a batch that fails and a thread that panics leave
/// no pipeline behind.
pub(crate) struct Made<'a> {
    raw: vk::Pipeline,
    by: Compiler<'a>,
}

impl Drop for Made<'_> {
    fn drop(&mut self) {
        self.raw.destroy(self.by.raw);
        #[cfg(test)]
        self.by.live.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What one pipeline's creation is dealt in place of the driver's own answer. Outside a test
/// that is nothing.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Dealt {
    /// The native call's result.
    pub fault: Option<vk::Result>,
    /// The thread that compiles the pipeline panics.
    #[cfg(test)]
    pub panics: bool,
    /// What the driver's feedback reads as: the whole pipeline's flags, and each stage's.
    #[cfg(test)]
    pub feedback: Option<(
        vk::PipelineCreationFeedbackFlags,
        vk::PipelineCreationFeedbackFlags,
    )>,
    /// When the compilation returns beside another of its batch.
    #[cfg(test)]
    pub turn: Turn,
}

impl<'a> Compiler<'a> {
    pub fn create(&self, info: vk::GraphicsPipelineCreateInfo<'_>) -> Result<Made<'a>> {
        #[cfg(test)]
        let started = std::time::Instant::now();
        // SAFETY: Checked pipeline layout, formats and shader entries belong to this device,
        // which the borrow keeps alive.
        let raw = unsafe {
            match self
                .raw
                .create_graphics_pipelines(self.cache, &[info], None)
            {
                Ok(p) => Ok(p[0]),
                Err((partial, error)) => {
                    for p in partial {
                        self.raw.destroy_pipeline(p, None);
                    }
                    Err(error)
                }
            }
        };
        #[cfg(test)]
        self.nanos
            .fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
        let raw = raw?;
        #[cfg(test)]
        self.live.fetch_add(1, Ordering::Relaxed);
        Ok(Made { raw, by: *self })
    }

    /// Holds a compilation to its dealt turn: the second waits here until the first returns.
    #[cfg(test)]
    pub fn turn(&self, turn: Turn) -> Returned<'a> {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while turn == Turn::Second && !self.first.load(Ordering::Acquire) {
            assert!(std::time::Instant::now() < until, "no first compilation");
            std::thread::yield_now();
        }
        Returned((turn == Turn::First).then_some(self.first))
    }
}

impl Context {
    pub fn compiler(&self) -> Compiler<'_> {
        Compiler {
            raw: &self.raw,
            #[cfg(test)]
            cache: if self.trace.borrow().no_cache {
                vk::PipelineCache::null()
            } else {
                self.cache
            },
            #[cfg(not(test))]
            cache: self.cache,
            #[cfg(test)]
            live: &self.live_pipelines,
            #[cfg(test)]
            first: {
                // Each batch deals its own turns.
                self.first_returned.store(false, Ordering::Release);
                &self.first_returned
            },
            #[cfg(test)]
            nanos: &self.pipeline_nanos,
        }
    }

    /// What the next pipeline's creation is dealt, in command order on the calling thread.
    pub fn deal_pipeline(&self) -> Dealt {
        #[cfg(test)]
        {
            let dealt = self.trace.borrow_mut().pipeline();
            if let Some(dealt) = dealt {
                if dealt.fault.is_some() || dealt.panics {
                    crate::trace::injected();
                }
                return dealt;
            }
        }
        Dealt {
            fault: self.inject(Point::Pipeline).err(),
            #[cfg(test)]
            panics: false,
            #[cfg(test)]
            feedback: None,
            #[cfg(test)]
            turn: Turn::Free,
        }
    }

    /// A scripted refusal to start the next compilation thread, as an exhausted host refuses.
    pub fn spawn_fault(&self) -> std::io::Result<()> {
        #[cfg(test)]
        if self.trace.borrow_mut().spawn() {
            crate::trace::injected();
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        Ok(())
    }

    /// Takes a made pipeline for the device, on its thread.
    pub fn own_pipeline(self: &Rc<Self>, made: Made<'_>) -> Owned<vk::Pipeline> {
        let raw = made.raw;
        std::mem::forget(made);
        Owned::new(raw, self)
    }

    /// Pipelines the driver has made on this device and nothing has destroyed.
    #[cfg(all(test, feature = "corpus"))]
    pub fn live_pipelines(&self) -> i64 {
        self.live_pipelines.load(Ordering::Relaxed)
    }

    /// The time this device's pipeline-creating native calls have taken, over every thread.
    #[cfg(all(test, feature = "corpus"))]
    pub fn pipeline_call_ms(&self) -> f64 {
        self.pipeline_nanos.load(Ordering::Relaxed) as f64 / 1e6
    }

    /// The cache's bytes, which begin with the driver's header; or, where they are more than
    /// `limit`, only their count: the driver is asked for the count first, and nothing is
    /// allocated for a cache past the limit.
    pub fn cache_data(&self, limit: usize) -> Result<std::result::Result<Vec<u8>, usize>> {
        let read = self.raw.fp_v1_0().get_pipeline_cache_data;
        let mut size = 0;
        // SAFETY: The cache lives as long as this device, and reading it takes no lock of ours.
        // No pipeline is being created, so the driver fills the count it gave, in a buffer of
        // that capacity.
        unsafe {
            read(
                self.raw.handle(),
                self.cache,
                &mut size,
                std::ptr::null_mut(),
            )
            .result()?;
            if size > limit {
                return Ok(Err(size));
            }
            let mut bytes = Vec::<u8>::with_capacity(size);
            read(
                self.raw.handle(),
                self.cache,
                &mut size,
                bytes.as_mut_ptr().cast(),
            )
            .result()?;
            bytes.set_len(size);
            Ok(Ok(bytes))
        }
    }
}
