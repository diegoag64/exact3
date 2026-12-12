use super::{controls, controls::apply_recenters, log, pulse::Pulse};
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
    /// Both hosts begin unfocused, then deliver only changes, including
    /// focus cycles that occur entirely between two game updates.
    fn focused(&mut self, _active: bool) {}
    /// Include initial state (seed or level) in this stable replay compatibility key.
    fn replay_id(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
    /// Optional simulation progress marker checked after each replayed update.
    fn replay_tick(&self) -> u64 {
        0
    }
    /// Optional deterministic state witness, sampled only while recording and replaying.
    fn replay_digest(&self) -> Option<u64> {
        None
    }
    /// Enable game-specific reach and collision guides in the simulator.
    fn simulator_guides(&mut self, _show: bool) {}
    /// Allow pending presentation work to finish before a desktop snapshot.
    fn settle_capture(&mut self, _gl: &glow::Context) -> Result<()> {
        Ok(())
    }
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
    /// Optional pixel extents to cache before entering the frame loop.
    fn reserve_pages(&self) -> &[[i32; 2]] {
        &[]
    }
    /// Optional compositor quads, in back-to-front order within each group.
    fn page_layers(&self) -> &[crate::pages::PageLayer] {
        &[]
    }
    /// Called before drawing. Omit the scene copies and cut openings for
    /// underlays only when active. Leave page_layers unchanged until next update.
    fn compose_pages(&mut self, _active: bool) {}
    /// Desktop supersampling factor relative to the runtime's eye size.
    fn pc_eye_scale(&self) -> f32 {
        1.0
    }
    /// Preferred Quest refresh rate. If unavailable, try 72 Hz.
    fn quest_refresh_hz(&self) -> u32 {
        72
    }
    /// Stable label for distinguishing menus, gameplay and pauses in frame logs.
    fn performance_scene(&self) -> &'static str {
        "app"
    }
    /// Fraction of each multiview eye dimension to render this frame (0.5 to 1).
    /// The image stays centered and the field of view does not change.
    fn viewport_scale(&self) -> f32 {
        1.
    }
    /// Preferred tile-local sample count on Quest.
    fn samples(&self) -> i32 {
        2
    }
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

