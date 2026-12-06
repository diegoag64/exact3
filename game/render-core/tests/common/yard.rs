//! A yard of props, and the producers that draw them: test doubles that draw
//! through the parts of the capability interface sprites do not use. A ground is
//! shaded from an earlier pass's depth texture; a blocker is drawn into depth
//! alone; a pane is opaque or blended by its alpha, each through its own
//! pipeline; a strip bends at a joint between two poses of its producer's own.

use super::quad;
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_render_core::*;

/// One prop: what it is drawn as, its colour, and how far a strip bends.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Prop {
    /// 0: a ground. 1: a blocker. 2: a pane. 3: a strip. 4: the fixture's prop.
    pub kind: u32,
    /// Red, green, blue and alpha, a byte each from the lowest.
    pub rgba: u32,
    pub degrees: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ground;
#[derive(Clone, Debug, PartialEq)]
pub struct Blocker;
#[derive(Clone, Debug, PartialEq)]
pub struct Pane(pub [u8; 4]);
#[derive(Clone, Debug, PartialEq)]
pub struct Bend(pub f32);

components! {
    saved: [Prop],
    looks: [Ground, Blocker, Pane, Bend],
}

/// A game with no rules: a check spawns props and changes them between ticks.
pub struct Yard;

impl Game for Yard {
    type Args = ();

    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_mesh::list())
            .list(exact_game_render_core::list())
    }

    fn setup(_: &mut World, _: &()) {}

    fn tick(_: &mut World, _: &Input, _: &()) {}

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Prop>(w, |_, prop, out| {
            match prop.kind {
                0 => out.look(Ground),
                1 => out.look(Blocker),
                2 => out.look(Pane(prop.rgba.to_le_bytes())),
                3 => out.look(Bend(prop.degrees)),
                _ => out.look(exact_game_mesh::Mesh {
                    model: exact_game_drift::PROP,
                    tint: [255; 4],
                }),
            };
        });
    }

    /// A camera at the origin that shows 16 units of height: 16 pixels a unit on
    /// a view 256 pixels high.
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

pub fn yard() -> Sim {
    Sim::new::<Yard>((), 1, Identity::default()).expect("the yard registers")
}

/// Adds a prop of a kind at a pose, between ticks.
pub fn prop(sim: &mut Sim, kind: u32, rgba: [u8; 4], pose: Pose) -> Entity {
    let prop = Prop {
        kind,
        rgba: u32::from_le_bytes(rgba),
        degrees: 0.0,
    };
    sim.edit(|w| w.spawn((prop, Transform(pose))))
}

/// The pixel a world point lands on in the yard's view, 256 pixels square.
pub fn yard_pixel(x: f32, y: f32) -> [f32; 2] {
    [128.0 + 16.0 * x, 128.0 - 16.0 * y]
}

const FLAT: [VertexFormat; 1] = [VertexFormat::Float32x2];

/// The rectangle a unit quad at a pose covers on a view.
fn covered(view: &ViewMath, pose: &Pose) -> Option<([f32; 4], f32)> {
    let corner = |x: f32, y: f32| view.project(pose.transform(Vec3::new(x, y, 0.0)));
    let ([left, bottom, depth], [right, top, _]) = (corner(-0.5, -0.5)?, corner(0.5, 0.5)?);
    Some(([left, top, right, bottom], depth))
}

/// What a lit ground and a shaded ground are drawn as.
pub const LIT: [u8; 4] = [204, 204, 204, 255];
pub const SHADED: [u8; 4] = [51, 51, 51, 255];

/// Draws each [`Ground`] as a unit quad at its owner's pose, dark where the depth
/// texture `shade` holds something nearer its camera than the ground.
#[derive(Default)]
pub struct Grounds(Option<(PipelineId, GeometryId)>);

