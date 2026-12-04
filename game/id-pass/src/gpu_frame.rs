use exact_gpu_device::{
    ColorAttachment, ColorLoad, Command, Format, Frame, Handle, PassDesc, ReadbackId, SampleCount,
    Scalar, Size, Store, Texture, TextureDesc, TextureUsage, TextureView,
};

/// Descriptor for an offscreen RGBA8 ID target and readback pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdTargetSpec {
    pub width: u32,
    pub height: u32,
    pub texture: Handle<Texture>,
    pub view: Handle<TextureView>,
    pub readback_id: ReadbackId,
}

/// Builds a portable `exact-gpu-device::Frame` that creates an `Rgba8Unorm`
/// (`RENDER_ATTACHMENT | COPY_SRC | COPY_DST`) ID target, clears it to
/// background `[0, 0, 0, 0]`, appends caller draw commands inside the pass, and
/// schedules `Command::ReadTexture` into `spec.readback_id`.
pub fn build_id_readback_frame(
    spec: IdTargetSpec,
    draw_commands: Vec<Command>,
    bytes: Vec<u8>,
) -> Frame {
    let desc = TextureDesc {
        size: Size {
            width: spec.width,
            height: spec.height,
        },
        samples: SampleCount::One,
        usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC | TextureUsage::COPY_DST,
        format: Format::Rgba8Unorm,
        layers: 0,
    };
    let pass = PassDesc {
        pass: 0,
        colors: vec![ColorAttachment {
            view: spec.view,
            resolve: None,
            load: ColorLoad::Clear([Scalar::new(0.0); 4]),
            store: Store::Store,
        }],
        depth: None,
        reads: Vec::new(),
    };
    let mut commands = Vec::with_capacity(5 + draw_commands.len());
    commands.push(Command::CreateTexture(spec.texture, desc));
    commands.push(Command::CreateTextureView(spec.view, spec.texture));
    commands.push(Command::BeginRenderPass(pass));
    commands.extend(draw_commands);
    commands.push(Command::EndRenderPass);
    commands.push(Command::ReadTexture {
        texture: spec.texture,
        into: spec.readback_id,
    });
    Frame { commands, bytes }
}
