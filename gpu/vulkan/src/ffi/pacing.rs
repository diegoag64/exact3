//! Android's NDK window and per-thread choreographer (LLP 1187.001 B4).
use crate::pacing::worker::{self, Worker};
use crate::{
    Capabilities, Format, Size, SurfaceId, SurfacePlatform, UpdateRequest, UpdateSink,
    UpdateSource, VulkanFrameExecutor, monotonic_ns,
};
use ash::{khr, vk};
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    num::NonZeroU32,
    ptr::{self, NonNull},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[link(name = "android")]
unsafe extern "C" {
    fn ALooper_prepare(opts: c_int) -> *mut c_void;
    fn ALooper_pollOnce(
        timeout: c_int,
        fd: *mut c_int,
        events: *mut c_int,
        data: *mut *mut c_void,
    ) -> c_int;
    fn ALooper_wake(looper: *mut c_void);
    fn AChoreographer_getInstance() -> *mut c_void;
    fn ANativeWindow_acquire(window: *mut c_void);
    fn ANativeWindow_release(window: *mut c_void);
}

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

struct Library(NonNull<c_void>);

impl Library {
    fn open(name: &CStr) -> Result<Self, String> {
        // Bionic assigns different values to RTLD_NOW in its two ABIs.
        #[cfg(target_pointer_width = "32")]
        const RTLD_NOW: c_int = 0;
        #[cfg(target_pointer_width = "64")]
        const RTLD_NOW: c_int = 2;
        // SAFETY: The library name is terminated and the handle is kept until drop.
        NonNull::new(unsafe { dlopen(name.as_ptr(), RTLD_NOW) })
            .map(Self)
            .ok_or_else(|| {
                format!(
                    "{} did not open; fix: use the Android system library",
                    name.to_string_lossy()
                )
            })
    }

    fn symbol(&self, name: &CStr, api: u32) -> Result<NonNull<c_void>, String> {
        // SAFETY: The library is open and the symbol name is terminated.
        NonNull::new(unsafe { dlsym(self.0.as_ptr(), name.as_ptr()) }).ok_or_else(|| {
            format!(
                "Android does not export {}; fix: use Android API {api} or later",
                name.to_string_lossy()
            )
        })
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: This is the reference obtained by this Library's dlopen.
        unsafe { dlclose(self.0.as_ptr()) };
    }
}

/// One owned reference to the Android window, released after its Vulkan surface.
pub struct AndroidWindow(NonNull<c_void>);

// SAFETY: The wrapper transfers one owned NDK reference from the Activity to the frame
// thread (LLP 1187.001 B1). The wrapper is neither cloned nor shared across threads.
unsafe impl Send for AndroidWindow {}

const _: fn() = {
    fn assert_send<T: Send>() {}
    assert_send::<AndroidWindow>
};

impl AndroidWindow {
    /// Takes an existing owned NDK window reference.
    ///
    /// # Safety
    /// The pointer must be a live ANativeWindow with one reference transferred to this value.
    pub unsafe fn from_owned_raw(window: NonNull<c_void>) -> Self {
        Self(window)
    }

    pub(super) fn set_rate(&self, hz: NonZeroU32) -> Result<(), String> {
        let native_window = Library::open(c"libnativewindow.so")?;
        let symbol = native_window.symbol(c"ANativeWindow_setFrameRate", 30)?;
        type SetRate = unsafe extern "C" fn(*mut c_void, f32, i8) -> i32;
        // SAFETY: The symbol has SetRate's NDK signature. The retained window is live.
        let result = unsafe {
            let set: SetRate = std::mem::transmute(symbol);
            set(self.0.as_ptr(), hz.get() as f32, 0)
        };
        if result == 0 {
            Ok(())
        } else {
            Err(format!(
                "ANativeWindow_setFrameRate({hz}) returned {result}; fix: use a live Android window"
            ))
        }
    }
}

impl Drop for AndroidWindow {
    fn drop(&mut self) {
        // SAFETY: This releases the one reference transferred to the owner.
        unsafe { ANativeWindow_release(self.0.as_ptr()) };
    }
}

