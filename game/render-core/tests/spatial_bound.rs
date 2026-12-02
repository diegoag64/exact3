#![cfg(not(target_arch = "wasm32"))]
use crate::common::*;
use exact_game_core::{math::Vec3, Settings, Transform};
use exact_game_render_core::*;

#[derive(Default)]
struct BoundRing {
    rings: Rings,
    y_order: bool,
    bound: Option<BoundId>,
}

impl Producer for BoundRing {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.rings.register(r);
        r.spatial_cull(16.);
        self.bound = Some(r.bound(Vec3::splat(-0.5), Vec3::splat(0.5)));
        if self.y_order {
            r.pose_order_y(|sort, _| sort);
        }
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        self.rings.sync(changes, out);
        for (owner, value) in changes.of::<Ring>() {
            if value.is_some() {
                if self.y_order {
                    let p = out.record(owner, 0).unwrap().payload.unwrap();
                    out.set(owner, 0, Draw::new(0).ordered_by_pose(true).payload(p));
                }
                out.bound_part(owner, 0, self.bound);
            }
        }
    }
    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        self.rings.report(view, out);
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.rings.draw(role, pass);
    }
}

fn follows(y_order: bool) -> Check {
    let Some(mut gpu) = device::open("bound follows translation") else {
        return Ok(());
    };
    device::attach(&mut gpu, 0, [256, 256])?;
    let mut r = Renderer::new(Default::default(), 1, 1);
    r.add(BoundRing {
        y_order,
        ..Default::default()
    });
    let (mut sim, mut view) = (stage(1), view(256, 256));
    let e = actor(&sim, 0);
    sim.edit(|w| {
        w.require_mut::<Transform>(e).0.translation.x = 64.;
        let mut a = w.require_mut::<Actor>(e);
        a.lit = 1;
        a.step = -Vec3::X * 64.;
        a.until = 1;
    });
    r.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    r.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let clipped = device::draw(&mut gpu, r.frame(&sim, &view, 1., target(0, 1)), 0)?;
    r.keep_all(true);
    let kept = device::draw(&mut gpu, r.frame(&sim, &view, 1., target(0, 1)), 0)?;
    ensure!(
        kept.contains(&MAGENTA),
        "the reference must draw the moved ring"
    );
    ensure!(clipped == kept, "the bound stayed outside after an X move");
    Ok(())
}
#[test]
fn bound_follows_an_unordered_draw() {
    follows(false).unwrap();
}
#[test]
fn bound_follows_a_y_ordered_draw() {
    follows(true).unwrap();
}
