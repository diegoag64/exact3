//! What the acceptance checks share: a scripted game, a renderer of sprites, and a
//! host that validates every frame as the device would.
#![allow(dead_code)]

#[cfg(not(target_arch = "wasm32"))]
pub mod device;
pub mod motion;
pub mod yard;

use exact_game_2d::Sprite;
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::{
    Capabilities, Command, Device, Frame, Handle, PresentTarget, Recorder, ReplyBody,
    Size as Extent, SubmissionId, SurfaceId, TextureDesc, TextureUsage,
};

pub type Check = Result<(), String>;

#[allow(unused_macros)]
macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        let holds: bool = $cond;
        if !holds {
            return Err(format!($($why)+));
        }
    };
}
#[allow(unused_imports)]
pub(crate) use ensure;

#[track_caller]
pub fn refused(check: Check, why: &str) {
    let found = check.expect_err("the check passed a seeded failure");
    assert!(
        found.contains(why),
        "refused, but not because {why:?}: {found}"
    );
}

pub fn inject(_renderer: &mut Renderer, _fault: Option<RenderFault>) {
    #[cfg(debug_assertions)]
    if let Some(fault) = _fault {
        _renderer.inject(fault);
    }
}

/// One actor of the scripted game: what it does at which ticks, and how it looks.
/// Ticks are counted from one: the first tick run is tick 1.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Actor {
    /// Added to its translation at each tick up to and including `until`.
    pub step: Vec3,
    pub until: u64,
    /// The tick it is teleported to `to`. Zero: never.
    pub jump: u64,
    pub to: Vec3,
    /// Not zero: its sprite is white, not grey.
    pub lit: u32,
    /// Not zero: it has a halo, a look instance drawn at its place. Two: the halo
    /// has no place. Three: the halo is beneath every sprite. Four: the halo is on
    /// its sprite's layer, and the sprite's key sorts it after the halo.
    pub halo: u32,
    /// Its sprite's layer.
    pub layer: i32,
}

/// A mark on a lit actor, which no sprite draws: a second producer does.
#[derive(Clone, Debug, PartialEq)]
pub struct Ring;

components! {
    saved: [Actor],
    looks: [Ring],
}

pub const MAGENTA: [u8; 4] = [255, 0, 255, 255];

/// A second producer: it draws each [`Ring`] as a magenta quad a quarter of a
/// unit square. Every ring names one payload, the colour.
#[derive(Default)]
pub struct Rings {
    drawn: Option<(PipelineId, GeometryId)>,
    colour: Option<PayloadId>,
}

/// The corners of a quad as two triangles, a unit from its centre.
pub const QUAD: [[f32; 2]; 6] = [
    [-1.0, -1.0],
    [1.0, -1.0],
    [1.0, 1.0],
    [-1.0, -1.0],
    [1.0, 1.0],
    [-1.0, 1.0],
];

/// The bytes of [`QUAD`], scaled.
pub fn quad(scale: f32) -> Vec<u8> {
    let floats = QUAD.iter().flatten().map(|f| f * scale);
    floats.flat_map(f32::to_le_bytes).collect()
}

impl Producer for Rings {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("rings");
        r.look::<Ring>();
        r.payload(16);
        r.shader(
            r#"@group(1) @binding(0) var<storage, read> ring_colours: array<vec4f>;
struct RingOut {
    @builtin(position) position: vec4f,
    @location(0) colour: vec4f,
}
@vertex
fn ring_vertex(@location(0) corner: vec2f, @builtin(instance_index) instance: u32) -> RingOut {
    let record = exact_record(instance);
    var out: RingOut;
    out.position = exact_clip(exact_world(exact_pose(record.pose), vec3f(corner, 0.0)));
    out.colour = ring_colours[record.payload];
    return out;
}
@fragment
fn ring_fragment(in: RingOut) -> @location(0) vec4f {
    return in.colour;
}
"#,
        );
        let layout = [VertexFormat::Float32x2];
        let quad = r.geometry(&layout, quad(0.125), None);
        let pipeline = Pipeline::new(Role::Color, "ring_vertex", &layout);
        self.drawn = Some((r.pipeline(pipeline.fragment("ring_fragment")), quad));
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, ring) in changes.of::<Ring>() {
            if ring.is_none() {
                out.remove(owner, 0);
                continue;
            }
            let colour = [1.0f32, 0.0, 1.0, 1.0].map(f32::to_le_bytes).concat();
            let colour = *self.colour.get_or_insert_with(|| out.payload(&colour));
            out.set(owner, 0, Draw::new(0).payload(colour));
        }
    }

    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (pipeline, quad) = self.drawn.expect("a registered producer");
        pass.draw(Batch::new(pipeline, quad));
    }

    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        out.each(|posed| {
            let corner = |x: f32, y: f32| view.project(posed.pose.transform(Vec3::new(x, y, 0.0)));
            let ([left, bottom, depth], [right, top, _]) =
                (corner(-0.125, -0.125)?, corner(0.125, 0.125)?);
            Some(Placed::new([left, top, right, bottom], depth).tint(MAGENTA))
        });
    }
}

