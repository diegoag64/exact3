//! `CopyTexture`, judged against the bytes it must move: two 8 x 8
//! `Rgba8Unorm` textures, one written with a known pattern and one cleared,
//! a region of each copied into the other at an offset, both read back.
use exact_gpu_device::*;

const CLEAR: [u8; 4] = [51, 102, 153, 204];
/// (source, region, target, x, y): texture 0 is written, texture 1 cleared.
const COPIES: [(u32, Rect, u32, u32, u32); 2] = [
    (
        0,
        Rect {
            x: 1,
            y: 2,
            width: 3,
            height: 4,
        },
        1,
        4,
        3,
    ),
    (
        1,
        Rect {
            x: 3,
            y: 2,
            width: 2,
            height: 3,
        },
        0,
        6,
        5,
    ),
];

fn pattern() -> Vec<u8> {
    (0..64u32)
        .flat_map(|i| {
            [
                i as u8 * 4,
                255 - i as u8,
                (i * 37) as u8,
                200 + (i % 50) as u8,
            ]
        })
        .collect()
}

/// Both textures' bytes after the copies, in readback order.
pub fn expected() -> [Vec<u8>; 2] {
    let mut images = [pattern(), CLEAR.repeat(64)];
    for (from, r, to, x, y) in COPIES {
        let source = images[from as usize].clone();
        for row in 0..r.height {
            for column in 0..r.width {
                let at = |x: u32, y: u32| ((y * 8 + x) * 4) as usize;
                let (s, t) = (at(r.x + column, r.y + row), at(x + column, y + row));
                images[to as usize][t..t + 4].copy_from_slice(&source[s..s + 4]);
            }
        }
    }
    images
}

pub fn frame() -> Frame {
    fn h<K>(i: u32) -> Handle<K> {
        Handle::new(i, 1)
    }
    let desc = TextureDesc {
        size: Size {
            width: 8,
            height: 8,
        },
        format: Format::Rgba8Unorm,
        usage: TextureUsage::COPY_SRC | TextureUsage::COPY_DST | TextureUsage::RENDER_ATTACHMENT,
        samples: SampleCount::One,
        layers: 0,
    };
    let bytes = pattern();
    let mut commands = vec![
        Command::CreateTexture(h(0), desc.clone()),
        Command::CreateTexture(h(1), desc),
        Command::CreateTextureView(h(1), h(1)),
        Command::WriteTexture(
            h(0),
            Rect {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            },
            ByteRange {
                offset: 0,
                length: bytes.len() as u32,
            },
            32,
            0,
        ),
        Command::BeginRenderPass(PassDesc {
            colors: vec![ColorAttachment {
                view: h(1),
                resolve: None,
                load: ColorLoad::Clear(CLEAR.map(|v| Scalar::new(f32::from(v) / 255.))),
                store: Store::Store,
            }],
            depth: None,
            reads: vec![],
            pass: 0,
        }),
        Command::EndRenderPass,
    ];
    for (from, region, to, x, y) in COPIES {
        commands.push(Command::CopyTexture {
            source: h(from),
            region,
            target: h(to),
            x,
            y,
        });
    }
    for i in 0..2 {
        commands.push(Command::ReadTexture {
            texture: h(i),
            into: u64::from(i),
        });
    }
    Frame { commands, bytes }
}

/// The frame with each copy's target origin dropped: a seeded executor that
/// copies to the region's own place.
pub fn misplaced() -> Frame {
    let mut f = frame();
    for c in &mut f.commands {
        if let Command::CopyTexture { region, x, y, .. } = c {
            (*x, *y) = (region.x, region.y);
        }
    }
    f
}

const BLUE: [u8; 4] = [0, 0, 255, 255];
/// Copies out of and into textures whose last pass discarded them: texture 0
/// is stored green, then cleared red and discarded; texture 1 stored blue;
/// texture 2 stored blue, then cleared and discarded. A discarded texture
/// reads as zero, so the first copy (0 to 1) moves zeros into texture 1 and
/// the second (1 to 2) leaves texture 2 zero outside the region it writes.
pub fn discarded() -> Frame {
    fn h<K>(i: u32) -> Handle<K> {
        Handle::new(i, 1)
    }
    let desc = TextureDesc {
        size: Size {
            width: 8,
            height: 8,
        },
        format: Format::Rgba8Unorm,
        usage: TextureUsage::COPY_SRC | TextureUsage::COPY_DST | TextureUsage::RENDER_ATTACHMENT,
        samples: SampleCount::One,
        layers: 0,
    };
    let pass = |i: u32, colour: [u8; 4], store| {
        [
            Command::BeginRenderPass(PassDesc {
                colors: vec![ColorAttachment {
                    view: h(i),
                    resolve: None,
                    load: ColorLoad::Clear(colour.map(|v| Scalar::new(f32::from(v) / 255.))),
                    store,
                }],
                depth: None,
                reads: vec![],
                pass: 0,
            }),
            Command::EndRenderPass,
        ]
    };
    let mut commands = vec![];
    for i in 0..3 {
        commands.push(Command::CreateTexture(h(i), desc.clone()));
        commands.push(Command::CreateTextureView(h(i), h(i)));
    }
    commands.extend(pass(0, [0, 255, 0, 255], Store::Store));
    commands.extend(pass(0, [255, 0, 0, 255], Store::Discard));
    commands.extend(pass(1, BLUE, Store::Store));
    commands.extend(pass(2, BLUE, Store::Store));
    commands.extend(pass(2, [255, 255, 0, 255], Store::Discard));
    for (k, (_, region, _, x, y)) in COPIES.into_iter().enumerate() {
        commands.push(Command::CopyTexture {
            source: h(k as u32),
            region,
            target: h(k as u32 + 1),
            x,
            y,
        });
    }
    for i in 0..3 {
        commands.push(Command::ReadTexture {
            texture: h(i),
            into: u64::from(i),
        });
    }
    Frame {
        commands,
        bytes: vec![],
    }
}

/// The three textures' bytes after [`discarded`]'s copies.
pub fn discarded_expected() -> [Vec<u8>; 3] {
    let mut images = [vec![0; 256], BLUE.repeat(64), vec![0; 256]];
    for (k, (_, r, _, x, y)) in COPIES.into_iter().enumerate() {
        let (from, to) = (k, k + 1);
        let source = images[from].clone();
        for row in 0..r.height {
            for column in 0..r.width {
                let at = |x: u32, y: u32| ((y * 8 + x) * 4) as usize;
                let (s, t) = (at(r.x + column, r.y + row), at(x + column, y + row));
                images[to][t..t + 4].copy_from_slice(&source[s..s + 4]);
            }
        }
    }
    images
}
