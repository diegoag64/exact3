//! Primary stereo projection from independent eyes or a shared array swapchain.
use super::{controls, vk, xr, Headset, StereoMode, VulkanDevice};
use super::{layers::Pool, Layers};
use ash::vk::Handle;
use exact_game_xr::XrInput;
use exact_gpu_device::{Device, Format, Frame, Reply, ReplyBody, Size, SubmissionId};

#[allow(unsafe_code)]
pub(super) mod foveation;

struct Image {
    color: vk::Image,
    density: Option<(vk::Image, Size)>,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const STEREO: xr::ViewConfigurationType = xr::ViewConfigurationType::PRIMARY_STEREO;
const OPAQUE: xr::EnvironmentBlendMode = xr::EnvironmentBlendMode::OPAQUE;

/// One simulation update supplies two render frames, in left/right order.
/// Both frames share a resource table. Replies refer to earlier submissions.
pub struct StereoFrame {
    pub time: xr::Time,
    /// Runtime prediction for this frame. It may span several display refreshes.
    pub period: xr::Duration,
    /// Last runtime report, independent of the requested rate and app cadence.
    pub display_hz: Option<f32>,
    /// Poses share the views' reference space and predicted time. Unfocused
    /// sessions report no active hands, even during a short tracking hold.
    pub input: XrInput,
    pub focused: bool,
    /// Includes focus transitions that occurred between rendered frames.
    pub focus_epoch: u64,
    pub views: [xr::View; 2],
    pub sizes: [Size; 2],
    /// Multiview shares a single submission id across both eyes.
    pub submissions: [SubmissionId; 2],
    pub replies: Vec<Reply>,
}

pub enum StereoDraw {
    TwoPass([Frame; 2]),
    Multiview(Frame),
}

impl StereoMode {
    fn locations(self) -> [(usize, u32); 2] {
        match self {
            Self::TwoPass => [(0, 0), (1, 0)],
            Self::Multiview => [(0, 0), (0, 1)],
        }
    }
}

struct Eye {
    direct: bool,
    layers: u32,
    chain: xr::Swapchain<xr::Vulkan>,
    images: Vec<Image>,
    size: Size,
    format: vk::Format,
}

fn color(formats: &[vk::Format]) -> Result<vk::Format> {
    formats
        .iter()
        .copied()
        .find(|f| matches!(*f, vk::Format::R8G8B8A8_SRGB | vk::Format::B8G8R8A8_SRGB))
        .ok_or_else(|| "OpenXR requires an RGBA8 or BGRA8 sRGB swapchain for this renderer".into())
}

fn check_output(direct: bool) -> Result<()> {
    if direct && !cfg!(feature = "optimized") {
        return Err("direct rendering requires the optimized Vulkan host".into());
    }
    Ok(())
}

fn scene_format(format: vk::Format) -> Result<Format> {
    match format {
        vk::Format::R8G8B8A8_SRGB => Ok(Format::Rgba8UnormSrgb),
        vk::Format::B8G8R8A8_SRGB => Ok(Format::Bgra8UnormSrgb),
        _ => Err("direct rendering requires an sRGB attachment".into()),
    }
}

fn prepared(replies: Vec<Reply>) -> Result<()> {
    let mut committed = false;
    for reply in replies {
        match reply.body {
            ReplyBody::Committed => committed = true,
            ReplyBody::PipelineReady { .. } => {}
            other => return Err(format!("Vulkan preparation failed: {other:?}").into()),
        }
    }
    if !committed {
        return Err("Vulkan preparation did not commit".into());
    }
    Ok(())
}

impl Eye {
    fn new(
        host: &Headset,
        view: &xr::ViewConfigurationView,
        format: vk::Format,
        direct: bool,
    ) -> Result<Self> {
        let width = view.recommended_image_rect_width;
        let height = view.recommended_image_rect_height;
        let layers = if host.mode == StereoMode::Multiview {
            2
        } else {
            1
        };
        if host.projection != super::ProjectionOptions::default() {
            if !direct || layers != 2 {
                return Err("projection options require direct multiview rendering".into());
            }
            let size = Size { width, height };
            let (chain, images) = foveation::create(&host.session, format, size, host.projection)?;
            return Ok(Self {
                direct,
                layers,
                chain,
                images,
                size,
                format,
            });
        }
        let chain = host.session.create_swapchain(&xr::SwapchainCreateInfo {
            create_flags: xr::SwapchainCreateFlags::EMPTY,
            usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT,
            format: format.as_raw() as _,
            sample_count: 1,
            width,
            height,
            face_count: 1,
            array_size: layers,
            mip_count: 1,
        })?;
        let images = chain
            .enumerate_images()?
            .into_iter()
            .map(|raw| Image {
                color: vk::Image::from_raw(raw),
                density: None,
            })
            .collect();
        Ok(Self {
            direct,
            layers,
            chain,
            images,
            size: Size { width, height },
            format,
        })
    }

