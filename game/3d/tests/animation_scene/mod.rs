#![allow(dead_code)]
use exact_game_3d::{Animate, AnimationState, ModelAssets, ModelLook, Shadows, Solids, Sun};
use exact_game_asset::{Cells, Entry, Kind, Model, Place, Sampling, Shelf, START};
use exact_game_clips::{Clip, ClipId, FrameClips, Library, Mode, Playback, Playing};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_post::{Grade, Post, ToneCurve, ToneMap, ViewPost};
use exact_game_render_core::{Renderer, TARGET_FORMAT};
use exact_gpu_device::{
    Command, Frame, Handle, PresentTarget, SampleCount, TextureDesc, TextureUsage,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Args {
    pub count: u32,
    pub playing: u32,
    pub shadows: bool,
}
components! { resources: [Args] }
pub struct Scene;
impl Game for Scene {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_clips::list())
            .list(exact_game_3d::list())
            .list(exact_game_3d::animation_list())
    }
    fn setup(w: &mut World, args: &Args) {
        w.insert_resource(*args);
        w.insert_resource(
            Library::new(vec![Clip::build("turn", 1).finish().unwrap()], vec![]).unwrap(),
        );
        for i in 0..args.count {
            let entity = w.spawn(Transform(Pose::IDENTITY));
            let mut playing = Playing::new(ClipId::of("turn"), Mode::Once);
            if i >= args.playing {
                playing.set_rate(0);
            }
            w.insert(entity, playing);
        }
    }
    fn tick(w: &mut World, _: &Input, _: &Args) {
        exact_game_clips::advance_into(w, &mut Vec::new());
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let args = *w.resource::<Args>();
        let library = w.resource::<Library>();
        p.global(|out| {
            out.instance("sun")
                .look(Sun::new(Vec3::new(-0.7, -0.3, -1.0), 1000.0).shadows(args.shadows));
            if args.shadows {
                out.instance("receiver").look(exact_game_3d::Solid::new(
                    exact_game_3d::ShapeId(0),
                    exact_game_3d::MaterialId(0),
                ));
            }
        });
        p.each::<Playing>(w, |_, playing, out| {
            let clocks = FrameClips::read(&library, Playback::Playing(playing));
            out.look(ModelLook::of(Model(1)))
                .look(Animate::from(&clocks));
        });
    }
    fn view(_: &Read, view: &mut ViewTick) {
        view.camera(Camera::new(
            Pose {
                translation: Vec3::new(0.0, 0.0, 5.0),
                ..Pose::IDENTITY
            },
            Lens::orthographic(3.0),
        ));
        view.post(Grade {
            exposure: -8.0,
            ..Grade::default()
        });
        view.post(ToneMap {
            curve: ToneCurve::Filmic,
        });
    }
}

pub fn record() -> Vec<u8> {
    unhex(include_str!("../arm.hex"))
}
pub fn unhex(text: &str) -> Vec<u8> {
    text.split_whitespace()
        .flat_map(|line| {
            (0..line.len())
                .step_by(2)
                .map(move |i| u8::from_str_radix(&line[i..i + 2], 16).unwrap())
        })
        .collect()
}
pub fn setup(
    args: Args,
    bytes: Vec<u8>,
    animate: bool,
) -> (Sim, View, Renderer, Option<AnimationState>) {
    let (sim, view, renderer, state, refusal) = setup_refused(args, bytes, animate);
    assert!(refusal.is_none(), "{refusal:?}");
    (sim, view, renderer, state)
}

pub fn setup_refused(
    args: Args,
    bytes: Vec<u8>,
    animate: bool,
) -> (
    Sim,
    View,
    Renderer,
    Option<AnimationState>,
    Option<exact_game_asset::Missed>,
) {
    let (mut r, state, refusal) = renderer(args, bytes, animate, args.count.max(1), 128);
    let mut sim = Sim::new::<Scene>(args, 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 96.0,
            height: 64.0,
        },
        1.0,
    )
    .lit();
    r.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    r.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    (sim, view, r, state, refusal)
}

pub fn renderer(
    args: Args,
    bytes: Vec<u8>,
    animate: bool,
    capacity: u32,
    rows: u32,
) -> (
    Renderer,
    Option<AnimationState>,
    Option<exact_game_asset::Missed>,
) {
    renderer_many(args, vec![(1, bytes)], animate, capacity, rows)
}

pub fn renderer_many(
    args: Args,
    records: Vec<(u64, Vec<u8>)>,
    animate: bool,
    capacity: u32,
    rows: u32,
) -> (
    Renderer,
    Option<AnimationState>,
    Option<exact_game_asset::Missed>,
) {
    renderer_options::<false, false>(args, records, animate, capacity, rows)
}

pub fn renderer_options<const LAMPS: bool, const SOCKETS: bool>(
    args: Args,
    records: Vec<(u64, Vec<u8>)>,
    animate: bool,
    capacity: u32,
    rows: u32,
) -> (
    Renderer,
    Option<AnimationState>,
    Option<exact_game_asset::Missed>,
) {
    renderer_for::<LAMPS, SOCKETS>(args, records, animate, capacity, rows, false)
}

