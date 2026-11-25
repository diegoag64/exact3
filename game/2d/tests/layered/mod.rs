//! The layered example: one script of layer writes and frames, built alike natively
//! and as wasm, so the browser check can hold a page's encoded frames to a window's,
//! and the hostile layer commands both hosts' validation must refuse.

use exact_game_2d::{Atlas, Blend, Order, Sprite, Sprites};
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_render_core::{Filter, Renderer, TARGET_FORMAT};
use exact_gpu_device::{
    encode, Binding, BindingKind, BindingLayout, BindingResource, ByteRange, Capabilities, Command,
    Format, Frame, Handle, PresentTarget, Rect, SampleCount, Stages, SurfaceId, TextureDesc,
    TextureUsage,
};

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Shown {
    source: u8,
    key: i32,
}

components! { saved: [Shown], }

struct Layered;

impl Game for Layered {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &()) {
        for (key, source) in [1u8, 0, 2, 1].into_iter().enumerate() {
            let pose = Pose {
                translation: Vec3::new(key as f32 * 1.5 - 2.25, 0.0, 0.0),
                ..Pose::IDENTITY
            };
            let key = key as i32;
            w.spawn((Shown { source, key }, Transform(pose)));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Shown>(w, |_, s, out| {
            let size = Vec2::splat(4.0);
            let sprite = match s.source {
                0 => Sprite::cell(1, size),
                1 => Sprite::in_layer(Filter::Nearest, 1, [0, 0, 16, 16], size),
                _ => Sprite::in_layer(Filter::Linear, 0, [8, 8, 32, 32], size),
            };
            let sprite = sprite.tint([255, 255, 255, 176]).blend(Blend::Alpha);
            out.look(sprite.order(Order::Key(s.key)));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(12.0)));
    }
}

/// The example's target: the host's texture, which it presents.
pub const SIZE: u32 = 64;
/// The bound a frame writes into layers, at most, in the script both hosts run.
pub const BOUND: u32 = 2048;

fn pattern(seed: u8, pixels: u32) -> Vec<u8> {
    let pixel = |i: u32| {
        [
            seed.wrapping_mul(37),
            (i * 7) as u8,
            (i / 3) as u8 ^ seed,
            255,
        ]
    };
    (0..pixels).flat_map(pixel).collect()
}

/// The frames of the script, as a host is given them: its target made, the first
/// frame with a nearest layer written before the first sync, then a linear layer
/// larger than the bound written after it and carried over the frames after, a
/// rectangle of the nearest layer rewritten, and a steady frame. The last frame
/// reads its target back before it presents.
pub fn frames(bound: u32) -> Vec<Frame> {
    let sprites = Sprites::new(Atlas::flat(4, 2, &[[200, 40, 40, 255], [40, 40, 200, 255]]))
        .layers(Filter::Nearest, 2, [16, 16])
        .layers(Filter::Linear, 1, [48, 48]);
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(sprites);
    renderer.layer_bound(bound);
    exact_game_2d::write(
        &mut renderer,
        Filter::Nearest,
        1,
        [0, 0, 16, 16],
        &pattern(1, 256),
    );
    let mut sim = Sim::new::<Layered>((), 1, Identity::default()).expect("a simulation");
    let size = Size {
        width: SIZE as f32,
        height: SIZE as f32,
    };
    let mut view = View::new(ViewId(0), size, 1.0);
    let desc = TextureDesc {
        size: exact_gpu_device::Size {
            width: SIZE,
            height: SIZE,
        },
        format: TARGET_FORMAT,
        usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
        samples: SampleCount::One,
        layers: 0,
    };
    let texture = Handle::new(0, 1);
    let commands = vec![Command::CreateTexture(texture, desc)];
    let mut out = vec![Frame {
        commands,
        bytes: Vec::new(),
    }];
    let target = PresentTarget::Surface {
        surface: SurfaceId(0),
        texture,
    };
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    for step in 0..7 {
        match step {
            1 => exact_game_2d::write(
                &mut renderer,
                Filter::Linear,
                0,
                [0, 0, 48, 48],
                &pattern(2, 48 * 48),
            ),
            4 => exact_game_2d::write(
                &mut renderer,
                Filter::Nearest,
                1,
                [4, 4, 8, 8],
                &pattern(3, 64),
            ),
            _ => {}
        }
        out.push(renderer.frame(&sim, &view, 1.0, target.clone()));
    }
    let last = out.last_mut().expect("a frame");
    let present = last.commands.len() - 1;
    last.commands
        .insert(present, Command::ReadTexture { texture, into: 7 });
    out
}

/// A handle above any the script's frames name.
fn h<K>(index: u32) -> Handle<K> {
    Handle::new((1 << 24) + index, 1)
}

/// Hostile layer commands, each in a frame of its own with its own resources, and
/// the command index and code each must be refused with.
pub fn hostile() -> Vec<(Frame, u32, &'static str)> {
    let desc = |layers| TextureDesc {
        size: exact_gpu_device::Size {
            width: 8,
            height: 8,
        },
        format: Format::Rgba8Unorm,
        usage: TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING,
        samples: SampleCount::One,
        layers,
    };
    let write = |layer, x| {
        let region = Rect {
            x,
            y: 0,
            width: 8,
            height: 1,
        };
        let bytes = ByteRange {
            offset: 0,
            length: 32,
        };
        Command::WriteTexture(h(0), region, bytes, 32, layer)
    };
    let bound = |kind| {
        let entry = BindingLayout {
            binding: 0,
            visibility: Stages::Fragment,
            kind,
        };
        let binding = Binding {
            binding: 0,
            resource: BindingResource::Texture(h(0)),
        };
        [
            Command::CreateTextureView(h(0), h(0)),
            Command::CreateBindGroupLayout(h(0), vec![entry]),
            Command::CreateBindGroup(h(0), h(0), vec![binding]),
        ]
    };
    let frame = |commands: Vec<Command>| Frame {
        commands,
        bytes: vec![0; 32],
    };
    let array = Command::CreateTexture(h(0), desc(2));
    let plain = Command::CreateTexture(h(0), desc(0));
    let mut as_plain = vec![array.clone()];
    as_plain.extend(bound(BindingKind::Texture));
    let mut as_array = vec![plain];
    as_array.extend(bound(BindingKind::TextureArray));
    vec![
        (
            frame(vec![array.clone(), write(2, 0)]),
            1,
            "texture write layer",
        ),
        (frame(vec![array, write(1, 1)]), 1, "texture write bounds"),
        (frame(as_plain), 3, "texture dimension"),
        (frame(as_array), 3, "texture dimension"),
    ]
}

/// The FNV-1a digest of bytes, which the browser check computes alike.
pub fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ *byte as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Frames as a host is given them: each encoded, after its length.
pub fn encoded(frames: impl IntoIterator<Item = Frame>) -> Vec<u8> {
    let mut out = Vec::new();
    for frame in frames {
        let bytes = encode(&frame);
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(bytes);
    }
    out
}