    #[allow(unsafe_code)]
    fn draw(
        &mut self,
        device: &mut VulkanDevice,
        id: SubmissionId,
        frame: &Frame,
        timing: Option<u32>,
        crops: &[super::layers::ImageCrop],
    ) -> Result<()> {
        let index = self.chain.acquire_image()? as usize;
        self.chain.wait_image(xr::Duration::INFINITE)?;
        let submitted = self
            .images
            .get(index)
            .ok_or_else(|| "invalid OpenXR image index".to_string())
            .and_then(|target| {
                let image = target.color;
                // SAFETY: The runtime has handed this exact image to our queue.
                // Its chain stays live through the final GPU drain. Release
                // synchronizes subsequent runtime use on that same queue.
                #[cfg(not(feature = "optimized"))]
                unsafe {
                    debug_assert!(!self.direct && self.layers == 1 && target.density.is_none());
                    debug_assert!(crops.is_empty() && timing.is_none());
                    device.submit_to_image(id, frame, image, self.format, self.size)
                }
                #[cfg(feature = "optimized")]
                unsafe {
                    if !crops.is_empty() {
                        return device.submit_direct_with_crops(
                            id,
                            frame,
                            (image, self.format, self.size, self.layers),
                            target.density,
                            crops,
                        );
                    }
                    if let Some(map) = target.density {
                        return device.submit_with_density(
                            id,
                            frame,
                            image,
                            self.format,
                            self.size,
                            map,
                        );
                    }
                    if self.direct {
                        return device.submit_direct(
                            id,
                            frame,
                            image,
                            self.format,
                            self.size,
                            self.layers,
                        );
                    }
                    let submit = if self.layers == 2 {
                        VulkanDevice::submit_to_stereo_image
                    } else {
                        VulkanDevice::submit_to_image_with_timing
                    };
                    submit(device, id, frame, image, self.format, self.size, timing)
                }
            });
        let released = self.chain.release_image();
        submitted?;
        released?;
        Ok(())
    }

    fn projection(
        &self,
        view: xr::View,
        layer: u32,
    ) -> xr::CompositionLayerProjectionView<'_, xr::Vulkan> {
        let rect = xr::Rect2Di {
            offset: xr::Offset2Di { x: 0, y: 0 },
            extent: xr::Extent2Di {
                width: self.size.width as _,
                height: self.size.height as _,
            },
        };
        xr::CompositionLayerProjectionView::new()
            .pose(view.pose)
            .fov(view.fov)
            .sub_image(
                xr::SwapchainSubImage::new()
                    .swapchain(&self.chain)
                    .image_array_index(layer)
                    .image_rect(rect),
            )
    }
}

struct Active {
    pool: Pool,
    eyes: Vec<Eye>,
    space: xr::Space,
    host: Headset,
}

// Last in Headset so session handles go away before closing the device.
// Cover early returns before Guard exists, including session creation.
pub(super) struct Gpu {
    pub(super) device: Option<VulkanDevice>,
    pub(super) lifecycle: Lifecycle,
}

impl Gpu {
    pub(super) fn device(&mut self) -> &mut VulkanDevice {
        self.device.as_mut().expect("open headset")
    }