pub const GREY: [u8; 4] = [128, 128, 128, 255];
pub const WHITE: [u8; 4] = [255; 4];

/// A game whose actors do what their components say, so a check states exactly
/// what moved in which tick.
pub struct Stage;

impl Game for Stage {
    type Args = u32;

    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }

    /// Actors on a grid 32 wide, a unit apart, from the origin.
    fn setup(w: &mut World, actors: &u32) {
        for i in 0..*actors {
            let actor = Actor {
                step: Vec3::ZERO,
                until: 0,
                jump: 0,
                to: Vec3::ZERO,
                lit: 0,
                halo: 0,
                layer: 0,
            };
            w.spawn((actor, Transform(at((i % 32) as f32, (i / 32) as f32))));
        }
    }

    fn tick(w: &mut World, _: &Input, _: &u32) {
        let now = w.tick().0 + 1;
        let mut jumped = Vec::new();
        let mut actors = w.query::<(&Actor, &mut Transform)>();
        for (entity, (actor, mut transform)) in actors.iter() {
            if now <= actor.until {
                transform.0.translation += actor.step;
            }
            if now == actor.jump {
                transform.0.translation = actor.to;
                jumped.push(entity);
            }
        }
        drop(actors);
        for entity in jumped {
            w.teleport(entity);
        }
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Actor>(w, |entity, actor, out| {
            out.look(
                Sprite::cell(4, Vec2::splat(0.5))
                    .tint(if actor.lit != 0 { WHITE } else { GREY })
                    .layer(actor.layer as i16)
                    .order(exact_game_2d::Order::Key((actor.halo == 4).into())),
            );
            if actor.lit != 0 {
                out.look(Ring);
            }
            if actor.halo != 0 {
                let halo = Sprite::cell(3, Vec2::splat(0.25))
                    .tint(WHITE)
                    .layer(match actor.halo {
                        3 => -5,
                        4 => actor.layer as i16,
                        _ => 1,
                    });
                let halo = out.instance("halo").look(halo);
                if actor.halo != 2 {
                    halo.look(Place(w.require::<Transform>(entity).0));
                }
            }
        });
    }

    /// A camera at the origin that shows 64 units of height: four pixels a unit
    /// on a view 256 pixels high. A view with a `dolly` anchor has another: it
    /// looks through a quarter-turn perspective lens from the anchor's `y` units
    /// back, and moves the anchor's `x` units along x each tick. A view with a
    /// `crowd` anchor has an overlay: a mark over each of the first `x` actors,
    /// white over a lit one.
    fn view(w: &Read, v: &mut ViewTick) {
        if let Some(crowd) = v.anchor("crowd") {
            let mut actors = w.query::<(&Actor, &Transform)>();
            for (entity, (actor, transform)) in actors.iter() {
                if entity.index < crowd.x as u32 {
                    let mark = Sprite::cell(4, Vec2::splat(0.25))
                        .tint(if actor.lit != 0 { WHITE } else { GREY })
                        .layer(2);
                    v.instance(&entity.index)
                        .look(mark)
                        .look(Place(transform.0));
                }
            }
        }
        let camera = match v.anchor("dolly") {
            Some(dolly) => {
                let along = dolly.x * w.tick().0 as f32;
                let pose = Pose {
                    translation: Vec3::new(along, 0.0, dolly.y),
                    ..Pose::IDENTITY
                };
                Camera::new(pose, Lens::perspective(core::f32::consts::FRAC_PI_2, 0.1))
            }
            None => Camera::new(Pose::IDENTITY, Lens::orthographic(64.0)),
        };
        v.camera(camera);
    }
}

pub fn at(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.0),
        ..Pose::IDENTITY
    }
}