pub fn renderer_for<const LAMPS: bool, const SOCKETS: bool>(
    args: Args,
    records: Vec<(u64, Vec<u8>)>,
    animate: bool,
    capacity: u32,
    rows: u32,
    cull: bool,
) -> (
    Renderer,
    Option<AnimationState>,
    Option<exact_game_asset::Missed>,
) {
    let entries: Vec<_> = records
        .iter()
        .map(|(handle, bytes)| entry(*handle, bytes))
        .collect();
    let catalogue = exact_game_asset::catalogue::write(256, [0; 2], &entries, &[]);
    let assets = ModelAssets::new(Shelf::default(), &catalogue).unwrap();
    let mut solids = Solids::new();
    if cull {
        solids.cull();
    }
    if LAMPS && !SOCKETS {
        solids.lamps();
    }
    if args.shadows {
        solids.shape(exact_game_3d::Shape {
            vertices: [(-2.0, -1.4), (2.0, -1.4), (2.0, 1.4), (-2.0, 1.4)]
                .map(|(x, y)| exact_game_3d::Vertex::new(Vec3::new(x, y, -0.5), Vec3::Z))
                .to_vec(),
            indices: vec![0, 1, 2, 0, 2, 3],
        });
        solids.material(exact_game_3d::Material::new([0.5; 3]));
        solids.shadows(Shadows::new().size(64).cascades(1).distance(10.0));
    }
    let mut r = Renderer::new(Default::default(), 1, 1);
    let (state, refusal) = if animate {
        let (mut solids, state) = if SOCKETS {
            solids.socket_models(assets, capacity, rows)
        } else {
            solids.animated_models(assets, capacity, rows)
        }
        .unwrap();
        if LAMPS && SOCKETS {
            solids.socket_lamps();
        }
        r.add(solids);
        r.add(Post::builtins().lit());
        let mut arrival = state.assets().group("start", 65536).unwrap();
        let refusal = entries
            .iter()
            .zip(&records)
            .find_map(|(entry, (_, bytes))| arrival.record(entry.digest, bytes.clone()).err());
        if refusal.is_none() {
            while !arrival.step(&mut r).unwrap() {}
        }
        (Some(state), refusal)
    } else {
        solids.models(assets.clone());
        r.add(solids);
        r.add(Post::builtins().lit());
        let mut arrival = assets.group("start", 65536).unwrap();
        let refusal = entries
            .iter()
            .zip(&records)
            .find_map(|(entry, (_, bytes))| arrival.record(entry.digest, bytes.clone()).err());
        if refusal.is_none() {
            while !arrival.step(&mut r).unwrap() {}
        }
        (None, refusal)
    };
    (r, state, refusal)
}

pub fn entry(handle: u64, bytes: &[u8]) -> Entry {
    let geometry = if bytes[5] == 2 {
        let len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        &bytes[40..40 + len]
    } else {
        bytes
    };
    let n = exact_game_asset::model::ModelRecord::read(geometry)
        .unwrap()
        .counts();
    let mut h = data::Hasher::new();
    h.bytes(bytes);
    let digest = h.finish();
    Entry {
        handle,
        digest,
        group: START,
        bytes: bytes.len() as u32,
        kind: Kind::Model,
        place: Place::Unplaced,
        sampling: Sampling::Nearest,
        border: 0,
        layer: 0,
        origin: [0; 2],
        size: [n[0], n[1]],
        cells: Cells::Grid([n[2], n[3]]),
        keepers: 0,
    }
}

pub fn frame(sim: &Sim, view: &View, r: &mut Renderer, phase: f32, create: bool) -> Frame {
    let target = Handle::new(0, 1);
    let mut f = r.frame(sim, view, phase, PresentTarget::SharedTexture(target));
    if create {
        f.commands.insert(
            0,
            Command::CreateTexture(
                target,
                TextureDesc {
                    size: exact_gpu_device::Size {
                        width: 96,
                        height: 64,
                    },
                    format: TARGET_FORMAT,
                    usage: TextureUsage::RENDER_ATTACHMENT
                        | TextureUsage::COPY_SRC
                        | TextureUsage::TEXTURE_BINDING,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
        );
    }
    f.commands.push(Command::ReadTexture {
        texture: target,
        into: 1,
    });
    f
}

pub fn frames() -> Vec<Frame> {
    let (sim, view, mut r, _) = setup(
        Args {
            count: 1,
            playing: 1,
            shadows: true,
        },
        record(),
        true,
    );
    vec![
        frame(&sim, &view, &mut r, 0.0, true),
        frame(&sim, &view, &mut r, 0.5, false),
    ]
}

/// A full frame with 64 playing characters of 64 palette entries each.
pub fn benchmark(loops: u32) -> u32 {
    let (sim, view, mut r, _) = setup(
        Args {
            count: 64,
            playing: 64,
            shadows: false,
        },
        unhex(include_str!("../crowd.hex")),
        true,
    );
    frame(&sim, &view, &mut r, 0.0, true);
    let mut bytes = 0u32;
    for n in 0..loops {
        bytes = bytes.wrapping_add(
            std::hint::black_box(frame(&sim, &view, &mut r, (n % 100) as f32 / 100.0, false))
                .bytes
                .len() as u32,
        );
    }
    bytes
}