    fn drain(&mut self) -> Result<()> {
        self.lifecycle
            .complete(|| self.device.as_mut().unwrap().drain_images())
    }

    fn close(&mut self) -> Result<Vec<String>> {
        let Some(device) = self.device.take() else {
            return Ok(Vec::new());
        };
        if self.lifecycle.failed {
            // Startup failed before acquiring any runtime images. Retain the
            // device and its pending uploads without another driver call.
            std::mem::forget(device);
            return Ok(Vec::new());
        }
        self.lifecycle
            .complete(|| device.close_with_validation_messages())
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if let Err(e) = self.close() {
            super::log(true, &e.to_string());
        }
    }
}

// Never retry an uncertain completion, even from Guard::drop.
pub(super) struct Lifecycle {
    pub(super) failed: bool,
    #[cfg(target_os = "android")]
    pub(super) activity: Option<super::android::Activity>,
}

impl Lifecycle {
    fn ensure_live(&self) -> Result<()> {
        if self.failed {
            return Err("Vulkan session quarantined until process exit".into());
        }
        Ok(())
    }

    fn complete<T>(&mut self, wait: impl FnOnce() -> std::result::Result<T, String>) -> Result<T> {
        self.ensure_live()?;
        Ok(wait().inspect_err(|_| {
            self.failed = true;
            #[cfg(target_os = "android")]
            if let Some(activity) = self.activity.take() {
                activity.quarantine();
                // The abandoned device can still reference the loader.
                std::mem::forget(activity);
            }
        })?)
    }
}

// Drain on ordinary return, callback error and unwinding. If completion is
// unknowable, quarantine the entire generation rather than freeing live images.
struct Guard(Option<Active>);
impl Guard {
    fn finish(&mut self) -> Result<()> {
        if let Some(mut active) = self.0.take() {
            if let Err(e) = active.host.gpu.drain() {
                std::mem::forget(active);
                return Err(format!("Vulkan teardown failed ({e}). The session remains allocated until process exit.").into());
            }
            // A generation can be abandoned at close even after a clean
            // drain, e.g. if a pipeline compiler is still inside the driver.
            let Active {
                pool,
                eyes,
                space,
                host,
            } = active;
            drop((pool, eyes, space));
            let Headset {
                session,
                waiter,
                stream,
                mut gpu,
                validation,
                ..
            } = host;
            drop((session, waiter, stream));
            let messages = gpu.close()?;
            if validation {
                check_messages(messages)?;
            }
        }
        Ok(())
    }
}

fn check_messages(messages: Vec<String>) -> Result<()> {
    let mut errors = 0;
    for message in messages {
        let fatal = !message.starts_with("WARNING:");
        if fatal {
            errors += 1;
        }
        super::log(fatal, &format!("Vulkan validation: {message}"));
    }
    if errors != 0 {
        return Err(format!("{errors} Vulkan validation errors").into());
    }
    Ok(())
}

