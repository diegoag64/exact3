use super::{controls, log};
pub use exact_game_host::{AudioPull, Refusal};
use exact_game_xr::XrInput;
pub use glow;
use glow::HasContext;
pub use openxr as xr;
#[cfg(windows)]
pub(crate) use xr::OpenGL as Api;
#[cfg(target_os = "android")]
pub(crate) use xr::OpenGlEs as Api;
use xr::SessionState as State;

pub(crate) fn application() -> xr::ApplicationInfo<'static> {
    xr::ApplicationInfo {
        application_name: "Exact Game",
        application_version: 1,
        engine_name: "Exact",
        engine_version: 3,
        api_version: xr::Version::new(1, 0, 34),
    }
}
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub trait Game: Sized {
    fn new(gl: &glow::Context) -> Result<Self>;
    fn focused(&mut self, _active: bool) {}
    /// Ask the host to end the session after presenting the current frame.
    fn should_exit(&self) -> bool {
        false
    }
    /// Called once before drawing either view. Time is predicted display time in nanoseconds.
    fn update(
        &mut self,
        gl: &glow::Context,
        time: i64,
        input: XrInput,
        vibrate: &mut dyn FnMut(&str),
    ) -> Result<()>;
    /// Optional compositor quads, in back-to-front order within each group.
    fn page_layers(&self) -> &[crate::pages::PageLayer] {
        &[]
    }
    /// Called before drawing. Omit the scene copies and cut openings for
    /// underlays only when active. Leave page_layers unchanged until next update.
    fn compose_pages(&mut self, _active: bool) {}
    /// Opt in only when the current shader can select a camera per view.
    fn multiview(&self) -> bool {
        false
    }
    fn draw_stereo(&self, _gl: &glow::Context, _eyes: &[xr::View; 2]) -> Result<()> {
        Err("multiview not implemented".into())
    }
    /// The host has bound a colour and depth target and set its viewport.
    fn draw(&self, gl: &glow::Context, eye: &xr::View) -> Result<()>;
}

struct Target {
    chain: xr::Swapchain<Api>,
    images: Vec<u32>,
    rect: xr::Rect2Di,
    surface: Surface,
}
enum Surface {
    Single(glow::Framebuffer, glow::Renderbuffer),
    #[cfg(target_os = "android")]
    Stereo(crate::multiview::Surface),
}
impl Target {
    fn new(
        gl: &glow::Context,
        session: &xr::Session<Api>,
        v: xr::ViewConfigurationView,
        format: u32,
    ) -> Result<Self> {
        let width = v.recommended_image_rect_width;
        let height = v.recommended_image_rect_height;
        let chain = session.create_swapchain(&xr::SwapchainCreateInfo {
            create_flags: xr::SwapchainCreateFlags::EMPTY,
            usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT,
            format,
            sample_count: 1,
            width,
            height,
            face_count: 1,
            array_size: 1,
            mip_count: 1,
        })?;
        let images = chain.enumerate_images()?;
        let rect = xr::Rect2Di {
            offset: xr::Offset2Di { x: 0, y: 0 },
            extent: xr::Extent2Di {
                width: width as i32,
                height: height as i32,
            },
        };
        // SAFETY: this thread owns the current context and both new attachments.
        unsafe {
            let framebuffer = gl.create_framebuffer()?;
            let depth = gl.create_renderbuffer()?;
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
            gl.renderbuffer_storage(
                glow::RENDERBUFFER,
                glow::DEPTH_COMPONENT24,
                width as i32,
                height as i32,
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::RENDERBUFFER,
                Some(depth),
            );
            Ok(Self {
                chain,
                images,
                rect,
                surface: Surface::Single(framebuffer, depth),
            })
        }
    }

