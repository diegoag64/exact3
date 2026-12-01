//! Allocation references determine which settled views wake.
use crate::common;
use common::*;
use exact_game_2d::{Atlas, Sprite, Sprites};
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::Capabilities;

#[derive(Clone, Debug, PartialEq)]
struct Link(u32);
components! { looks: [Link], }
struct Views;
impl Game for Views {
    type Args = bool;
    fn registration() -> Registration {
        Registration::new().list(list()).list(exact_game_2d::list())
    }
    fn setup(_: &mut World, _: &bool) {}
    fn tick(_: &mut World, _: &Input, _: &bool) {}
    fn present(_: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            out.instance("world").look(Link(0));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
        if let Some(a) = v.anchor("change").or_else(|| v.anchor("tint")) {
            v.instance("sprite")
                .look(Sprite::cell(0, Vec2::splat(1.0)).tint([a.x as u8, 0, 0, 255]));
            v.instance("shared").look(Link(a.x as u32));
        }
    }
}
fn tint(v: View, x: f32) -> View {
    v.with_anchor(
        if x == 1.0 { "tint" } else { "change" },
        Rect {
            x,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        },
    )
}
struct Shared {
    kind: u32,
    world: bool,
    geometry: Option<(PipelineId, GeometryId)>,
    payload: Option<PayloadId>,
    poses: Option<PoseRange>,
}
impl Producer for Shared {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("shared");
        r.look::<Link>();
        r.payload(4);
        let g = r.geometry(&[VertexFormat::Float32x2], quad(1.0), None);
        let p = r.pipeline(
            Pipeline::new(Role::Color, "vertex", &[VertexFormat::Float32x2]).fragment("fragment"),
        );
        self.geometry = Some((p, g));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, value) in c.of::<Link>() {
            let Some(Link(n)) = value else {
                out.remove(owner, 0);
                continue;
            };
            let p = *self.payload.get_or_insert_with(|| out.payload(&[0; 4]));
            let poses = *self.poses.get_or_insert_with(|| out.poses(1));
            if *n != 0 {
                match self.kind {
                    0 => out.update_payload(p, &n.to_le_bytes()),
                    1 => out.pose(poses, 0, &at(*n as f32, 0.0)),
                    _ => out.vertices(
                        self.geometry.unwrap().1,
                        0,
                        &(*n as f32).to_le_bytes().repeat(2),
                    ),
                }
            }
            if *n != 0 || self.world {
                out.set(owner, 0, Draw::new(0).payload(p).poses(poses));
            }
        }
    }
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (p, g) = self.geometry.unwrap();
        pass.draw(Batch::new(p, g));
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
fn wakes(fault: Option<RenderFault>, kind: Option<u32>, world: bool) -> Check {
    let mut sim = Sim::new::<Views>(world, 1, Identity::default()).unwrap();
    let mut views = [
        tint(view_of(0, 256, 256), 1.0),
        tint(view_of(1, 256, 256), 1.0),
        view_of(2, 256, 256),
    ];
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    if let Some(kind) = kind {
        r.add(Shared {
            kind,
            world,
            geometry: None,
            payload: None,
            poses: None,
        });
    } else {
        r.add(Sprites::new(Atlas::flat(1, 1, &[WHITE])));
    }
    inject(&mut r, fault);
    let [a, b, c] = &mut views;
    advance(&mut r, &mut sim, &mut [a, b, c], 2);
    for v in &views {
        r.frame(&sim, v, 1.0, target(v.id().0, 1));
    }
    for changed in [0, 1] {
        ensure!(
            views.iter().all(|v| !r.wants_frame(&sim, v)),
            "views not settled"
        );
        views[changed] = tint(std::mem::take(&mut views[changed]), 2.0 + changed as f32);
        sim.view(&mut views[changed], &Settings::default());
        r.sync(&sim, &[&views[changed]]);
        for (i, v) in views.iter().enumerate() {
            let expected = i == changed || kind.is_some() && (i < 2 || world);
            ensure!(r.wants_frame(&sim, v) == expected,
                "wake mismatch: writer {changed}, view {i}, kind {kind:?}, world {world}, expected {expected}");
        }
        for v in &views {
            r.frame(&sim, v, 1.0, target(v.id().0, 1));
        }
    }
    Ok(())
}
#[test]
fn private_overlay_payloads_wake_only_their_view_in_both_directions() {
    wakes(None, None, false).unwrap();
}
#[test]
fn shared_payload_pose_and_geometry_wake_their_referencing_views() {
    for kind in 0..3 {
        for world in [false, true] {
            wakes(None, Some(kind), world).unwrap();
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_private_payload_global_wake_is_refused() {
    refused(
        wakes(Some(RenderFault::OverlayWakesAll), None, false),
        "wake mismatch",
    );
}
#[cfg(debug_assertions)]
#[test]
fn seeded_shared_payload_pose_and_geometry_sleep_is_refused() {
    for kind in 0..3 {
        for world in [false, true] {
            refused(
                wakes(Some(RenderFault::SharedAsleep), Some(kind), world),
                "wake mismatch",
            );
        }
    }
}
