//! Layer methods observed by the main-thread lifecycle harness.
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, define_class, msg_send,
    rc::Retained,
    runtime::{Bool, ProtocolObject},
};
use objc2_core_foundation::CGSize;
use objc2_core_graphics::CGColorSpace;
use objc2_metal::{MTLDevice, MTLPixelFormat};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

#[derive(Default)]
pub struct Calls {
    pub layouts: Mutex<Vec<std::thread::ThreadId>>,
    pub messages: Mutex<Vec<(&'static str, std::thread::ThreadId)>>,
    pub releases: Mutex<Vec<bool>>,
    pub final_release: Mutex<Vec<std::thread::ThreadId>>,
    pub acquire: Option<(mpsc::Sender<()>, Mutex<mpsc::Receiver<()>>)>,
    pub refuse_size: AtomicBool,
}

define_class!(
    // SAFETY: These overrides forward the SDK signatures. Observations shared between threads use a mutex.
    #[unsafe(super = CAMetalLayer)]
    #[ivars = Arc<Calls>]
    pub struct ObservedLayer;

    impl ObservedLayer {
        #[unsafe(method(layoutSublayers))]
        fn layout(&self) {
            self.ivars().layouts.lock().unwrap().push(std::thread::current().id());
            // SAFETY: The superclass implements the same parameterless layout method.
            unsafe { msg_send![super(self), layoutSublayers] }
        }
        #[unsafe(method(setOpaque:))]
        fn opaque(&self, value: Bool) {
            self.record("setOpaque:");
            // SAFETY: The superclass accepts the same BOOL.
            unsafe { msg_send![super(self), setOpaque: value] }
        }
        #[unsafe(method(setContentsGravity:))]
        fn gravity(&self, value: &objc2_foundation::NSString) {
            self.record("setContentsGravity:");
            // SAFETY: The superclass accepts the same borrowed gravity string.
            unsafe { msg_send![super(self), setContentsGravity: value] }
        }
        #[unsafe(method(setMaximumDrawableCount:))]
        fn count(&self, value: usize) {
            self.record("setMaximumDrawableCount:");
            // SAFETY: The superclass accepts the same NSUInteger.
            unsafe { msg_send![super(self), setMaximumDrawableCount: value] }
        }
        #[unsafe(method(setColorspace:))]
        fn space(&self, value: Option<&CGColorSpace>) {
            self.record("setColorspace:");
            // SAFETY: The borrowed colour space or nil is valid throughout the superclass call.
            unsafe { msg_send![super(self), setColorspace: value] }
        }
        #[unsafe(method(setFramebufferOnly:))]
        fn framebuffer(&self, value: Bool) {
            self.record("setFramebufferOnly:");
            // SAFETY: The superclass accepts the same BOOL.
            unsafe { msg_send![super(self), setFramebufferOnly: value] }
        }
        #[unsafe(method(setPixelFormat:))]
        fn format(&self, value: MTLPixelFormat) {
            self.record("setPixelFormat:");
            // SAFETY: The superclass accepts the same pixel format.
            unsafe { msg_send![super(self), setPixelFormat: value] }
        }
        #[unsafe(method(setAllowsNextDrawableTimeout:))]
        fn timeout(&self, value: Bool) {
            self.record("setAllowsNextDrawableTimeout:");
            // SAFETY: The superclass accepts the same BOOL.
            unsafe { msg_send![super(self), setAllowsNextDrawableTimeout: value] }
        }
        #[unsafe(method(pixelFormat))]
        fn read_format(&self) -> MTLPixelFormat {
            self.record("pixelFormat");
            // SAFETY: The superclass returns the current Metal pixel format.
            unsafe { msg_send![super(self), pixelFormat] }
        }
        #[unsafe(method(colorspace))]
        fn read_space(&self) -> *mut CGColorSpace {
            self.record("colorspace");
            // SAFETY: The superclass returns the borrowed CGColorSpaceRef or null.
            unsafe { msg_send![super(self), colorspace] }
        }
        #[unsafe(method(framebufferOnly))]
        fn read_framebuffer(&self) -> Bool {
            self.record("framebufferOnly");
            // SAFETY: The superclass returns a BOOL.
            unsafe { msg_send![super(self), framebufferOnly] }
        }
        #[unsafe(method(allowsNextDrawableTimeout))]
        fn read_timeout(&self) -> Bool {
            self.record("allowsNextDrawableTimeout");
            // SAFETY: The superclass returns a BOOL.
            unsafe { msg_send![super(self), allowsNextDrawableTimeout] }
        }
        #[unsafe(method(maximumDrawableCount))]
        fn read_count(&self) -> usize {
            self.record("maximumDrawableCount");
            // SAFETY: The superclass returns an NSUInteger.
            unsafe { msg_send![super(self), maximumDrawableCount] }
        }
        #[unsafe(method_id(superlayer))]
        fn parent(&self) -> Option<Retained<objc2_quartz_core::CALayer>> {
            self.record("superlayer");
            // SAFETY: The superclass returns the parent layer or nil.
            unsafe { msg_send![super(self), superlayer] }
        }
        #[unsafe(method(isOpaque))]
        fn read_opaque(&self) -> Bool {
            self.record("isOpaque");
            // SAFETY: The superclass returns a BOOL.
            unsafe { msg_send![super(self), isOpaque] }
        }
        #[unsafe(method(removeFromSuperlayer))]
        fn remove_from_parent(&self) {
            self.record("removeFromSuperlayer");
            // SAFETY: The superclass implements the same parameterless removal.
            unsafe { msg_send![super(self), removeFromSuperlayer] }
        }
        #[unsafe(method_id(device))]
        fn read_device(&self) -> Option<Retained<ProtocolObject<dyn MTLDevice>>> {
            self.record("device");
            // SAFETY: The superclass returns its current device or nil.
            unsafe { msg_send![super(self), device] }
        }
        #[unsafe(method(drawableSize))]
        fn read_size(&self) -> CGSize {
            self.record("drawableSize");
            // SAFETY: The superclass returns the drawable extent as a CGSize.
            unsafe { msg_send![super(self), drawableSize] }
        }
        #[unsafe(method(setDevice:))]
        fn device_set(&self, value: Option<&ProtocolObject<dyn MTLDevice>>) {
            self.record("setDevice:");
            // SAFETY: The borrowed device or nil is valid throughout the superclass call.
            unsafe { msg_send![super(self), setDevice: value] }
        }
        #[unsafe(method(setDrawableSize:))]
        fn size(&self, value: CGSize) {
            self.record("setDrawableSize:");
            // SAFETY: The superclass takes the same CGSize by value.
            let _: () = unsafe { msg_send![super(self), setDrawableSize: value] };
            if self.ivars().refuse_size.swap(false, Ordering::Relaxed) {
                CAMetalLayer::new().setMaximumDrawableCount(1);
            }
        }
        #[unsafe(method_id(nextDrawable))]
        fn next(&self) -> Option<Retained<ProtocolObject<dyn CAMetalDrawable>>> {
            self.record("nextDrawable");
            if let Some((arrived, resume)) = &self.ivars().acquire {
                let _ = arrived.send(());
                let _ = resume.lock().unwrap().recv_timeout(Duration::from_secs(2));
                None
            } else {
                // SAFETY: The superclass returns the layer's drawable or nil.
                unsafe { msg_send![super(self), nextDrawable] }
            }
        }
        #[unsafe(method(release))]
        fn release(&self) {
            self.ivars().releases.lock().unwrap().push(MainThreadMarker::new().is_some());
            // SAFETY: This balances exactly the caller's retain and does not access self afterwards.
            unsafe { msg_send![super(self), release] }
        }
    }
);

impl Drop for ObservedLayer {
    fn drop(&mut self) {
        self.ivars()
            .final_release
            .lock()
            .unwrap()
            .push(std::thread::current().id());
    }
}

impl ObservedLayer {
    fn record(&self, selector: &'static str) {
        self.ivars()
            .messages
            .lock()
            .unwrap()
            .push((selector, std::thread::current().id()));
    }
    pub fn observing(calls: Arc<Calls>) -> Retained<Self> {
        let layer = Self::alloc().set_ivars(calls);
        // SAFETY: The superclass initializes the allocated layer with initialized Rust ivars.
        unsafe { msg_send![super(layer), init] }
    }
}

/// The headless view supplies the same borrowed handle as a window host.
pub fn view_handle(view: &objc2_app_kit::NSView) -> raw_window_handle::WindowHandle<'_> {
    let handle = raw_window_handle::AppKitWindowHandle::new(std::ptr::NonNull::from(view).cast());
    // SAFETY: The NSView stays live and on main for the lifetime of this borrowed handle.
    unsafe { raw_window_handle::WindowHandle::borrow_raw(handle.into()) }
}
