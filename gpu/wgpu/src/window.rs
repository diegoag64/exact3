//! A native window as a surface. The device is made on the windows' instance; a
//! presented target is drawn into the window's texture by one blit, because a
//! window's surface offers its platform's formats (an 8-bit BGRA one on macOS)
//! and a target is RGBA8.
use super::*;

/// The instance a host's window surfaces and their device are made on. A device
/// presents only to surfaces of its own instance.
#[derive(Clone)]
pub struct Windows(wgpu::Instance);

/// A window's surface and the instance that made it. It is made on the thread the
/// platform requires (the main thread on macOS, where making it sets the view's
/// layer and the view is an object of the main thread), then moved to the device's
/// thread, and given back to be dropped there before the window.
pub struct WindowSurface {
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
}

impl Windows {
    pub fn new() -> Self {
        Windows(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ))
    }

    /// Refuses a window the platform gives no surface for.
    pub fn surface(
        &self,
        window: impl Into<wgpu::SurfaceTarget<'static>>,
    ) -> Result<WindowSurface, String> {
        let surface = self.0.create_surface(window);
        let surface =
            surface.map_err(|e| format!("window refused: {e}; fix: pass an open window"))?;
        let instance = self.0.clone();
        Ok(WindowSurface { instance, surface })
    }
}

impl Default for Windows {
    fn default() -> Self {
        Self::new()
    }
}

/// The adapter a headless device would get, or `None` where the machine has none.
pub async fn find_adapter() -> Option<wgpu::AdapterInfo> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance.request_adapter(&Default::default()).await;
    adapter.ok().map(|a| a.get_info())
}

/// What became of the last present to a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presented {
    /// The frame reached the window.
    Shown,
    /// Nothing was shown (the window is covered, outdated or slow); draw again.
    Again,
    /// The surface is lost: make a new one from the window and renew it.
    Lost,
}

/// The 8-bit unorm format the blit is written for, of those a surface offers;
/// refuses a surface with neither.
fn pick(offered: &[wgpu::TextureFormat]) -> Result<wgpu::TextureFormat, String> {
    let wanted = [
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8Unorm,
    ];
    wanted.into_iter().find(|f| offered.contains(f)).ok_or_else(|| {
        format!("the window offers no Bgra8Unorm or Rgba8Unorm surface, only {offered:?}; fix: open it on a display with an 8-bit format")
    })
}

pub(crate) struct Window {
    pub(crate) surface: wgpu::Surface<'static>,
    format: wgpu::TextureFormat,
    blit: wgpu::RenderPipeline,
    presented: Option<(SubmissionId, Presented)>,
}

const BLIT: &str = "@group(0) @binding(0) var t: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i & 2u) * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(t, vec2<i32>(p.xy), 0);
}";

impl WgpuDevice {
    /// A device that presents surface `id` to the window, at `size` in pixels; a
    /// refusal gives the window's surface back, to be dropped where it was made.
    pub async fn for_window(
        window: WindowSurface,
        id: SurfaceId,
        size: Size,
        requested: Capabilities,
    ) -> Result<Self, (String, Box<WindowSurface>)> {
        let instance = window.instance.clone();
        let mut device = match Self::on(instance, Some(&window.surface), requested).await {
            Ok(device) => device,
            Err(e) => return Err((e, Box::new(window))),
        };
        if let Err(e) = device.attach(id, Handle::new(0, device.generation()), size) {
            return Err((e, Box::new(window)));
        }
        device.renew(id, window)?;
        Ok(device)
    }

    /// The window's format, for a host's report.
    pub fn window_format(&self, id: SurfaceId) -> Option<String> {
        self.windows.get(&id).map(|w| format!("{:?}", w.format))
    }

    /// The last present to window `id`: the submission that made it and what
    /// became of it. A submission that presented nothing to the window has no
    /// outcome here; nor has a surface with no window (an offscreen target).
    pub fn window_presented(&self, id: SurfaceId) -> Option<(SubmissionId, Presented)> {
        self.windows.get(&id).and_then(|w| w.presented)
    }

    /// Replaces window `id`'s lost surface with one made again from its window,
    /// and gives the old one back to be dropped where it was made; a refusal
    /// gives back the new one.
    pub fn renew(
        &mut self,
        id: SurfaceId,
        window: WindowSurface,
    ) -> Result<Option<WindowSurface>, (String, Box<WindowSurface>)> {
        let format = self.format(&window.surface);
        let format = format.and_then(|f| {
            let size = self.surfaces[&id].1;
            self.configure(&window.surface, f, size).map(|()| f)
        });
        let format = match format {
            Ok(format) => format,
            Err(e) => return Err((e, Box::new(window))),
        };
        let (blit, presented) = (self.blit(format), None);
        let surface = window.surface;
        let window = Window {
            surface,
            format,
            blit,
            presented,
        };
        let old = self.windows.insert(id, window);
        Ok(old.map(|w| WindowSurface {
            instance: self.instance.clone(),
            surface: w.surface,
        }))
    }

    /// Takes window `id`'s surface out of the device, to be dropped before the window.
    pub fn take_window(&mut self, id: SurfaceId) -> Option<WindowSurface> {
        let window = self.windows.remove(&id)?;
        let instance = self.instance.clone();
        Some(WindowSurface {
            instance,
            surface: window.surface,
        })
    }

    fn format(&self, surface: &wgpu::Surface<'static>) -> Result<wgpu::TextureFormat, String> {
        pick(&surface.get_capabilities(&self.physical).formats)
    }