impl<M: crate::Mode> crate::GraphicsQueue<M> {
    /// Attaches an NDK window for presentation and pacing, retaining its own reference.
    pub fn attach_android_surface(
        &mut self,
        id: SurfaceId,
        size: Size,
        format: Format,
        window: &AndroidWindow,
    ) -> Result<(), String> {
        if self.cx.platform() != Some(SurfacePlatform::Android) {
            return Err(
                "VK_KHR_android_surface is disabled; fix: open for SurfacePlatform::Android".into(),
            );
        }
        // SAFETY: The borrowed window owns a live NDK reference. The acquired reference
        // keeps it alive until the fresh surface on this instance is destroyed.
        unsafe {
            ANativeWindow_acquire(window.0.as_ptr());
            let window = AndroidWindow(window.0);
            self.attach_native_surface(id, size, format, window, |entry, instance, window| {
                let wsi = khr::android_surface::Instance::new(entry, instance);
                let info = vk::AndroidSurfaceCreateInfoKHR::default().window(window.0.as_ptr());
                wsi.create_android_surface(&info, None)
            })
        }
    }
}

type Callback = unsafe extern "C" fn(*const c_void, *mut c_void);
type Post = unsafe extern "C" fn(*mut c_void, Callback, *mut c_void);
type Index = unsafe extern "C" fn(*const c_void) -> usize;
type Time = unsafe extern "C" fn(*const c_void, usize) -> i64;

struct Choreographer {
    _library: Library,
    post: Post,
    length: Index,
    preferred: Index,
    deadline: Time,
    target: Time,
}

impl Choreographer {
    fn load() -> Result<Self, String> {
        let library = Library::open(c"libandroid.so")?;
        let find = |name| library.symbol(name, 33);
        let post = find(c"AChoreographer_postVsyncCallback")?;
        let length = find(c"AChoreographerFrameCallbackData_getFrameTimelinesLength")?;
        let preferred = find(c"AChoreographerFrameCallbackData_getPreferredFrameTimelineIndex")?;
        let deadline = find(c"AChoreographerFrameCallbackData_getFrameTimelineDeadlineNanos")?;
        let target =
            find(c"AChoreographerFrameCallbackData_getFrameTimelineExpectedPresentationTimeNanos")?;
        // SAFETY: The names have the function signatures in the API 33 NDK.
        unsafe {
            Ok(Self {
                _library: library,
                post: std::mem::transmute::<NonNull<c_void>, Post>(post),
                length: std::mem::transmute::<NonNull<c_void>, Index>(length),
                preferred: std::mem::transmute::<NonNull<c_void>, Index>(preferred),
                deadline: std::mem::transmute::<NonNull<c_void>, Time>(deadline),
                target: std::mem::transmute::<NonNull<c_void>, Time>(target),
            })
        }
    }
}

struct Pending {
    api: Choreographer,
    sink: UpdateSink,
    request: Option<UpdateRequest>,
}

unsafe extern "C" fn vsync(data: *const c_void, context: *mut c_void) {
    // SAFETY: This callback runs inside pollOnce on the owning thread while Pending
    // is alive. The NDK's data is valid during this call and indices are checked.
    unsafe {
        let state = &mut *context.cast::<Pending>();
        let Some(request) = state.request.take() else {
            return;
        };
        if state.sink.requested() != Some(request) {
            return;
        }
        let at = monotonic_ns();
        let api = &state.api;
        state.sink.timeline(
            request,
            at,
            ((api.length)(data), (api.preferred)(data)),
            |index| (api.deadline)(data, index),
            |index| (api.target)(data, index),
        );
    }
}

#[derive(Default)]
struct Control {
    // The address is published only while the owning thread's looper is alive.
    looper: Mutex<Option<usize>>,
    stop: AtomicBool,
}

impl Control {
    fn wake(&self) {
        if let Some(looper) = *self.looper.lock().unwrap() {
            // SAFETY: The worker cannot unpublish and drop the looper under this guard.
            unsafe { ALooper_wake(looper as *mut c_void) };
        }
    }
}

impl worker::Control for Arc<Control> {
    fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.wake();
    }
}

