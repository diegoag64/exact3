//! Pipeline creation from several threads, and the pipeline cache's bytes.
use super::*;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};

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
    #[cfg(test)]
    calls: &'a Calls,
    /// A probe's warming call: none of the frame's, and outside its summed time.
    #[cfg(test)]
    warm: bool,
}

/// One native pipeline call, as a probe prints it.
#[cfg(test)]
#[cfg_attr(not(feature = "corpus"), allow(dead_code))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Call {
    pub thread: std::thread::ThreadId,
    pub nanos: u64,
    /// The processor the thread was on as the call began and as it returned, where the
    /// system says.
    pub cpus: Option<(usize, usize)>,
    /// The native calls in flight as this one began, itself among them.
    pub beside: usize,
    /// A probe's warming call, which made none of the frame's pipelines.
    pub warm: bool,
}

/// A device's native pipeline calls, in the order they returned, counted on every thread.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Calls {
    flying: AtomicUsize,
    /// A call that has begun waits for this many in flight, at most this many milliseconds,
    /// before it is made: a test's hold, which shows how many a setting lets meet.
    pub meet: (AtomicUsize, AtomicU64),
    pub made: std::sync::Mutex<Vec<Call>>,
}

/// The processor the calling thread is on.
#[cfg(test)]
pub(crate) fn cpu() -> Option<usize> {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    return Some(rustix::thread::sched_getcpu());
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    None
}

#[cfg(test)]
impl Calls {
    /// Counts a call in flight, and says how many are and where its thread is.
    fn begin(&self) -> (usize, Option<usize>) {
        let beside = self.flying.fetch_add(1, Ordering::AcqRel) + 1;
        let meet = self.meet.0.load(Ordering::Relaxed);
        // A reading holds nothing, and reads no clock here.
        if meet > 0 {
            let wait = std::time::Duration::from_millis(self.meet.1.load(Ordering::Relaxed));
            let until = std::time::Instant::now() + wait;
            while self.flying.load(Ordering::Acquire) < meet && std::time::Instant::now() < until {
                std::thread::yield_now();
            }
        }
        (beside, cpu())
    }

    fn end(&self, (beside, from): (usize, Option<usize>), nanos: u64, warm: bool) {
        let call = Call {
            thread: std::thread::current().id(),
            nanos,
            cpus: from.zip(cpu()),
            beside,
            warm,
        };
        self.flying.fetch_sub(1, Ordering::AcqRel);
        self.made.lock().unwrap().push(call);
    }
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
        let began = self.calls.begin();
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
        let nanos = started.elapsed().as_nanos() as u64;
        #[cfg(test)]
        self.nanos
            .fetch_add(if self.warm { 0 } else { nanos }, Ordering::Relaxed);
        #[cfg(test)]
        self.calls.end(began, nanos, self.warm);
        let raw = raw?;
        #[cfg(test)]
        self.live.fetch_add(1, Ordering::Relaxed);
        Ok(Made { raw, by: *self })
    }

    /// The compiler of a probe's warming calls: each is made with no pipeline cache, so the
    /// device's cache holds nothing of it, and is counted apart from the frame's calls.
    #[cfg(all(test, feature = "corpus"))]
    pub fn warming(self) -> Self {
        Self {
            cache: vk::PipelineCache::null(),
            warm: true,
            ..self
        }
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
            #[cfg(test)]
            calls: &self.pipeline_calls,
            #[cfg(test)]
            warm: false,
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

    /// Each native pipeline call this device has made, in the order they returned.
    #[cfg(all(test, feature = "corpus"))]
    pub fn pipeline_calls(&self) -> Vec<Call> {
        self.pipeline_calls.made.lock().unwrap().clone()
    }

    /// Holds each native pipeline call that has begun until `count` are in flight, for at
    /// most `wait`.
    #[cfg(all(test, feature = "corpus"))]
    pub fn meet_pipeline_calls(&self, count: usize, wait: std::time::Duration) {
        self.pipeline_calls.meet.0.store(count, Ordering::Relaxed);
        let wait = wait.as_millis() as u64;
        self.pipeline_calls.meet.1.store(wait, Ordering::Relaxed);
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