    fn blit(&self, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        let module = self.raw.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(BLIT.into()),
        });
        let stage = |entry| (&module, Some(entry), Default::default());
        let (vs, fs) = (stage("vs"), stage("fs"));
        self.raw
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: wgpu::VertexState {
                    module: vs.0,
                    entry_point: vs.1,
                    compilation_options: vs.2,
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: fs.0,
                    entry_point: fs.1,
                    compilation_options: fs.2,
                    targets: &[Some(wgpu::ColorTargetState::from(format))],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
    }

    /// Moves every window of a lost device to `next`, once each is configured on it;
    /// a refusal leaves every window where it was.
    pub(crate) fn hand_windows(&mut self, next: &mut WgpuDevice) -> Result<(), String> {
        let mut formats = vec![];
        for (id, window) in &self.windows {
            let format = next.format(&window.surface)?;
            next.configure(&window.surface, format, self.surfaces[id].1)?;
            formats.push((*id, format));
        }
        for (id, format) in formats {
            let surface = self
                .windows
                .remove(&id)
                .expect("a window just configured")
                .surface;
            let (blit, presented) = (next.blit(format), None);
            next.windows.insert(
                id,
                Window {
                    surface,
                    format,
                    blit,
                    presented,
                },
            );
        }
        Ok(())
    }

    /// A surface the adapter of a recovered device must present to.
    pub(crate) fn a_window(&self) -> Option<&wgpu::Surface<'static>> {
        self.windows.values().next().map(|w| &w.surface)
    }

    /// Presentation is first in, first out: it blocks for a drawable once one frame
    /// waits behind the one on screen, so a visible window paces its presenter.
    fn configure(
        &self,
        surface: &wgpu::Surface<'static>,
        format: wgpu::TextureFormat,
        size: Size,
    ) -> Result<(), String> {
        let scope = self.raw.push_error_scope(wgpu::ErrorFilter::Validation);
        surface.configure(
            &self.raw,
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                width: size.width,
                height: size.height,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::Auto,
                view_formats: vec![],
                color_space: wgpu::SurfaceColorSpace::Auto,
            },
        );
        let mut error = Box::pin(scope.pop());
        match error.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(None) => Ok(()),
            Poll::Ready(Some(e)) => Err(format!(
                "window configuration refused: {e}; fix: use a size within device limits"
            )),
            Poll::Pending => Err("window configuration pending; fix: run natively".into()),
        }
    }

    pub(crate) fn configure_window(&self, id: SurfaceId, size: Size) -> Result<(), String> {
        match self.windows.get(&id) {
            Some(w) => self.configure(&w.surface, w.format, size),
            None => Ok(()),
        }
    }

    /// Draws `handle` into the window and records what became of it: an outdated
    /// surface is configured again and this frame is not shown; a lost one is
    /// renewed by the host.
    pub(crate) fn present_window(&mut self, id: SurfaceId, handle: Handle<Texture>) {
        use wgpu::CurrentSurfaceTexture as Got;
        let Some(window) = self.windows.get(&id) else {
            return;
        };
        let (current, presented, error) = match window.surface.get_current_texture() {
            Got::Success(t) | Got::Suboptimal(t) => (Some(t), Presented::Shown, None),
            Got::Outdated => {
                let size = self.surfaces[&id].1;
                let _ = self.configure(&window.surface, window.format, size);
                (None, Presented::Again, None)
            }
            Got::Timeout | Got::Occluded => (None, Presented::Again, None),
            Got::Lost => (None, Presented::Lost, None),
            error => (None, Presented::Again, Some(format!("{error:?}"))),
        };
        self.windows
            .get_mut(&id)
            .expect("a window just read")
            .presented = Some((self.current, presented));
        if let Some(error) = error {
            self.reply(ReplyBody::Fault {
                command_index: None,
                reason: format!("window acquire: {error}; fix: recover the device"),
            });
        }
        let Some(current) = current else {
            return;
        };
        let window = &self.windows[&id];
        let source = &self.resources.textures[&handle.index].0;
        let view = source.create_view(&Default::default());
        let group = self.raw.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &window.blit.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        let out = current.texture.create_view(&Default::default());
        let mut encoder = self
            .raw
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations::default(),
                })],
                ..Default::default()
            });
            pass.set_pipeline(&window.blit);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(current);
    }
}

#[cfg(test)]
mod tests {
    use wgpu::TextureFormat as F;

    type Pick = fn(&[F]) -> Result<F, String>;

    /// A window's format is an 8-bit unorm one whatever the order offered, and a
    /// surface with none is refused by name.
    fn check(pick: Pick) -> Result<(), String> {
        let offered = [
            F::Rgba16Float,
            F::Bgra8UnormSrgb,
            F::Bgra8Unorm,
            F::Rgba8Unorm,
        ];
        let got = pick(&offered)?;
        if got != F::Bgra8Unorm {
            return Err(format!("picked {got:?} of {offered:?}"));
        }
        match pick(&[F::Rgba16Float, F::Rgb10a2Unorm]) {
            Err(e) if e.contains("no Bgra8Unorm or Rgba8Unorm") => Ok(()),
            other => Err(format!(
                "a surface with no 8-bit unorm format gave {other:?}"
            )),
        }
    }

    #[test]
    fn a_window_takes_an_8_bit_unorm_format_or_is_refused_by_name() {
        check(super::pick).unwrap();
    }

    #[test]
    fn seeded_the_first_format_that_is_not_srgb_is_refused() {
        let first: Pick = |offered| {
            offered
                .iter()
                .copied()
                .find(|f| !f.is_srgb())
                .ok_or_else(String::new)
        };
        let error = check(first).expect_err("the seeded failure was not refused");
        assert!(
            error.contains("picked Rgba16Float"),
            "refused for another reason: {error}"
        );
    }
}