    #[cfg(target_os = "android")]
    fn stereo(
        gl: &glow::Context,
        session: &xr::Session<Api>,
        v: xr::ViewConfigurationView,
        format: u32,
        scaled: bool,
    ) -> Result<Self> {
        let (width, height, chain) = if scaled {
            let width = (v.recommended_image_rect_width * 6 / 5).min(v.max_image_rect_width);
            let height = (v.recommended_image_rect_height * 6 / 5).min(v.max_image_rect_height);
            (
                width,
                height,
                crate::android::foveated(session, format, width, height)?,
            )
        } else {
            let width = v.recommended_image_rect_width;
            let height = v.recommended_image_rect_height;
            (
                width,
                height,
                session.create_swapchain(&xr::SwapchainCreateInfo {
                    create_flags: xr::SwapchainCreateFlags::EMPTY,
                    usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT,
                    format,
                    sample_count: 1,
                    width,
                    height,
                    face_count: 1,
                    array_size: 2,
                    mip_count: 1,
                })?,
            )
        };
        let images = chain.enumerate_images()?;
        let rect = xr::Rect2Di {
            offset: xr::Offset2Di { x: 0, y: 0 },
            extent: xr::Extent2Di {
                width: width as i32,
                height: height as i32,
            },
        };
        let surface = crate::multiview::Surface::new(gl, width as i32, height as i32)?;
        // Validate with an acquired image. Fall back before submitting any views.
        let mut target = Self {
            chain,
            images,
            rect,
            surface: Surface::Stereo(surface),
        };
        let index = target.chain.acquire_image()?;
        target.chain.wait_image(xr::Duration::INFINITE)?;
        let valid = match &target.surface {
            Surface::Stereo(s) => s.bind(
                gl,
                glow::NativeTexture(
                    std::num::NonZeroU32::new(target.images[index as usize])
                        .ok_or("null eye texture")?,
                ),
            ),
            _ => false,
        };
        // SAFETY: detach the test framebuffer before returning the image.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.flush();
        }
        target.chain.release_image()?;
        if !valid {
            target.destroy(gl);
            return Err("unsupported multiview attachments".into());
        }
        log(
            false,
            &format!("multiview 2x MSAA {width}x{height} dynamic foveation={scaled}"),
        );
        Ok(target)
    }
    fn destroy(self, gl: &glow::Context) {
        match self.surface {
            // SAFETY: called before the owning context is released.
            Surface::Single(fb, depth) => unsafe {
                gl.delete_framebuffer(fb);
                gl.delete_renderbuffer(depth);
            },
            #[cfg(target_os = "android")]
            Surface::Stereo(s) => s.destroy(gl),
        }
    }
    fn render(
        &mut self,
        gl: &glow::Context,
        game: &impl Game,
        eyes: &[xr::View; 2],
        i: usize,
    ) -> Result<()> {
        let index = self.chain.acquire_image()?;
        self.chain.wait_image(xr::Duration::INFINITE)?;
        // SAFETY: the acquired texture belongs to this context until release.
        let result = unsafe {
            let image =
                std::num::NonZeroU32::new(self.images[index as usize]).map(glow::NativeTexture);
            let result = match &self.surface {
                #[cfg(target_os = "android")]
                Surface::Stereo(s) => match image {
                    Some(color) => s.draw(gl, color, game, eyes),
                    None => Err("null stereo image".into()),
                },
                Surface::Single(fb, _) => {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(*fb));
                    gl.framebuffer_texture_2d(
                        glow::FRAMEBUFFER,
                        glow::COLOR_ATTACHMENT0,
                        glow::TEXTURE_2D,
                        image,
                        0,
                    );
                    gl.viewport(0, 0, self.rect.extent.width, self.rect.extent.height);
                    let result = if gl.check_framebuffer_status(glow::FRAMEBUFFER)
                        == glow::FRAMEBUFFER_COMPLETE
                    {
                        game.draw(gl, &eyes[i])
                    } else {
                        Err("incomplete eye framebuffer".into())
                    };
                    gl.invalidate_framebuffer(glow::FRAMEBUFFER, &[glow::DEPTH_ATTACHMENT]);
                    gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                    result
                }
            };
            gl.flush();
            result
        };
        self.chain.release_image()?;
        result
    }
}

