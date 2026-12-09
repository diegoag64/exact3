//! What is seen and heard: the field under a sun and a sky, the player, the
//! crates and the beacon as lit solids, the listener at the player, the wind,
//! the count the HUD reads, and the camera that follows the player.

use crate::host::{BALL, CAPSULE, CLAY, CUBE, GLASS, GRID, GROUND, WIND, WOOD};
use crate::{Beacon, Crate, Lit, Rules, Seeded, Walker, GLOW_TICKS};
use exact_game_3d::{Environment, Fill, Glow, Solid, Sun};
use exact_game_audio::{Listener, Voice};
use exact_game_camera::Follow;
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_post::{Grade, ToneCurve, ToneMap, ViewPost};
use exact_game_render_core::Place;

/// The count of beacons lit, which the page's HUD reads.
pub const BEACONS: Publication<Lit> = Publication::named("beacons");

/// A lit beacon's emission at full, in candela a square metre: about twice the
/// brightest sunlit surface under the view's exposure.
pub const GLOW: [f32; 3] = [60_000.0; 3];

/// A beacon's glow, lit at `lit`: a linear rise from none to [`GLOW`] over
/// [`GLOW_TICKS`], from the start of the tick that lit it.
pub fn glow(lit: Tick) -> Track<[f32; 3]> {
    Track {
        value: [0.0; 3],
        target: GLOW,
        start: lit,
        phase: Phase::ZERO,
        ticks: GLOW_TICKS,
        curve: Curve::Linear,
    }
}

/// Every look of the field.
pub fn present(read: &Read, out: &mut Present, _: &Settings) {
    out.global(|out| {
        let sun = Sun::new(Vec3::new(-0.5, -1.0, -0.5), 100_000.0);
        out.instance("sun").look(sun);
        let fill = Fill::new(Vec3::new(0.6, -0.3, 0.5), 15_000.0);
        out.instance("fill").look(fill);
        out.instance("sky").look(Environment::day());
        out.instance("ground")
            .look(Place(Pose::IDENTITY))
            .look(Solid::new(GROUND, GRID));
        out.instance("wind").look(Voice::new(WIND).gain(0.036));
        let lit = *out.resource::<Lit>(read);
        if out.resource::<Rules>(read).seeded != Seeded::CountUnpublished {
            out.look(Publish::new(BEACONS, &lit));
        }
    });
    out.each::<Walker>(read, |_, _, out| {
        out.look(Solid::new(CAPSULE, CLAY));
        out.look(Listener);
    });
    out.each::<Crate>(read, |_, _, out| {
        out.look(Solid::new(CUBE, WOOD));
    });
    let rewritten = read.resource::<Rules>().seeded == Seeded::GlowRewritten;
    out.each::<Beacon>(read, |_, beacon, out| {
        out.look(Solid::new(BALL, GLASS));
        match (beacon.lit, rewritten) {
            // Declared once, when it is lit: the producer's shader draws the rise.
            (Some(lit), false) => drop(out.look(Glow::new(glow(lit)))),
            // The seed: its value at the tick, declared again at each tick of the rise.
            (Some(lit), true) => {
                let now = glow(lit).at(read.tick(), 0.0);
                out.look(Glow::new(Track::constant(now)));
            }
            (None, _) => {}
        }
    });
}

/// The camera follows the player from five metres up and eight behind, looking
/// at it; the scene is exposed for the sun and tone-mapped.
pub fn view(read: &Read, view: &mut ViewTick) {
    let mut player = None;
    read.query::<&Walker>()
        .for_each_entity(|e, _| player = Some(e));
    if let Some(player) = player {
        let place = read
            .get::<Transform>(player)
            .expect("the player has a pose")
            .0;
        let offset = Vec3::new(0.0, 5.0, 8.0);
        let lens = Lens::perspective(core::f32::consts::FRAC_PI_3, 0.1);
        if place.rotation != exact_game_core::math::Quat::IDENTITY {
            let pose = Pose {
                scale: Vec3::splat(1.0),
                translation: place.translation + place.rotation.rotate(offset),
                rotation: place.rotation * exact_game_camera::look_rotation(-offset, Vec3::Y),
            };
            view.camera(Camera::new(pose, lens));
        }
        view.rig(|| Follow::new(player, lens).look_from(offset, Vec3::Y));
    }
    view.post(Grade {
        exposure: -15.0,
        ..Grade::default()
    });
    view.post(ToneMap {
        curve: ToneCurve::Filmic,
    });
    #[cfg(feature = "screen-hud")]
    view_hud(read, view);
}

#[cfg(feature = "screen-hud")]
pub fn view_hud(read: &Read, view: &mut ViewTick) {
    use exact_game_2d::{Alignment, HudAnchor, HudNumber, HudRect, HudText};
    use exact_game_core::math::Vec2;
    let size = view.size_points();
    let safe = view.safe_area();
    let panel = Vec2::new(152.0, 32.0);
    let at = HudAnchor::TopLeft.place(size, safe, panel, Vec2::new(12.0, 12.0));
    let lit = read.resource::<Lit>().beacons;
    view.instance("hud.panel")
        .look(HudRect::new(at, panel, [16, 20, 28, 210]).layer(0));
    view.instance("hud.label").look(
        HudText::new(
            "BEACONS",
            at + Vec2::new(10.0, 8.0),
            16.0,
            [230, 236, 245, 255],
        )
        .layer(1),
    );
    view.instance("hud.count").look(
        HudNumber::new(
            i64::from(lit),
            at + Vec2::new(panel.x - 10.0, 8.0),
            16.0,
            [255, 224, 120, 255],
        )
        .alignment(Alignment::End)
        .layer(1),
    );
}