fn run(control: Arc<Control>, sink: UpdateSink, ready: impl FnOnce(Result<(), String>) -> bool) {
    let open = || {
        let api = Choreographer::load()?;
        // SAFETY: Both calls use this dedicated thread's own looper. Neither pointer escapes
        // its lifetime, and the frame thread only uses the looper for the thread-safe wake.
        unsafe {
            let looper = ALooper_prepare(0);
            if looper.is_null() {
                return Err(
                    "ALooper_prepare failed; fix: restart the Android pacing thread".into(),
                );
            }
            let choreographer = AChoreographer_getInstance();
            if choreographer.is_null() {
                return Err(
                    "AChoreographer_getInstance failed; fix: restart the Android pacing thread"
                        .into(),
                );
            }
            Ok((api, looper, choreographer))
        }
    };
    let (api, looper, choreographer) = match open() {
        Ok(opened) => opened,
        Err(reason) => {
            ready(Err(reason));
            return;
        }
    };
    *control.looper.lock().unwrap() = Some(looper as usize);
    let mut state = Pending {
        api,
        sink,
        request: None,
    };
    if ready(Ok(())) {
        // The callback reaches the state through this pointer alone. Each borrow made
        // here from it ends before the looper can run the callback.
        let context: *mut Pending = &raw mut state;
        while !control.stop.load(Ordering::Acquire) {
            // SAFETY: Posting and polling happen on this looper's thread, and `state`
            // outlives the loop. A queued callback only runs inside pollOnce, while no
            // borrow derived from `context` is live.
            unsafe {
                let mut should_post = false;
                {
                    let pending = &mut *context;
                    pending
                        .sink
                        .post_callback(&mut pending.request, || should_post = true);
                }
                if should_post {
                    ((*context).api.post)(choreographer, vsync, context.cast());
                }
                let result =
                    ALooper_pollOnce(-1, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
                if !worker::poll_continues(result, &(*context).sink) {
                    break;
                }
            }
        }
    }
    *control.looper.lock().unwrap() = None;
}

/// The Android update source. It opens a looper only when updates are first enabled.
#[derive(Default)]
pub struct AndroidUpdateSource {
    worker: Option<Worker<Arc<Control>>>,
}

impl UpdateSource for AndroidUpdateSource {
    fn now(&self) -> u64 {
        monotonic_ns()
    }

    fn start(&mut self, sink: UpdateSink) -> Result<(), String> {
        if self.worker.is_some() {
            return Err(
                "Android pacing thread is already open; fix: close it before starting another"
                    .into(),
            );
        }
        let control = Arc::new(Control::default());
        let worker_control = control.clone();
        let (ready, opened) = mpsc::sync_channel(1);
        let frame = thread::current();
        let worker = thread::Builder::new()
            .name("Vulkan pacing".into())
            .spawn(move || {
                run(worker_control, sink, |result| {
                    let sent = ready.send(result).is_ok();
                    frame.unpark();
                    sent
                })
            })
            .map_err(|e| {
                format!("Android pacing thread did not start ({e}); fix: retry updates")
            })?;
        self.worker = Some(Worker::new(control, worker, opened));
        Ok(())
    }

    fn ready(&mut self) -> Result<bool, String> {
        self.worker
            .as_mut()
            .expect("starting pacing worker")
            .ready()
    }

    fn resume(&mut self) {
        if let Some(worker) = &self.worker {
            worker.control.wake();
        }
    }

    fn stop(&mut self) {
        if let Some(worker) = &mut self.worker {
            worker.stop();
        }
    }

    fn end(&mut self, until: Instant) -> Result<bool, String> {
        Worker::close(&mut self.worker, until)
    }

    fn park(&mut self, duration: Option<Duration>) {
        match duration {
            Some(duration) => thread::park_timeout(duration),
            None => thread::park(),
        }
    }
}

impl VulkanFrameExecutor<AndroidUpdateSource> {
    pub fn android(requested: Capabilities, validation: bool) -> Self {
        Self::with_source(
            AndroidUpdateSource::default(),
            requested,
            validation,
            Some(SurfacePlatform::Android),
        )
    }
}