pub fn stage(actors: u32) -> Sim {
    Sim::new::<Stage>(actors, 1, Identity::default()).expect("the stage registers")
}

/// The actor at an index.
pub fn actor(sim: &Sim, index: u32) -> Entity {
    let mut found = None;
    sim.world().query::<&Actor>().for_each_entity(|entity, _| {
        if entity.index == index {
            found = Some(entity);
        }
    });
    found.expect("an actor at the index")
}

/// Changes one actor between ticks.
pub fn direct(sim: &mut Sim, index: u32, change: impl FnOnce(&mut Actor)) {
    let entity = actor(sim, index);
    sim.edit(|w| change(&mut w.require_mut::<Actor>(entity)));
}

/// A renderer of the fixture's producers: sprites from its atlas, and its meshes.
pub fn renderer(fault: Option<RenderFault>) -> Renderer {
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(exact_game_drift::sprites());
    renderer.add(exact_game_drift::meshes());
    inject(&mut renderer, fault);
    renderer
}

/// A view of a size in pixels, a pixel a point.
pub fn view(width: u32, height: u32) -> View {
    let size = Size {
        width: width as f32,
        height: height as f32,
    };
    View::new(ViewId(0), size, 1.0)
}

/// The centre of a rectangle a report gives.
pub fn centre(seen: &Seen) -> [f32; 2] {
    let [left, top, right, bottom] = seen.placed.rect;
    [(left + right) * 0.5, (top + bottom) * 0.5]
}

/// What a report says of an entity's records.
pub fn of(report: &LookReport, entity: Entity) -> Vec<&Seen> {
    let seen = report.seen.iter();
    seen.filter(|seen| seen.owner == Owner::Entity(entity))
        .collect()
}

/// FNV-1a, for a digest a check pins.
pub fn digest(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ *byte as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The target a host makes for a view: surface `n`, drawn through texture `n`.
pub fn target(n: u32, generation: u32) -> PresentTarget {
    PresentTarget::Surface {
        surface: SurfaceId(n),
        texture: Handle::new(n, generation),
    }
}

/// The frame in which a host makes the texture of [`target`] `n`.
pub fn make_target(n: u32, generation: u32, [width, height]: [u32; 2]) -> Frame {
    let desc = TextureDesc {
        size: Extent { width, height },
        format: TARGET_FORMAT,
        usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
        samples: exact_gpu_device::SampleCount::One,
        layers: 0,
    };
    Frame {
        commands: vec![Command::CreateTexture(Handle::new(n, generation), desc)],
        bytes: Vec::new(),
    }
}

/// A host with no GPU: it validates each frame as a device does, and refuses what
/// a device would.
pub struct Host(pub Recorder);

impl Host {
    /// A host with targets `0..sizes.len()`, of those sizes.
    pub fn new(sizes: &[[u32; 2]]) -> Host {
        let mut host = Host(Recorder::new(1, Capabilities::default()));
        for (n, size) in sizes.iter().enumerate() {
            host.0.attach(SurfaceId(n as u32));
            host.submit(&make_target(n as u32, 1, *size)).unwrap();
        }
        host
    }

    pub fn submit(&mut self, frame: &Frame) -> Check {
        self.0.submit(SubmissionId(1), frame);
        for reply in self.0.poll() {
            if let ReplyBody::Refused(refusal) = reply.body {
                return Err(format!(
                    "the device refuses command {}: {}",
                    refusal.command_index, refusal.reason
                ));
            }
        }
        Ok(())
    }
}

/// The bytes a frame writes into buffers.
pub fn written(frame: &Frame) -> u64 {
    let lengths = frame.commands.iter().map(|command| match command {
        Command::WriteBuffer { bytes, .. } => bytes.length as u64,
        _ => 0,
    });
    lengths.sum()
}

/// Advances the simulation and its views, as a host does.
pub fn advance(renderer: &mut Renderer, sim: &mut Sim, views: &mut [&mut View], n: u64) {
    renderer.advance(sim, views, n, &Settings::default());
}

/// A view of a size in pixels, a pixel a point, with an id.
pub fn view_of(id: u32, width: u32, height: u32) -> View {
    let size = Size {
        width: width as f32,
        height: height as f32,
    };
    View::new(ViewId(id), size, 1.0)
}

/// The bytes of one pass's uniforms, which every frame writes.
pub const GLOBALS: u64 = 80 + 64 * exact_game_render_core::MAX_READS as u64;