#[test]
fn seeded_validation_error_is_fatal() {
    assert!(check_messages(vec!["WARNING: performance".into()]).is_ok());
    assert!(check_messages(vec!["ERROR: invalid resource".into()]).is_err());
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

impl Headset {
    /// Own the render loop until the runtime exits or the callback returns
    /// None. Called once per renderable stereo pair in the session reference space. Each
    /// returned frame must present exactly one SharedTexture.
    pub fn run_stereo(
        self,
        mut render: impl FnMut(StereoFrame) -> Result<Option<[Frame; 2]>>,
    ) -> Result<()> {
        if self.mode != StereoMode::TwoPass {
            return Err("use run_views for a multiview session".into());
        }
        self.run_views(|pair| Ok(render(pair)?.map(StereoDraw::TwoPass)))
    }

    /// Return exactly one layered frame for multiview or two ordinary frames
    /// for a two-pass headset. A mismatched callback never acquires an image.
    pub fn run_views(
        self,
        mut render: impl FnMut(StereoFrame) -> Result<Option<StereoDraw>>,
    ) -> Result<()> {
        self.start(false, false, |_| {}, |pair, _, _, _| render(pair))
    }

    /// Upload persistent assets and build pipelines before the first frame.
    /// Use the direct color format, without declaring a swapchain attachment.
    /// This waits for the queue and consumes setup replies before the session
    /// loop. Only resource creation and upload commands belong in this batch.
    pub fn prepare_direct(&mut self, build: impl FnOnce(Format) -> Frame) -> Result<()> {
        self.gpu.lifecycle.ensure_live()?;
        check_output(true)?;
        let frame = build(scene_format(color(&self.formats()?)?)?);
        self.gpu.device().submit(SubmissionId(u64::MAX), &frame);
        self.gpu.drain()?;
        prepared(self.gpu.device().poll())?;
        #[cfg(all(target_os = "android", feature = "optimized"))]
        if let Some(activity) = &self.gpu.lifecycle.activity {
            activity.save_cache(self.gpu.device.as_ref().unwrap());
        }
        Ok(())
    }

    /// Draw into the acquired swapchain image. Use the supplied color format
    /// for both the pipeline and a fresh, attachment-only texture declaration.
    /// Clear one color pass. Store directly, or resolve a multisample
    /// color source into that view and discard the source. Omit Present.
    pub fn run_direct(
        self,
        render: impl FnMut(StereoFrame, Format) -> Result<Option<StereoDraw>>,
    ) -> Result<()> {
        let mut render = render;
        self.run_direct_with_haptics(|pair, format, _| render(pair, format))
    }

    /// The pulse callback accepts the same controller requests as the GL host.
    /// It is valid for this frame and ignores requests while out of focus.
    pub fn run_direct_with_haptics(
        self,
        render: impl FnMut(StereoFrame, Format, &mut dyn FnMut(&str)) -> Result<Option<StereoDraw>>,
    ) -> Result<()> {
        if self.presentation_pass.is_some() {
            return Err("direct rendering has no presentation draw to time".into());
        }
        let mut render = render;
        self.start(
            true,
            false,
            |_| {},
            |pair, format, vibrate, _| render(pair, format, vibrate),
        )
    }

    /// Direct multiview with optional mono quads. The compositor receives
    /// underlays, the premultiplied projection, then overlays in input order.
    pub fn run_direct_with_layers(
        self,
        render: impl FnMut(
            StereoFrame,
            Format,
            &mut dyn FnMut(&str),
            &mut Layers<'_>,
        ) -> Result<Option<StereoDraw>>,
    ) -> Result<()> {
        self.run_direct_with_focus(|_| {}, render)
    }

    /// Notify the application even if a transition occurs between rendered
    /// frames. Starts unfocused and revokes focus on return or unwind.
    pub fn run_direct_with_focus(
        self,
        focus: impl FnMut(bool),
        render: impl FnMut(
            StereoFrame,
            Format,
            &mut dyn FnMut(&str),
            &mut Layers<'_>,
        ) -> Result<Option<StereoDraw>>,
    ) -> Result<()> {
        if self.mode != StereoMode::Multiview || self.presentation_pass.is_some() {
            return Err("layers require direct multiview".into());
        }
        self.start(true, true, focus, render)
    }

    fn start(
        self,
        direct: bool,
        layers: bool,
        focus: impl FnMut(bool),
        mut render: impl FnMut(
            StereoFrame,
            Format,
            &mut dyn FnMut(&str),
            &mut Layers<'_>,
        ) -> Result<Option<StereoDraw>>,
    ) -> Result<()> {
        self.gpu.lifecycle.ensure_live()?;
        check_output(direct)?;
        let instance = self.session.instance();
        if !instance
            .enumerate_environment_blend_modes(self.system, STEREO)?
            .contains(&OPAQUE)
        {
            return Err("opaque stereo projection unavailable".into());
        }
        let config = instance.enumerate_view_configuration_views(self.system, STEREO)?;
        let [left, right] = config.as_slice() else {
            return Err("expected two OpenXR views".into());
        };
        let formats = self.formats()?;
        let format = color(&formats)?;
        let pool = if layers && formats.contains(&vk::Format::R8G8B8A8_SRGB) {
            Pool::new(
                instance
                    .system_properties(self.system)?
                    .graphics_properties
                    .max_layer_count,
            )
        } else {
            Pool::default()
        };
        let color_format = scene_format(format)?;
        let mut eyes = vec![Eye::new(&self, left, format, direct)?];
        if self.mode == StereoMode::TwoPass {
            eyes.push(Eye::new(&self, right, format, direct)?);
        } else if left.recommended_image_rect_width != right.recommended_image_rect_width
            || left.recommended_image_rect_height != right.recommended_image_rect_height
        {
            return Err("multiview requires equal recommended eye sizes".into());
        }
        let (reference, space) = if self.floor {
            controls::floor_space(&self.session)?
        } else {
            let local = xr::ReferenceSpaceType::LOCAL;
            (
                local,
                self.session
                    .create_reference_space(local, xr::Posef::IDENTITY)?,
            )
        };
        super::log(false, &format!("reference {reference:?}"));
        let validation = self.validation;
        if validation {
            super::log(false, "Vulkan live validation enabled");
        }
        let foveated = self.projection.fixed_medium;
        let mut guard = Guard(Some(Active {
            pool,
            eyes,
            space,
            host: self,
        }));
        let result =
            guard
                .0
                .as_mut()
                .unwrap()
                .run(reference, focus, &mut |pair, vibrate, layers| {
                    render(pair, color_format, vibrate, layers)
                });
        if let Err(close) = guard.finish() {
            return match result {
                Err(run) => Err(format!("{run}. Teardown failed: {close}").into()),
                Ok(()) => Err(close),
            };
        }
        if validation && result.is_ok() {
            super::log(false, "Vulkan live validation complete");
        }
        if foveated && result.is_ok() {
            super::log(false, "Vulkan fixed foveation medium complete");
        }
        result
    }
}

// A failed eye still owes the runtime one end call with no projection.
fn finish_frame<T>(
    rendered: Result<Option<T>>,
    end: impl FnOnce(Option<T>) -> Result<()>,
) -> Result<()> {
    match rendered {
        Ok(views) => end(views),
        Err(error) => {
            if let Err(close) = end(None) {
                return Err(format!("{error}; closing OpenXR frame also failed: {close}").into());
            }
            Err(error)
        }
    }
}

// Time the work between xrBeginFrame and xrEndFrame. Exclude waiting for
// the compositor and count only successfully submitted projections.
#[derive(Default)]
struct FrameTimings {
    epoch: u64,
    period: i64,
    frames: u32,
    over: u32,
    worst: u128,
}

impl FrameTimings {
    fn record(&mut self, elapsed: std::time::Duration, period: i64, epoch: u64) {
        // The runtime jitters the interval by nanoseconds at a steady rate.
        // Group by nominal Hz, but charge each frame its own predicted budget.
        let hz = |ns: i64| (1_000_000_000.0 / ns.max(1) as f64).round() as u64;
        if self.epoch != epoch || hz(self.period) != hz(period) {
            self.flush();
            self.epoch = epoch;
            self.period = period;
        }
        self.frames += 1;
        self.over += u32::from(elapsed.as_nanos() > period.max(1) as u128);
        self.worst = self.worst.max(elapsed.as_micros());
        if self.frames == 180 {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.frames == 0 {
            return;
        }
        super::log(
            false,
            &format!(
                "Vulkan projection frames={} period_ns={} cpu_over={} host_max_us={} focused={}",
                self.frames,
                self.period,
                self.over,
                self.worst,
                self.epoch % 2 == 1,
            ),
        );
        self.frames = 0;
        self.over = 0;
        self.worst = 0;
    }
}

impl Drop for FrameTimings {
    fn drop(&mut self) {
        self.flush();
    }
}

// OpenXR can report loss and regain before it offers another renderable frame.
struct Focus<F: FnMut(bool)> {
    current: bool,
    epoch: u64,
    notify: F,
}

impl<F: FnMut(bool)> Focus<F> {
    fn new(mut notify: F) -> Self {
        notify(false);
        Self {
            current: false,
            epoch: 0,
            notify,
        }
    }

    fn set(&mut self, value: bool) {
        if self.current != value {
            self.epoch += 1;
            self.current = value;
            (self.notify)(value);
        }
    }
}

impl<F: FnMut(bool)> Drop for Focus<F> {
    fn drop(&mut self) {
        self.set(false);
    }
}

fn visible_input(mut input: XrInput, focused: bool) -> XrInput {
    if !focused {
        input.hands = Default::default();
    }
    input
}

impl Active {
    fn run(
        &mut self,
        reference: xr::ReferenceSpaceType,
        notify: impl FnMut(bool),
        render: &mut impl FnMut(
            StereoFrame,
            &mut dyn FnMut(&str),
            &mut Layers<'_>,
        ) -> Result<Option<StereoDraw>>,
    ) -> Result<()> {
        let mode = self.host.mode;
        let validation = self.host.validation;
        let locations = mode.locations();
        let Headset {
            #[cfg(all(windows, feature = "optimized"))]
            wait_for_runtime,
            session,
            waiter,
            stream,
            gpu,
            preferred_hz,
            presentation_pass,
            ..
        } = &mut self.host;
        let instance = session.instance();
        let plus = instance
            .exts()
            .meta_touch_controller_plus
            .as_ref()
            .map(|_| "/interaction_profiles/meta/touch_controller_plus");
        let (mut actions, haptic) = controls::Controls::new(instance, session, plus)?;
        let mut recenters = Vec::new();
        let mut focus = Focus::new(notify);
        let mut events = xr::EventDataBuffer::new();
        let mut running = false;
        let mut display_hz = None;
        let mut exiting = false;
        #[cfg(target_os = "android")]
        let mut exit_requested = None;
        let mut serial = 0;
        let mut first = true;
        let mut timing = FrameTimings::default();
        loop {
            while let Some(event) = session.instance().poll_event(&mut events)? {
                match event {
                    xr::Event::ReferenceSpaceChangePending(e)
                        if e.session() == session.as_raw()
                            && e.reference_space_type() == reference =>
                    {
                        recenters.push(e.change_time())
                    }
                    xr::Event::InteractionProfileChanged(e) if e.session() == session.as_raw() => {
                        actions.profile_changed(instance, session)
                    }
                    xr::Event::DisplayRefreshRateChangedFB(e) => {
                        display_hz = super::refresh::valid(e.to_display_refresh_rate());
                    }
                    xr::Event::InstanceLossPending(_) => {
                        return Err("OpenXR instance loss pending".into());
                    }
                    xr::Event::SessionStateChanged(e) if e.session() == session.as_raw() => {
                        timing.flush();
                        super::log(false, &format!("session {:?}", e.state()));
                        let focused = !exiting && e.state() == xr::SessionState::FOCUSED;
                        if focus.current && !focused {
                            actions.unfocused();
                        }
                        focus.set(focused);
                        match e.state() {
                            xr::SessionState::READY => {
                                session.begin(STEREO)?;
                                super::refresh::request(session, *preferred_hz);
                                display_hz = super::refresh::current(session);
                                running = true;
                            }
                            xr::SessionState::FOCUSED => {
                                display_hz = super::refresh::current(session);
                            }
                            xr::SessionState::STOPPING => {
                                session.end()?;
                                running = false;
                                if exiting {
                                    return Ok(());
                                }
                            }
                            xr::SessionState::EXITING => return Ok(()),
                            xr::SessionState::LOSS_PENDING => {
                                return Err("OpenXR session loss pending".into());
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            // A destroyed Activity can no longer supply renderable views.
            // Observe it here even before READY or during a system menu.
            #[cfg(target_os = "android")]
            if !exiting && gpu.lifecycle.activity.as_ref().is_some_and(|a| a.stopped()) {
                if !running {
                    return Ok(());
                }
                focus.set(false);
                session.request_exit()?;
                exit_requested = Some(std::time::Instant::now());
                exiting = true;
            }
            #[cfg(target_os = "android")]
            if exit_requested
                .is_some_and(|start| start.elapsed() >= std::time::Duration::from_secs(3))
            {
                return Err("OpenXR did not stop after exit was requested".into());
            }
            let focused = focus.current;
            if !running {
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            }
            if validation {
                check_messages(gpu.device().take_validation_messages())?;
            }
            self.pool.reclaim(|| gpu.drain())?;
            let device = gpu.device();
            let state = waiter.wait()?;
            let time = state.predicted_display_time;
            // VirtualDesktopXR reuses its own queue buffers at xrBeginFrame
            // while startup frames can still be empty. Once we have submitted
            // an image, leave queue overlap to the normal frame protocol.
            #[cfg(all(windows, feature = "optimized"))]
            if *wait_for_runtime && serial == 0 {
                device.wait_runtime_queue()?;
            }
            stream.begin()?;
            let started = std::time::Instant::now();
            let rendered = (|| -> Result<Option<[xr::View; 2]>> {
                if !state.should_render || exiting {
                    return Ok(None);
                }
                controls::apply_recenters(&mut recenters, time, || actions.recentered());
                let input =
                    visible_input(actions.frame(session, &self.space, time, focused), focused);
                let (flags, views) = session.locate_views(STEREO, time, &self.space)?;
                if !flags.contains(
                    xr::ViewStateFlags::POSITION_VALID | xr::ViewStateFlags::ORIENTATION_VALID,
                ) {
                    return Ok(None);
                }
                let [left, right] = views.as_slice() else {
                    return Err("missing stereo view".into());
                };
                if !controls::valid_pose(left.pose) || !controls::valid_pose(right.pose) {
                    return Ok(None);
                }
                let views = [*left, *right];
                let submissions =
                    locations.map(|(index, _)| SubmissionId(serial + 1 + index as u64));
                let input = StereoFrame {
                    input,
                    focused,
                    focus_epoch: focus.epoch,
                    time,
                    period: state.predicted_display_period,
                    display_hz,
                    views,
                    sizes: locations.map(|(index, _)| self.eyes[index].size),
                    submissions,
                    replies: device.poll(),
                };
                let Some(frames) = render(
                    input,
                    &mut |request| {
                        if focused {
                            actions.vibrate(&haptic, session, request);
                        }
                    },
                    &mut self.pool.begin(session),
                )?
                else {
                    focus.set(false);
                    session.request_exit()?;
                    #[cfg(target_os = "android")]
                    {
                        exit_requested = Some(std::time::Instant::now());
                    }
                    exiting = true;
                    return Ok(None);
                };
                let frames: &[Frame] = match (&frames, mode) {
                    (StereoDraw::TwoPass(pair), StereoMode::TwoPass) => pair,
                    (StereoDraw::Multiview(frame), StereoMode::Multiview) => {
                        std::slice::from_ref(frame)
                    }
                    _ => return Err("draw does not match the session stereo mode".into()),
                };
                self.pool.draw(|crops| {
                    for ((eye, id), frame) in self.eyes.iter_mut().zip(submissions).zip(frames) {
                        eye.draw(device, id, frame, *presentation_pass, crops)?;
                    }
                    Ok(())
                })?;
                serial += frames.len() as u64;
                Ok(Some(views))
            })();
            finish_frame(rendered, |views| {
                if let Some(views) = views {
                    let projection = std::array::from_fn::<_, 2, _>(|i| {
                        let (index, layer) = locations[i];
                        self.eyes[index].projection(views[i], layer)
                    });
                    let quads = self.pool.quads(&self.space);
                    let layer = xr::CompositionLayerProjection::new()
                        .space(&self.space)
                        .views(&projection)
                        .layer_flags(if quads.iter().any(|q| q.0) {
                            xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA
                        } else {
                            xr::CompositionLayerFlags::EMPTY
                        });
                    let host = started.elapsed();
                    let submitted = if quads.is_empty() {
                        stream.end(time, OPAQUE, &[&layer])
                    } else {
                        let mut layers: Vec<&xr::CompositionLayerBase<'_, xr::Vulkan>> =
                            Vec::with_capacity(quads.len() + 1);
                        for (under, quad) in &quads {
                            if *under {
                                layers.push(quad);
                            }
                        }
                        layers.push(&layer);
                        for (under, quad) in &quads {
                            if !under {
                                layers.push(quad);
                            }
                        }
                        stream.end(time, OPAQUE, &layers)
                    };
                    match submitted {
                        Err(
                            e @ (xr::sys::Result::ERROR_LAYER_INVALID
                            | xr::sys::Result::ERROR_LAYER_LIMIT_EXCEEDED
                            | xr::sys::Result::ERROR_POSE_INVALID
                            | xr::sys::Result::ERROR_VALIDATION_FAILURE),
                        ) if !quads.is_empty() => {
                            self.pool.disable(e);
                            return Ok(());
                        }
                        result => result?,
                    }
                    self.pool.submitted();
                    timing.record(host, state.predicted_display_period.as_nanos(), focus.epoch);
                    if first {
                        first = false;
                        if self.eyes[0].direct {
                            super::log(
                                false,
                                &format!(
                                    "Vulkan direct projection submitted {:?}",
                                    self.eyes[0].format
                                ),
                            );
                        }
                        super::log(false, &format!("Vulkan stereo mode {mode:?}"));
                        super::log(false, "Vulkan stereo projection submitted");
                    }
                } else {
                    stream.end(time, OPAQUE, &[])?;
                }
                Ok(())
            })?;
        }
    }
}

#[cfg(test)]
#[test]
fn requires_srgb_and_preserves_runtime_preference() {
    use vk::Format as F;
    assert!(color(&[F::R8G8B8A8_UNORM]).is_err());
    assert_eq!(
        color(&[F::R8G8B8A8_UNORM, F::B8G8R8A8_SRGB, F::R8G8B8A8_SRGB]).unwrap(),
        F::B8G8R8A8_SRGB
    );
}

#[cfg(test)]
#[test]
fn failed_eye_and_skipped_frame_end_without_a_layer() {
    let mut layers = Vec::new();
    for result in [Ok(None), Ok(Some([0, 1])), Err("right eye failed".into())] {
        let failed = result.is_err();
        let finished = finish_frame(result, |pair| {
            layers.push(pair);
            Ok(())
        });
        assert_eq!(finished.is_err(), failed);
    }
    assert_eq!(layers, [None, Some([0, 1]), None]);
}

impl StereoFrame {
    /// Use the same predicted poses and asymmetric fields of view that the
    /// compositor receives. Coordinates are in metres in the session reference space.
    pub fn cameras(&self, near: f32) -> Result<[exact_game_render_core::ViewMath; 2]> {
        Ok([
            camera(self.views[0], self.sizes[0], near)?,
            camera(self.views[1], self.sizes[1], near)?,
        ])
    }
}

fn camera(view: xr::View, size: Size, near: f32) -> Result<exact_game_render_core::ViewMath> {
    use exact_game_core::math::{tan, Pose, Quat, Vec3};
    let p = view.pose.position;
    let q = view.pose.orientation;
    let pose = Pose {
        translation: Vec3::new(p.x, p.y, p.z),
        rotation: Quat::from_xyzw(q.x, q.y, q.z, q.w),
        ..Pose::IDENTITY
    };
    let f = view.fov;
    let angles = [f.angle_left, f.angle_right, f.angle_down, f.angle_up];
    if angles
        .iter()
        .any(|a| a.abs() >= std::f32::consts::FRAC_PI_2)
    {
        return Err("invalid OpenXR field of view".into());
    }
    exact_game_render_core::ViewMath::frustum(
        pose,
        angles.map(tan),
        near,
        [size.width, size.height],
    )
    .ok_or_else(|| "invalid OpenXR eye pose, frustum or target".into())
}

#[cfg(test)]
mod tests;