struct Target<'a> {
    surface: Surface<'a>,
    chain: xr::Swapchain<Api>,
    images: Vec<u32>,
    rect: xr::Rect2Di,
}
enum Surface<'a> {
    Single(crate::eyes::Eye<'a>),
    Stereo(crate::multiview::Surface<'a>),
}
impl<'a> Target<'a> {
    fn new(
        gl: &'a glow::Context,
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
        let mut samples = if cfg!(windows) { 4 } else { 1 };
        let eye = loop {
            match crate::eyes::Eye::new(gl, width as i32, height as i32, format, samples) {
                Ok(e) => break e,
                Err(e) if samples == 1 => return Err(e),
                Err(_) => samples /= 2,
            }
        };
        log(false, &format!("eye {width}x{height} {samples}x MSAA"));
        Ok(Self {
            chain,
            images,
            rect,
            surface: Surface::Single(eye),
        })
    }
    fn stereo(
        gl: &'a glow::Context,
        session: &xr::Session<Api>,
        v: xr::ViewConfigurationView,
        format: u32,
        scaled: bool,
        samples: i32,
    ) -> Result<Self> {
        let (width, height, chain) = if scaled {
            #[cfg(windows)]
            return Err("scaled foveation is Quest only".into());
            #[cfg(target_os = "android")]
            {
                let width = (v.recommended_image_rect_width * 6 / 5).min(v.max_image_rect_width);
                let height = (v.recommended_image_rect_height * 6 / 5).min(v.max_image_rect_height);
                (
                    width,
                    height,
                    crate::android::foveated(session, format, width, height)?,
                )
            }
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
        let surface =
            crate::multiview::Surface::with_samples(gl, width as i32, height as i32, samples)?;
        // Validate with an acquired image. Fall back before submitting any views.
        let mut target = Self {
            chain,
            images,
            rect,
            surface: Surface::Stereo(surface),
        };
        let index = target.chain.acquire_image()?;
        target.chain.wait_image(xr::Duration::INFINITE)?;
        let valid = match (
            &target.surface,
            std::num::NonZeroU32::new(target.images[index as usize]),
        ) {
            (Surface::Stereo(s), Some(id)) => s.bind(gl, glow::NativeTexture(id)),
            _ => false,
        };
        // SAFETY: detach the test framebuffer before returning the image.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.flush();
        }
        target.chain.release_image()?;
        if !valid {
            return Err("unsupported multiview attachments".into());
        }
        log(
            false,
            &format!("multiview {samples}x MSAA {width}x{height} dynamic foveation={scaled}"),
        );
        Ok(target)
    }
    fn render(
        &mut self,
        gl: &glow::Context,
        game: &impl Game,
        eyes: &[xr::View; 2],
        i: usize,
        wait: &mut u64,
    ) -> Result<()> {
        let start = std::time::Instant::now();
        let index = self.chain.acquire_image()?;
        self.chain.wait_image(xr::Duration::INFINITE)?;
        *wait += start.elapsed().as_micros() as u64;
        let image = std::num::NonZeroU32::new(self.images[index as usize]).map(glow::NativeTexture);
        let result = match (&self.surface, image) {
            (Surface::Stereo(s), Some(color)) => {
                self.rect = s.viewport(game.viewport_scale());
                s.draw_region(gl, color, game, eyes, self.rect)
            }
            (Surface::Single(s), Some(color)) => s.draw(color, || game.draw(gl, &eyes[i])),
            (_, None) => Err("null swapchain texture".into()),
        };
        // SAFETY: submit rendering commands before returning the acquired image.
        unsafe {
            gl.flush();
        }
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
    recording: Option<std::fs::File>,
    mut stopped: impl FnMut() -> bool,
) -> Result<()> {
    let (mut controls, haptic) = controls::Controls::new(instance, &session, touch_plus)?;
    let spaces = session.enumerate_reference_spaces()?;
    let mut choice = None;
    for ty in reference_spaces(&spaces) {
        let mut pose = xr::Posef::IDENTITY;
        if ty == xr::ReferenceSpaceType::LOCAL {
            pose.position.y = -1.6;
        }
        if let Ok(space) = session.create_reference_space(ty, pose) {
            choice = Some((ty, space));
            break;
        }
    }
    let (reference, space) = choice.ok_or("no usable reference space")?;
    log(false, &format!("reference {reference:?}"));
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
    let mut pages = crate::pages::Pages::new(gl, instance, system, format == glow::SRGB8_ALPHA8)?;
    let mut game = G::new(gl)?;
    game.focused(false);
    let mut targets = Vec::new();
    #[cfg(windows)]
    let recommended = config.clone();
    #[cfg(windows)]
    let config = {
        let mut scaled = config.clone();
        let factor = game.pc_eye_scale();
        if factor.is_finite() && factor > 1. {
            for view in &mut scaled {
                view.recommended_image_rect_width =
                    ((view.recommended_image_rect_width as f32 * factor).round() as u32)
                        .min(view.max_image_rect_width);
                view.recommended_image_rect_height =
                    ((view.recommended_image_rect_height as f32 * factor).round() as u32)
                        .min(view.max_image_rect_height);
            }
        }
        scaled
    };
    if game.multiview()
        && config[0].recommended_image_rect_width == config[1].recommended_image_rect_width
        && config[0].recommended_image_rect_height == config[1].recommended_image_rect_height
    {
        let attempts: &[(bool, i32)] = if cfg!(windows) {
            &[(false, 4), (false, 2)]
        } else if game.samples() >= 4 {
            &[(true, 4), (true, 2), (false, 4), (false, 2)]
        } else {
            &[(true, 2), (false, 2)]
        };
        for &(scaled, samples) in attempts {
            match Target::stereo(gl, &session, config[0], format, scaled, samples) {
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
        let allocate = |views: &[xr::ViewConfigurationView]| {
            views
                .iter()
                .map(|v| Target::new(gl, &session, *v, format))
                .collect::<Result<Vec<_>>>()
        };
        let eyes = allocate(&config);
        #[cfg(windows)]
        let eyes = eyes.or_else(|err| {
            if game.pc_eye_scale() > 1. {
                log(false, &format!("retrying recommended dimensions: {err}"));
                allocate(&recommended)
            } else {
                Err(err)
            }
        });
        targets = eyes?;
    }
    pages.reserve(&session, game.reserve_pages());
    let mut buffer = xr::EventDataBuffer::new();
    let mut running = false;
    let mut frames = 0u64;
    let mut perf = FrameStats::new();
    let mut epoch = 0;
    let mut capture = recording
        .map(|file| crate::capture::Capture::start(file, game.replay_id()))
        .transpose()?;
    let mut exiting = false;
    let result = (|| -> Result<()> {
        let mut recenters = Vec::new();
        'session: loop {
            while let Some(event) = instance.poll_event(&mut buffer)? {
                match event {
                    xr::Event::SessionStateChanged(e) => {
                        perf.flush(std::time::Instant::now());
                        let active = e.state() == State::FOCUSED;
                        if perf.focused != active {
                            epoch += 1;
                            perf.focused = active;
                            game.focused(active);
                        }
                        log(false, &format!("session {:?}", e.state()));
                        if e.state() == State::FOCUSED
                            && instance.exts().fb_display_refresh_rate.is_some()
                        {
                            log(
                                false,
                                &format!(
                                    "focused refresh {:?} Hz",
                                    session.get_display_refresh_rate()
                                ),
                            );
                        }
                        match e.state() {
                            State::READY => {
                                session.begin(stereo)?;
                                #[cfg(target_os = "android")]
                                crate::android::configure(&session, game.quest_refresh_hz());
                                #[cfg(windows)]
                                if instance.exts().fb_display_refresh_rate.is_some()
                                    && session
                                        .enumerate_display_refresh_rates()
                                        .is_ok_and(|rates| rates.contains(&90.))
                                {
                                    log(
                                        false,
                                        &format!(
                                            "90 Hz request {:?}",
                                            session.request_display_refresh_rate(90.)
                                        ),
                                    );
                                }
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
                    xr::Event::DisplayRefreshRateChangedFB(e) => {
                        perf.flush(std::time::Instant::now());
                        log(
                            false,
                            &format!(
                                "refresh changed {:.2} -> {:.2} Hz",
                                e.from_display_refresh_rate(),
                                e.to_display_refresh_rate()
                            ),
                        );
                    }
                    xr::Event::InstanceLossPending(_) => break 'session,
                    xr::Event::ReferenceSpaceChangePending(e)
                        if e.reference_space_type() == reference =>
                    {
                        recenters.push(e.change_time())
                    }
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
            let wait_start = std::time::Instant::now();
            let frame = waiter.wait()?;
            let wait_frame = wait_start.elapsed().as_micros() as u64;
            let time = frame.predicted_display_time;
            stream.begin()?;
            let blend = xr::EnvironmentBlendMode::OPAQUE;
            if exiting || !frame.should_render {
                stream.end(time, blend, &[])?;
                continue;
            }
            let start = std::time::Instant::now();
            let mut wait_image = 0;
            // Errors before submission must still close the begun frame.
            let rendered = (|| -> Result<_> {
                apply_recenters(&mut recenters, time, || controls.recentered());
                let input = controls.frame(&session, &space, time);
                if !input.head_tracked {
                    return Ok(None);
                }
                game.update(gl, time.as_nanos(), input, &mut |request| {
                    controls.vibrate(&haptic, &session, request)
                })?;
                if let Some(writer) = &mut capture {
                    writer.frame(&game, time.as_nanos(), input, perf.focused, epoch);
                }
                let update = start.elapsed().as_micros() as u64;
                let active = pages
                    .prepare(
                        &session,
                        game.page_layers(),
                        xr::Vector3f {
                            x: input.head.position.x,
                            y: input.head.position.y,
                            z: input.head.position.z,
                        },
                    )
                    .unwrap_or_else(|e| {
                        pages.disable(&e);
                        false
                    });
                game.compose_pages(active);
                let (flags, eyes) = session.locate_views(stereo, time, &space)?;
                if !flags.contains(
                    xr::ViewStateFlags::ORIENTATION_VALID | xr::ViewStateFlags::POSITION_VALID,
                ) || eyes.len() != 2
                    || eyes.iter().any(|e| !controls::valid_pose(e.pose))
                {
                    return Ok(None);
                }
                let eyes = [eyes[0], eyes[1]];
                for (i, target) in targets.iter_mut().enumerate() {
                    target.render(gl, &game, &eyes, i, &mut wait_image)?;
                }
                Ok(Some((eyes, active, update)))
            })();
            let (eyes, active, update) = match rendered {
                Ok(Some(v)) => v,
                other => {
                    stream.end(time, blend, &[])?;
                    other?;
                    continue;
                }
            };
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
            let quads = pages.quads(&space, shown, &eyes);
            let windows = quads.iter().any(|(under, _)| *under);
            let projection = xr::CompositionLayerProjection::new()
                .space(&space)
                .views(&views)
                .layer_flags(if windows {
                    xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA
                } else {
                    xr::CompositionLayerFlags::EMPTY
                });
            let mut layers: Vec<&xr::CompositionLayerBase<'_, Api>> =
                Vec::with_capacity(quads.len() + 1);
            for (under, quad) in &quads {
                if *under {
                    layers.push(quad);
                }
            }
            layers.push(&projection);
            for (under, quad) in &quads {
                if !*under {
                    layers.push(quad);
                }
            }
            let encode = (start.elapsed().as_micros() as u64).saturating_sub(wait_image + update);
            match stream.end(time, blend, &layers) {
                Err(
                    e @ (xr::sys::Result::ERROR_LAYER_INVALID
                    | xr::sys::Result::ERROR_LAYER_LIMIT_EXCEEDED
                    | xr::sys::Result::ERROR_POSE_INVALID
                    | xr::sys::Result::ERROR_VALIDATION_FAILURE),
                ) if !quads.is_empty() => {
                    // An end consumes its begin. Submit scene panels on the next
                    // frame, then retry quads unless repeatedly refused.
                    pages.rejected(&e);
                    continue;
                }
                result => result?,
            }
            let quad_count = quads.len();
            pages.submitted(quad_count);
            let scene = game.performance_scene();
            if scene != perf.scene {
                perf.flush(wait_start);
                log(false, &format!("scene {scene}"));
                perf.scene = scene;
            }
            perf.quads = quad_count;
            perf.period = frame.predicted_display_period.as_nanos().max(1) as u64;
            perf.samples.push([
                wait_frame,
                update,
                wait_image,
                encode,
                start.elapsed().as_micros() as u64,
            ]);
            if perf.start.elapsed().as_secs_f32() >= 2. {
                perf.flush(std::time::Instant::now());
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
        Ok(())
    })();
    perf.flush(std::time::Instant::now());
    if perf.focused {
        game.focused(false);
    }
    result
}

// Include partial windows so level switches and focus loss do not hide hitches.
struct FrameStats {
    start: std::time::Instant,
    samples: Vec<[u64; 5]>,
    scene: &'static str,
    quads: usize,
    period: u64,
    focused: bool,
}
impl FrameStats {
    fn new() -> Self {
        Self {
            start: std::time::Instant::now(),
            samples: Vec::with_capacity(300),
            scene: "",
            quads: 0,
            period: 0,
            focused: false,
        }
    }
    fn flush(&mut self, end: std::time::Instant) {
        let elapsed = end.duration_since(self.start).as_secs_f32();
        self.start = end;
        let stats = &mut self.samples;
        if stats.is_empty() {
            return;
        }
        let (scene, quad_count, period, focused) =
            (self.scene, self.quads, self.period, self.focused);
        use std::fmt::Write;
        let count = stats.len();
        let mut line = format!(
            "submitted {:.1} fps, {} quads, us mean/p95/max",
            count as f32 / elapsed,
            quad_count
        );
        for (i, name) in ["wait_frame", "update", "wait_eye", "encode", "submit"]
            .iter()
            .enumerate()
        {
            stats.sort_unstable_by_key(|s| s[i]);
            let mean = stats.iter().map(|s| s[i]).sum::<u64>() / count as u64;
            let _ = write!(
                line,
                " {name} {mean}/{}/{}",
                stats[(count * 95 - 1) / 100][i],
                stats[count - 1][i]
            );
        }

        let over = stats.iter().filter(|s| s[4] * 1000 > period).count();
        let _ = write!(
            line,
            " scene={scene} frames={count} period_ns={period} cpu_over={over} focused={focused}"
        );
        log(false, &line);
        stats.clear();
    }
}

// The session enumerates usable spaces. LOCAL_FLOOR is also core in OpenXR 1.1.
fn reference_spaces(
    spaces: &[xr::ReferenceSpaceType],
) -> impl Iterator<Item = xr::ReferenceSpaceType> + '_ {
    [
        xr::ReferenceSpaceType::LOCAL_FLOOR_EXT,
        xr::ReferenceSpaceType::STAGE,
        xr::ReferenceSpaceType::LOCAL,
    ]
    .into_iter()
    .filter(|ty| spaces.contains(ty))
}

impl controls::Controls {
    /// Vibrate a controller as the game asked: `request` is the JSON of
    /// `xr`. A request that does not parse, or
    /// a hand with no controller, plays nothing.
    fn vibrate<G>(&self, haptic: &xr::Action<xr::Haptic>, session: &xr::Session<G>, request: &str) {
        let Some(pulse) = Pulse::parse(request) else {
            log(
                true,
                "controllers: expected one xr pulse with hand, amplitude and seconds",
            );
            return;
        };
        let vibration = xr::HapticVibration::new()
            .amplitude(pulse.amplitude)
            .duration(xr::Duration::from_nanos((pulse.seconds * 1e9) as i64))
            .frequency(if pulse.frequency > 0.0 {
                pulse.frequency
            } else {
                xr::FREQUENCY_UNSPECIFIED
            });
        if let Err(e) = haptic.apply_feedback(session, self.hands[pulse.hand], &vibration) {
            log(true, &format!("controllers: vibration: {e}"));
        }
    }
}

#[test]
fn prefer_an_enumerated_floor_even_without_the_extension() {
    use xr::ReferenceSpaceType as Space;
    let spaces = [Space::LOCAL, Space::STAGE, Space::LOCAL_FLOOR_EXT];
    assert_eq!(
        reference_spaces(&spaces).collect::<Vec<_>>(),
        [Space::LOCAL_FLOOR_EXT, Space::STAGE, Space::LOCAL]
    );
    assert_eq!(reference_spaces(&spaces[..2]).next(), Some(Space::STAGE));
    assert_eq!(reference_spaces(&[Space::VIEW]).next(), None);
}

#[test]
fn recenter_on_the_first_prediction_in_each_new_space() {
    let at = xr::Time::from_nanos;
    let mut pending = vec![at(30), at(20), at(25)];
    let mut count = 0;
    for (time, expected) in [(19, 0), (20, 1), (24, 1), (31, 3), (32, 3)] {
        apply_recenters(&mut pending, at(time), || count += 1);
        assert_eq!(count, expected);
    }
    assert!(pending.is_empty());
}