pub(crate) fn render<G: Game>(
    gl: &glow::Context,
    instance: &xr::Instance,
    system: xr::SystemId,
    (session, mut waiter, mut stream): (xr::Session<Api>, xr::FrameWaiter, xr::FrameStream<Api>),
    touch_plus: Option<&'static str>,
    mut stopped: impl FnMut() -> bool,
) -> Result<()> {
    let mut controls = controls::Controls::new(instance, &session, touch_plus)?;
    let space = session
        .create_reference_space(xr::ReferenceSpaceType::STAGE, xr::Posef::IDENTITY)
        .or_else(|err| {
            if instance.exts().ext_local_floor.is_some() {
                session.create_reference_space(
                    xr::ReferenceSpaceType::LOCAL_FLOOR_EXT,
                    xr::Posef::IDENTITY,
                )
            } else {
                Err(err)
            }
        })
        .or_else(|_| {
            session.create_reference_space(xr::ReferenceSpaceType::LOCAL, xr::Posef::IDENTITY)
        })?;
    let stereo = xr::ViewConfigurationType::PRIMARY_STEREO;
    let formats = session.enumerate_swapchain_formats()?;
    let format = [glow::SRGB8_ALPHA8, glow::RGBA8]
        .into_iter()
        .find(|f| formats.contains(f))
        .ok_or("no RGBA swapchain")?;
    let config = instance.enumerate_view_configuration_views(system, stereo)?;
    if config.len() != 2 {
        return Err("stereo needs two eyes".into());
    }
    let mut pages = crate::pages::Pages::new(instance, system)?;
    let mut game = G::new(gl)?;
    let mut targets = Vec::new();
    #[cfg(target_os = "android")]
    if game.multiview()
        && config[0].recommended_image_rect_width == config[1].recommended_image_rect_width
        && config[0].recommended_image_rect_height == config[1].recommended_image_rect_height
    {
        for scaled in [true, false] {
            match Target::stereo(gl, &session, config[0], format, scaled) {
                Ok(t) => {
                    targets.push(t);
                    break;
                }
                Err(e) => log(
                    false,
                    &format!("multiview foveated={scaled} unavailable: {e}"),
                ),
            }
        }
    }
    if targets.is_empty() {
        log(false, "separate eye passes");
        for v in config {
            targets.push(Target::new(gl, &session, v, format)?);
        }
    }
    let mut buffer = xr::EventDataBuffer::new();
    let mut running = false;
    let mut frames = 0u64;
    let mut window = std::time::Instant::now();
    let mut peak_update = 0;
    let mut peak_submit = 0;
    let mut count = 0;
    let mut exiting = false;
    'session: loop {
        while let Some(event) = instance.poll_event(&mut buffer)? {
            match event {
                xr::Event::SessionStateChanged(e) => {
                    log(false, &format!("session {:?}", e.state()));
                    game.focused(e.state() == State::FOCUSED);
                    match e.state() {
                        State::READY => {
                            session.begin(stereo)?;
                            #[cfg(target_os = "android")]
                            crate::android::configure(&session);
                            running = true;
                            window = std::time::Instant::now();
                            count = 0;
                            peak_update = 0;
                            peak_submit = 0;
                        }
                        State::STOPPING => {
                            session.end()?;
                            running = false;
                            if exiting {
                                break 'session;
                            }
                        }
                        State::EXITING | State::LOSS_PENDING => break 'session,
                        _ => {}
                    }
                }
                xr::Event::InstanceLossPending(_) => break 'session,
                xr::Event::ReferenceSpaceChangePending(_) => controls.recentered(),
                xr::Event::InteractionProfileChanged(_) => {
                    controls.profile_changed(instance, &session)
                }
                _ => {}
            }
        }
        if !exiting && (stopped() || game.should_exit()) {
            if !running {
                break;
            }
            session.request_exit()?;
            exiting = true;
        }
        if !running {
            std::thread::sleep(std::time::Duration::from_millis(10));
            continue;
        }
        let frame = waiter.wait()?;
        let time = frame.predicted_display_time;
        stream.begin()?;
        let blend = xr::EnvironmentBlendMode::OPAQUE;
        if exiting || !frame.should_render {
            stream.end(time, blend, &[])?;
            continue;
        }
        let (flags, eyes) = session.locate_views(stereo, time, &space)?;
        if !flags
            .contains(xr::ViewStateFlags::ORIENTATION_VALID | xr::ViewStateFlags::POSITION_VALID)
            || eyes.len() != 2
        {
            stream.end(time, blend, &[])?;
            continue;
        }
        let start = std::time::Instant::now();
        let input = controls.frame(&session, &space, time);
        game.update(gl, time.as_nanos(), input, &mut |request| {
            controls.vibrate(&session, request)
        })?;
        let active = pages
            .prepare(gl, &session, game.page_layers(), eyes[0].pose.position)
            .unwrap_or_else(|e| {
                pages.disable(&e);
                false
            });
        game.compose_pages(active);
        peak_update = peak_update.max(start.elapsed().as_micros());
        let eyes: &[xr::View; 2] = eyes.as_slice().try_into()?;
        for (i, target) in targets.iter_mut().enumerate() {
            target.render(gl, &game, eyes, i)?;
        }
        let views: Vec<_> = eyes
            .iter()
            .enumerate()
            .map(|(i, eye)| {
                let target = &targets[i % targets.len()];
                xr::CompositionLayerProjectionView::new()
                    .pose(eye.pose)
                    .fov(eye.fov)
                    .sub_image(
                        xr::SwapchainSubImage::new()
                            .swapchain(&target.chain)
                            .image_array_index((i / targets.len()) as u32)
                            .image_rect(target.rect),
                    )
            })
            .collect();
        let shown = if active { game.page_layers() } else { &[] };
        let windows = shown.iter().any(|p| p.under);
        let projection = xr::CompositionLayerProjection::new()
            .space(&space)
            .views(&views)
            .layer_flags(if windows {
                xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA
            } else {
                xr::CompositionLayerFlags::EMPTY
            });
        let quads = pages.quads(&space, shown);
        let mut layers: Vec<&xr::CompositionLayerBase<'_, Api>> =
            Vec::with_capacity(quads.len() + 1);
        for (p, quad) in shown.iter().zip(&quads) {
            if p.under {
                layers.push(quad);
            }
        }
        layers.push(&projection);
        for (p, quad) in shown.iter().zip(&quads) {
            if !p.under {
                layers.push(quad);
            }
        }
        match stream.end(time, blend, &layers) {
            Err(
                e @ (xr::sys::Result::ERROR_LAYER_INVALID
                | xr::sys::Result::ERROR_LAYER_LIMIT_EXCEEDED
                | xr::sys::Result::ERROR_POSE_INVALID
                | xr::sys::Result::ERROR_VALIDATION_FAILURE),
            ) if active => {
                pages.disable(&e);
                continue;
            }
            result => result?,
        }
        peak_submit = peak_submit.max(start.elapsed().as_micros());
        count += 1;
        let elapsed = window.elapsed().as_secs_f32();
        if elapsed >= 2. {
            log(false,&format!("submitted {:.1} fps, max update {peak_update} us, max through submit {peak_submit} us",count as f32/elapsed));
            window = std::time::Instant::now();
            count = 0;
            peak_update = 0;
            peak_submit = 0;
        }
        frames += 1;
        if frames == 1 || frames.is_multiple_of(720) {
            // SAFETY: the platform owns the current context for this entire loop.
            log(
                false,
                &format!("submitted stereo frame {frames}, GL error {:#x}", unsafe {
                    gl.get_error()
                }),
            );
        }
    }
    game.focused(false);
    for target in targets {
        target.destroy(gl);
    }
    Ok(())
}