impl Producer for Grounds {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("grounds");
        r.look::<Ground>();
        r.shader(
            r#"@group(2) @binding(0) var ground_shade: texture_depth_2d;
struct GroundOut {
    @builtin(position) position: vec4f,
    @location(0) world: vec3f,
}
@vertex
fn ground_vertex(@location(0) corner: vec2f, @builtin(instance_index) instance: u32) -> GroundOut {
    var out: GroundOut;
    out.world = exact_world(exact_pose(exact_record(instance).pose), vec3f(corner, 0.0));
    out.position = exact_clip(out.world);
    return out;
}
@fragment
fn ground_fragment(in: GroundOut) -> @location(0) vec4f {
    // Where the ground is in the texture, through the camera that drew it.
    let there = exact_globals.reads[0] * vec4f(in.world, 1.0);
    let uv = vec2f(there.x * 0.5 + 0.5, 0.5 - there.y * 0.5);
    var shade = 0.8;
    if (all(uv >= vec2f(0.0)) && all(uv < vec2f(1.0))) {
        let texel = vec2i(uv * vec2f(textureDimensions(ground_shade)));
        if (textureLoad(ground_shade, texel, 0) > there.z + 0.0001) {
            shade = 0.2;
        }
    }
    return vec4f(shade, shade, shade, 1.0);
}
"#,
        );
        let quad = r.geometry(&FLAT, quad(0.5), None);
        let pipeline = Pipeline::new(Role::Color, "ground_vertex", &FLAT)
            .fragment("ground_fragment")
            .samples(0, "shade", Sampled::Depth);
        self.0 = Some((r.pipeline(pipeline), quad));
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, ground) in changes.of::<Ground>() {
            match ground {
                Some(_) => out.set(owner, 0, Draw::new(0)),
                None => drop(out.remove(owner, 0)),
            }
        }
    }

    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (pipeline, quad) = self.0.expect("a registered producer");
        pass.draw(Batch::new(pipeline, quad));
    }

    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        out.each(|posed| {
            let (rect, depth) = covered(view, &posed.pose)?;
            Some(Placed::new(rect, depth).tint(LIT))
        });
    }
}

/// Draws each [`Blocker`] as a unit quad into depth, and into no colour pass.
#[derive(Default)]
pub struct Blockers(Option<(PipelineId, GeometryId)>);

impl Producer for Blockers {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("blockers");
        r.look::<Blocker>();
        r.shader(
            r#"@vertex
fn blocker_vertex(@location(0) corner: vec2f, @builtin(instance_index) instance: u32)
    -> @builtin(position) vec4f {
    let pose = exact_pose(exact_record(instance).pose);
    return exact_clip(exact_world(pose, vec3f(corner, 0.0)));
}
"#,
        );
        let quad = r.geometry(&FLAT, quad(0.5), None);
        let pipeline = Pipeline::new(Role::DepthOnly, "blocker_vertex", &FLAT);
        self.0 = Some((r.pipeline(pipeline), quad));
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, blocker) in changes.of::<Blocker>() {
            match blocker {
                Some(_) => out.set(owner, 0, Draw::new(0)),
                None => drop(out.remove(owner, 0)),
            }
        }
    }

    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (pipeline, quad) = self.0.expect("a registered producer");
        pass.draw(Batch::new(pipeline, quad));
    }

    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

/// Draws each [`Pane`] as a unit quad of its colour: the opaque ones through one
/// pipeline, then the others, blended by their alpha, through another.
#[derive(Default)]
pub struct Panes(
    Option<([PipelineId; 2], GeometryId)>,
    &'static [&'static str],
);

impl Panes {
    pub fn in_passes(names: &'static [&'static str]) -> Self {
        Self(None, names)
    }
}

/// The sort keys of the blended panes start here; the opaque ones are below.
const BLENDED: u64 = 1 << 32;

impl Producer for Panes {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("panes");
        r.passes(self.1);
        r.look::<Pane>();
        r.shader(
            r#"struct PaneOut {
    @builtin(position) position: vec4f,
    @location(0) colour: vec4f,
}
@vertex
fn pane_vertex(@location(0) corner: vec2f, @builtin(instance_index) instance: u32) -> PaneOut {
    let record = exact_record(instance);
    var out: PaneOut;
    out.position = exact_clip(exact_world(exact_pose(record.pose), vec3f(corner, 0.0)));
    out.colour = unpack4x8unorm(record.word0);
    return out;
}
@fragment
fn pane_fragment(in: PaneOut) -> @location(0) vec4f {
    return in.colour;
}
"#,
        );
        let quad = r.geometry(&FLAT, quad(0.5), None);
        let pipeline =
            || Pipeline::new(Role::Color, "pane_vertex", &FLAT).fragment("pane_fragment");
        let blended = pipeline().blend(Blend::Alpha).depth_write(false);
        self.0 = Some(([r.pipeline(pipeline()), r.pipeline(blended)], quad));
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, pane) in changes.of::<Pane>() {
            let Some(Pane(rgba)) = pane else {
                out.remove(owner, 0);
                continue;
            };
            let sort = if rgba[3] < 255 { BLENDED } else { 0 };
            let colour = u32::from_le_bytes(*rgba);
            out.set(owner, 0, Draw::new(sort).words([colour, 0]));
        }
    }

    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let ([opaque, blended], quad) = self.0.expect("a registered producer");
        pass.draw(Batch::new(opaque, quad).keys(0..BLENDED));
        pass.draw(Batch::new(blended, quad).keys(BLENDED..BLENDED * 2));
    }

    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        out.each(|posed| {
            let (rect, depth) = covered(view, &posed.pose)?;
            Some(Placed::new(rect, depth).tint(posed.record.words[0].to_le_bytes()))
        });
    }
}

