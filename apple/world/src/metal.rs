//! Frame-thread Metal renderer bound to a UIKit `CAMetalLayer` via
//! `exact-gpu-metal` (`HostLayer` + `MetalDevice::for_host`, LLP 1187.000 A1).
//!
//! Main constructs [`HostLayer`] on `WorldView`'s `CAMetalLayer` and resizes it
//! on `layoutSubviews`. The dedicated world frame thread owns [`MetalHostRenderer`]
//! (`!Send`), creates `MetalDevice::for_host`, attaches the layer, encodes a
//! live `BGRA8Unorm` render pass driven by simulation state, and presents to the
//! layer's drawable pool without touching the main thread.

use crate::WorldRenderer;
use exact_game_core::Sim;
use exact_gpu_device::{
    Capabilities, ColorAttachment, ColorLoad, Command, Device, Frame, Handle, Kind, PassDesc,
    PresentTarget, ReplyBody, SampleCount, Scalar, Size, Store, SubmissionId, SurfaceId, Texture,
    TextureDesc, TextureUsage, TextureView,
};
use exact_gpu_metal::{HostLayer, MetalDevice, MetalSurfaceConfig, WINDOW_FORMAT};

const SURFACE: SurfaceId = SurfaceId(1);
const MAX_EXTENT: u32 = 8_192;

/// Frame-thread Metal executor bound to one `CAMetalLayer` (`!Send`).
pub struct MetalHostRenderer {
    device: MetalDevice,
    size: [u32; 2],
    tex_gen: u32,
    tex: Handle<Texture>,
    view: Handle<TextureView>,
    submission: u64,
    visible: bool,
}

impl MetalHostRenderer {
    /// Creates `MetalDevice::for_host` on the calling frame thread and attaches
    /// `host_layer` at `pixels`.
    pub fn attach(host_layer: &HostLayer, pixels: [u32; 2]) -> Result<Self, String> {
        let clamped = clamp_pixels(pixels);
        let mut device = MetalDevice::for_host(host_layer, Capabilities::default())?;
        device.attach_host_layer(SURFACE, host_layer, clamped, true)?;
        Self::finish_init(device, clamped)
    }

    /// Attaches a standalone `CAMetalLayer` on the calling frame thread for
    /// headless macOS / Simulator GPU verification without a UIKit window.
    pub fn attach_standalone(pixels: [u32; 2]) -> Result<Self, String> {
        let clamped = clamp_pixels(pixels);
        let mut device = MetalDevice::new(Capabilities::default())?;
        let layer = objc2_quartz_core::CAMetalLayer::new();
        device.attach_metal_layer(
            SURFACE,
            layer,
            MetalSurfaceConfig {
                width: clamped[0],
                height: clamped[1],
                format: WINDOW_FORMAT,
                allows_next_drawable_timeout: true,
            },
        )?;
        Self::finish_init(device, clamped)
    }

    fn finish_init(device: MetalDevice, clamped: [u32; 2]) -> Result<Self, String> {
        let tex = Handle::new(0, 1);
        let view = Handle::new(0, 1);
        let mut renderer = Self {
            device,
            size: clamped,
            tex_gen: 1,
            tex,
            view,
            submission: 0,
            visible: true,
        };
        renderer.allocate_target(clamped, None)?;
        Ok(renderer)
    }

    fn next_submission(&mut self) -> SubmissionId {
        self.submission += 1;
        SubmissionId(self.submission)
    }

    fn allocate_target(
        &mut self,
        size: [u32; 2],
        old: Option<(Handle<Texture>, Handle<TextureView>)>,
    ) -> Result<(), String> {
        let mut commands = Vec::with_capacity(4);
        if let Some((old_tex, old_view)) = old {
            commands.push(Command::Destroy(
                Kind::TextureView,
                Handle::new(old_view.index, old_view.generation),
            ));
            commands.push(Command::Destroy(
                Kind::Texture,
                Handle::new(old_tex.index, old_tex.generation),
            ));
        }
        let desc = TextureDesc {
            size: Size {
                width: size[0],
                height: size[1],
            },
            samples: SampleCount::One,
            usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
            format: WINDOW_FORMAT,
            layers: 0,
        };
        commands.push(Command::CreateTexture(self.tex, desc));
        commands.push(Command::CreateTextureView(self.view, self.tex));
        let sub = self.next_submission();
        self.device.submit(
            sub,
            &Frame {
                commands,
                bytes: Vec::new(),
            },
        );
        self.drain_replies(sub)
    }

    fn drain_replies(&mut self, sub: SubmissionId) -> Result<(), String> {
        for reply in self.device.poll() {
            if reply.submission != sub {
                continue;
            }
            match reply.body {
                ReplyBody::Refused(r) => return Err(r.reason),
                ReplyBody::Fault { reason, .. } => return Err(reason),
                _ => {}
            }
        }
        Ok(())
    }
}

impl WorldRenderer for MetalHostRenderer {
    fn resize(&mut self, pixels: [u32; 2], _scale: f32) {
        let clamped = clamp_pixels(pixels);
        if clamped == self.size {
            return;
        }
        if self
            .device
            .resize_metal_layer(SURFACE, clamped[0], clamped[1])
            .is_err()
        {
            return;
        }
        let old = (self.tex, self.view);
        self.tex_gen = self.tex_gen.wrapping_add(1).max(1);
        self.tex = Handle::new(self.tex_gen, 1);
        self.view = Handle::new(self.tex_gen, 1);
        self.size = clamped;
        let _ = self.allocate_target(clamped, Some(old));
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        let _ = self.device.set_surface_visible(SURFACE, visible);
    }

    fn render(&mut self, sim: &Sim) -> bool {
        if !self.visible {
            return false;
        }
        let phase = (sim.tick().0 % 240) as f32 / 240.0;
        let clear = [
            Scalar::new(0.08 + 0.06 * phase),
            Scalar::new(0.14 + 0.08 * (1.0 - phase)),
            Scalar::new(0.11 + 0.05 * phase),
            Scalar::new(1.0_f32),
        ];
        let pass = PassDesc {
            pass: 0,
            colors: vec![ColorAttachment {
                view: self.view,
                resolve: None,
                load: ColorLoad::Clear(clear),
                store: Store::Store,
            }],
            depth: None,
            reads: Vec::new(),
        };
        let frame = Frame {
            commands: vec![
                Command::BeginRenderPass(pass),
                Command::EndRenderPass,
                Command::Present {
                    target: PresentTarget::Surface {
                        surface: SURFACE,
                        texture: self.tex,
                    },
                },
            ],
            bytes: Vec::new(),
        };
        let sub = self.next_submission();
        self.device.submit(sub, &frame);
        let mut ok = true;
        for reply in self.device.poll() {
            if reply.submission == sub
                && matches!(
                    reply.body,
                    ReplyBody::Refused(_)
                        | ReplyBody::Fault { .. }
                        | ReplyBody::PresentSkipped { .. }
                )
            {
                ok = false;
            }
        }
        ok
    }
}

impl Drop for MetalHostRenderer {
    fn drop(&mut self) {
        self.device.detach_surface(SURFACE);
    }
}

fn clamp_pixels(pixels: [u32; 2]) -> [u32; 2] {
    [
        pixels[0].clamp(1, MAX_EXTENT),
        pixels[1].clamp(1, MAX_EXTENT),
    ]
}
