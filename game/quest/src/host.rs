use super::{controls, log};
pub use exact_game_host::{AudioPull, Refusal};
use exact_game_xr::XrInput;
pub use glow;
use glow::HasContext;
pub use openxr as xr;
#[cfg(windows)]
use xr::OpenGL as Api;
#[cfg(target_os = "android")]
use xr::OpenGlEs as Api;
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
    /// The host has bound a colour and depth target and set its viewport.
    fn draw(&self, gl: &glow::Context, eye: &xr::View) -> Result<()>;
}

struct Target {
    chain: xr::Swapchain<Api>,
    images: Vec<u32>,
    rect: xr::Rect2Di,
    framebuffer: glow::Framebuffer,
    depth: glow::Renderbuffer,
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
                framebuffer,
                depth,
            })
        }
    }
    fn render(&mut self, gl: &glow::Context, game: &impl Game, eye: &xr::View) -> Result<()> {
        let index = self.chain.acquire_image()?;
        self.chain.wait_image(xr::Duration::INFINITE)?;
        // SAFETY: the acquired texture belongs to this context until release.
        let result = unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer));
            let image =
                std::num::NonZeroU32::new(self.images[index as usize]).map(glow::NativeTexture);
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                image,
                0,
            );
            gl.viewport(0, 0, self.rect.extent.width, self.rect.extent.height);
            let result =
                if gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE {
                    game.draw(gl, eye)
                } else {
                    Err("incomplete eye framebuffer".into())
                };
            gl.invalidate_framebuffer(glow::FRAMEBUFFER, &[glow::DEPTH_ATTACHMENT]);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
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
    let mut targets = instance
        .enumerate_view_configuration_views(system, stereo)?
        .into_iter()
        .map(|v| Target::new(gl, &session, v, format))
        .collect::<Result<Vec<_>>>()?;
    if targets.len() != 2 {
        return Err("stereo needs two eyes".into());
    }
    let mut game = G::new(gl)?;
    let mut buffer = xr::EventDataBuffer::new();
    let mut running = false;
    let mut frames = 0u64;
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
                            running = true;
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
        let input = controls.frame(&session, &space, time);
        game.update(gl, time.as_nanos(), input, &mut |request| {
            controls.vibrate(&session, request)
        })?;
        for (target, eye) in targets.iter_mut().zip(&eyes) {
            target.render(gl, &game, eye)?;
        }
        let views: Vec<_> = targets
            .iter()
            .zip(&eyes)
            .map(|(target, eye)| {
                xr::CompositionLayerProjectionView::new()
                    .pose(eye.pose)
                    .fov(eye.fov)
                    .sub_image(
                        xr::SwapchainSubImage::new()
                            .swapchain(&target.chain)
                            .image_rect(target.rect),
                    )
            })
            .collect();
        stream.end(
            time,
            blend,
            &[&xr::CompositionLayerProjection::new()
                .space(&space)
                .views(&views)],
        )?;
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
        // SAFETY: the platform keeps the same context current throughout render.
        unsafe {
            gl.delete_framebuffer(target.framebuffer);
            gl.delete_renderbuffer(target.depth);
        }
    }
    Ok(())
}