/// The colour of a strip.
pub const STRIP: [u8; 4] = [255, 128, 0, 255];
/// A strip is this wide, and each of its two segments this long.
pub const STRIP_SIZE: [f32; 2] = [0.5, 2.0];

/// Draws each [`Bend`] as a strip of two segments along y. The lower hangs on the
/// first pose of a run of two the producer holds, the upper on the second, which
/// is at the joint between them and turned by the bend.
#[derive(Default)]
pub struct Strips(Option<(PipelineId, GeometryId)>);

/// The second bone of a strip bent by `degrees`.
pub fn joint(degrees: f32) -> Pose {
    Pose {
        translation: Vec3::new(0.0, STRIP_SIZE[1], 0.0),
        rotation: Quat::from_axis_angle(Vec3::Z, degrees.to_radians()),
        ..Pose::IDENTITY
    }
}

impl Producer for Strips {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("strips");
        r.look::<Bend>();
        r.shader(
            r#"@vertex
fn strip_vertex(@location(0) at: vec2f, @location(1) bone: u32,
    @builtin(instance_index) instance: u32) -> @builtin(position) vec4f {
    let record = exact_record(instance);
    let hung = exact_world(exact_pose(record.word0 + bone), vec3f(at, 0.0));
    return exact_clip(exact_world(exact_pose(record.pose), hung));
}
@fragment
fn strip_fragment() -> @location(0) vec4f {
    return vec4f(1.0, 128.0 / 255.0, 0.0, 1.0);
}
"#,
        );
        // Each segment is a quad from its bone's origin up, and names its bone.
        let [half, length] = [STRIP_SIZE[0] * 0.5, STRIP_SIZE[1]];
        let corners = [[-half, 0.0], [half, 0.0], [half, length], [-half, length]];
        let mut vertices = Vec::new();
        for bone in 0..2u32 {
            for [x, y] in corners {
                vertices.extend([x, y].iter().flat_map(|f| f.to_le_bytes()));
                vertices.extend(bone.to_le_bytes());
            }
        }
        let indices = vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];
        let layout = [VertexFormat::Float32x2, VertexFormat::Uint32];
        let strip = r.geometry(&layout, vertices, Some(indices));
        let pipeline = Pipeline::new(Role::Color, "strip_vertex", &layout);
        self.0 = Some((r.pipeline(pipeline.fragment("strip_fragment")), strip));
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, bend) in changes.of::<Bend>() {
            let held = out.record(owner, 0).and_then(|record| record.poses);
            let Some(Bend(degrees)) = bend else {
                out.remove(owner, 0);
                if let Some(bones) = held {
                    out.free_poses(bones);
                }
                continue;
            };
            // The first bone is never written: it holds the identity.
            let bones = held.unwrap_or_else(|| out.poses(2));
            out.pose(bones, 1, &joint(*degrees));
            let draw = Draw::new(0).words([bones.slot(), 0]).poses(bones);
            out.set(owner, 0, draw);
        }
    }

    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (pipeline, strip) = self.0.expect("a registered producer");
        pass.draw(Batch::new(pipeline, strip));
    }

    /// The rectangle around both segments, each where its bone puts it.
    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        out.each(|posed| {
            let [half, length] = [STRIP_SIZE[0] * 0.5, STRIP_SIZE[1]];
            let mut rect = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for bone in 0..2 {
                for (x, y) in [(-half, 0.0), (half, 0.0), (half, length), (-half, length)] {
                    let hung = posed.bone(bone).transform(Vec3::new(x, y, 0.0));
                    let [x, y, _] = view.project(posed.pose.transform(hung))?;
                    rect = [
                        rect[0].min(x),
                        rect[1].min(y),
                        rect[2].max(x),
                        rect[3].max(y),
                    ];
                }
            }
            let depth = view.project(posed.pose.translation)?[2];
            Some(Placed::new(rect, depth).tint(STRIP))
        });
    }
}
