use crate::level::{game_atlas, TOWER_HEIGHT, TOWER_WIDTH};
use crate::sim::{at, Bell, Cinder, Climber, PhaseState, RunState, Spark, Updraft, SOUND_WIND};
use exact_game_2d::{Alignment, Blend, Number, Order, Shape as DrawShape, Sprite, Sprites, Text};
use exact_game_audio::{BusId, Listener, Voice};
use exact_game_camera::{Bounds, Follow, Shake};
use exact_game_clips::{Library, Playing};
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_render_core::Place;
use exact_game_tiles::{Layer, TileLayer, Tiles};

pub fn sprites_producer() -> Sprites {
    Sprites::new(game_atlas()).shapes().numbers().text()
}

pub fn tiles_producer() -> Tiles {
    Tiles::new(game_atlas())
}

pub fn add_producers(renderer: &mut exact_game_render_core::Renderer) {
    renderer.add(tiles_producer());
    renderer.add(sprites_producer());
}

fn danger_gain(band: u8) -> f32 {
    match band {
        0 => 0.14,
        1 => 0.26,
        2 => 0.42,
        3 => 0.30,
        _ => 0.04,
    }
}

fn danger_pitch(band: u8) -> f32 {
    match band {
        0 => 0.90,
        1 => 1.05,
        2 => 1.24,
        3 => 1.15,
        _ => 0.72,
    }
}

pub fn belfry_present(read: &Read, present: &mut Present, _: &Settings) {
    // Static / paged tile layer + ambient voice track + rising soot + world signage & HUD
    present.global(|out| {
        let layer = out.resource::<Layer>(read);
        let mut tile_look = TileLayer::new(&layer);
        tile_look.layer = 0;
        out.instance("tower-tiles").look(tile_look);

        let run = out.resource::<RunState>(read);

        // Ambient wind/soot drone driven by closed-form Tracks (only rewritten when band changes)
        let target_gain = danger_gain(run.danger_band);
        let target_pitch = danger_pitch(run.danger_band);
        out.instance("ambient-wind").look(
            Voice::new(SOUND_WIND)
                .bus(BusId::named("ambience"))
                .gain_track(Track {
                    value: (target_gain * 0.75).max(0.02),
                    target: target_gain,
                    start: run.band_changed_at,
                    phase: Default::default(),
                    ticks: 24,
                    curve: Curve::EaseOut,
                })
                .pitch_track(Track {
                    value: target_pitch * 0.96,
                    target: target_pitch,
                    start: run.band_changed_at,
                    phase: Default::default(),
                    ticks: 24,
                    curve: Curve::EaseInOut,
                }),
        );

        // Night-sky outer backdrop behind the tower shaft
        out.instance("sky-backdrop")
            .look(DrawShape::rounded_box(Vec2::new(26.0, 26.0), 0.0, [11, 13, 22, 255]).layer(-12))
            .look(Place(Pose {
                translation: Vec3::new(TOWER_WIDTH as f32 * 0.5, TOWER_HEIGHT as f32 * 0.5, -3.0),
                ..Pose::IDENTITY
            }));

        // Background stone shaft backdrop (behind tiles in Z)
        out.instance("shaft-backdrop")
            .look(
                DrawShape::rounded_box(
                    Vec2::new(TOWER_WIDTH as f32 * 0.5, TOWER_HEIGHT as f32 * 0.5),
                    0.0,
                    [20, 22, 32, 255],
                )
                .layer(-10),
            )
            .look(Place(Pose {
                translation: Vec3::new(TOWER_WIDTH as f32 * 0.5, TOWER_HEIGHT as f32 * 0.5, -2.0),
                ..Pose::IDENTITY
            }));

        // World stone inscriptions
        out.instance("sign-title")
            .look(
                Text::new("BELFRY", 0.75, [224, 198, 134, 220])
                    .alignment(Alignment::Center)
                    .blend(Blend::Alpha)
                    .layer(-2),
            )
            .look(Place(at(9.0, 5.1)));

        let summit_msg = if run.bells_rung >= 3 {
            "RING THE CROWN"
        } else {
            "SUMMIT SEALED"
        };
        let summit_col = if run.bells_rung >= 3 {
            [255, 226, 118, 255]
        } else {
            [138, 146, 168, 200]
        };
        out.instance("sign-summit")
            .look(
                Text::new(summit_msg, 0.52, summit_col)
                    .alignment(Alignment::Center)
                    .blend(Blend::Alpha)
                    .layer(2),
            )
            .look(Place(at(9.0, 34.0)));

        // Rising soot wave (translucent alpha rectangle + glowing ember rim)
        let soot_height = (run.soot_y + 10.0).max(0.5);
        let soot_center_y = run.soot_y - soot_height * 0.5;
        out.instance("soot-tide")
            .look(
                DrawShape::rounded_box(
                    Vec2::new(TOWER_WIDTH as f32 * 0.5 - 0.4, soot_height * 0.5),
                    0.15,
                    [16, 12, 20, 215],
                )
                .blend(Blend::Alpha)
                .layer(8),
            )
            .look(Place(at(TOWER_WIDTH as f32 * 0.5, soot_center_y)));

        out.instance("soot-rim")
            .look(
                DrawShape::rounded_box(
                    Vec2::new(TOWER_WIDTH as f32 * 0.5 - 0.6, 0.12),
                    0.06,
                    [226, 88, 38, 210],
                )
                .blend(Blend::Alpha)
                .layer(9),
            )
            .look(Place(at(TOWER_WIDTH as f32 * 0.5, run.soot_y)));

        // Camera-aligned HUD bar anchored near top of current band
        let hud_y = (run.climber_y + 1.4).clamp(6.0, TOWER_HEIGHT as f32 - 6.0) + 5.75;

        out.instance("hud-bar")
            .look(
                DrawShape::rounded_box(Vec2::new(8.2, 0.52), 0.16, [12, 14, 24, 205])
                    .outline(0.04, [64, 72, 98, 200])
                    .blend(Blend::Alpha)
                    .layer(19),
            )
            .look(Place(at(9.0, hud_y)));

        out.instance("hud-bells-label")
            .look(
                Text::new("BELLS", 0.44, [238, 212, 138, 255])
                    .alignment(Alignment::End)
                    .blend(Blend::Alpha)
                    .layer(20),
            )
            .look(Place(at(4.5, hud_y)));
        out.instance("hud-bells-val")
            .look(
                Number::new(i64::from(run.bells_rung), 0.44, [255, 232, 140, 255])
                    .blend(Blend::Alpha)
                    .layer(20),
            )
            .look(Place(at(5.5, hud_y)));

        out.instance("hud-hp-label")
            .look(
                Text::new("SPARKS", 0.44, [152, 226, 255, 255])
                    .alignment(Alignment::End)
                    .blend(Blend::Alpha)
                    .layer(20),
            )
            .look(Place(at(10.0, hud_y)));
        out.instance("hud-hp-val")
            .look(
                Number::new(i64::from(run.hp), 0.44, [186, 240, 255, 255])
                    .blend(Blend::Alpha)
                    .layer(20),
            )
            .look(Place(at(11.0, hud_y)));

        let elapsed_secs = (run.run_ticks / 60) as i64;
        out.instance("hud-time-val")
            .look(
                Number::new(elapsed_secs, 0.44, [224, 228, 240, 255])
                    .minutes_seconds(true)
                    .blend(Blend::Alpha)
                    .layer(20),
            )
            .look(Place(at(16.4, hud_y)));

        // Outcome banner
        let banner = match run.phase {
            PhaseState::Climbing => None,
            PhaseState::Won => Some(("SUMMIT RUNG!", [255, 230, 120, 255])),
            PhaseState::LostSoot => Some(("CAUGHT BY SOOT", [255, 118, 84, 255])),
            PhaseState::LostCinders => Some(("LANTERN OUT", [255, 118, 84, 255])),
        };
        if let Some((headline, colour)) = banner {
            let cy = (run.climber_y + 1.4).clamp(6.0, TOWER_HEIGHT as f32 - 6.0);
            out.instance("banner-box")
                .look(
                    DrawShape::rounded_box(Vec2::new(5.8, 1.5), 0.25, [14, 16, 26, 230])
                        .outline(0.08, colour)
                        .blend(Blend::Alpha)
                        .layer(24),
                )
                .look(Place(at(9.0, cy)));
            out.instance("banner-head")
                .look(
                    Text::new(headline, 0.72, colour)
                        .alignment(Alignment::Center)
                        .blend(Blend::Alpha)
                        .layer(25),
                )
                .look(Place(at(9.0, cy + 0.45)));
            out.instance("banner-sub")
                .look(
                    Text::new("SPACE OR CLICK TO RETRY", 0.36, [220, 226, 242, 255])
                        .alignment(Alignment::Center)
                        .blend(Blend::Alpha)
                        .layer(25),
                )
                .look(Place(at(9.0, cy - 0.55)));
        }
    });

    // Climber body, lantern halo, aim chevron, and audio listener
    present.each::<Climber>(read, |entity, climber, out| {
        let flash = climber.invuln > 0 && (climber.invuln / 4) % 2 == 0;
        let tint = if flash {
            [255, 130, 110, 255]
        } else {
            [255, 255, 255, 255]
        };
        out.look(
            Sprite::cell(4, Vec2::new(0.92, 0.92))
                .tint(tint)
                .flip([climber.facing < 0, false])
                .blend(Blend::Alpha)
                .layer(5),
        );
        out.look(
            DrawShape::circle(0.68, [255, 212, 108, 62])
                .blend(Blend::Alpha)
                .layer(4),
        );
        out.look(Listener);

        if let Some(pose) = read.get::<WorldPose>(entity) {
            let p = pose.0.translation;
            let aim_pos = Vec2::new(p.x + climber.aim.x * 1.15, p.y + climber.aim.y * 1.15);
            out.instance("climber-aim")
                .look(
                    DrawShape::ring(0.14, 0.05, [150, 238, 255, 200])
                        .blend(Blend::Alpha)
                        .layer(12),
                )
                .look(Place(at(aim_pos.x, aim_pos.y)));
        }
    });

    // Bells
    present.each::<Bell>(read, |_, bell, out| {
        let run = out.resource::<RunState>(read);
        let unlocked = !bell.summit || run.bells_rung >= 3;
        let size = if bell.summit { 1.45 } else { 1.05 };
        let tint = if bell.rung {
            [255, 245, 175, 255]
        } else if unlocked {
            [245, 204, 116, 255]
        } else {
            [118, 124, 142, 230]
        };
        out.look(
            Sprite::cell(5, Vec2::splat(size))
                .tint(tint)
                .blend(Blend::Alpha)
                .layer(3),
        );
        let halo_col = if bell.rung {
            [255, 232, 128, 110]
        } else if unlocked {
            [236, 186, 76, 52]
        } else {
            [90, 96, 116, 40]
        };
        out.look(
            DrawShape::circle(size * 0.62, halo_col)
                .blend(Blend::Alpha)
                .layer(2),
        );
    });

    // Clip-driven visual effects (expanding bell chime ring + leap squash glow)
    present.each::<Playing>(read, |entity, playing, out| {
        let library = out.resource::<Library>(read);
        let sampled = playing.sample(&library, 0.0);
        if let Some(radius) = sampled.get::<f32>("ring") {
            if !playing.done() {
                if let Some(pose) = read.get::<WorldPose>(entity) {
                    let p = pose.0.translation;
                    let alpha = ((1.0 - (radius - 0.35) / 2.4).clamp(0.0, 1.0) * 210.0) as u8;
                    if alpha > 4 {
                        out.instance("bell-ring")
                            .look(
                                DrawShape::ring(radius, 0.09, [255, 236, 138, alpha])
                                    .blend(Blend::Alpha)
                                    .layer(7),
                            )
                            .look(Place(at(p.x, p.y)));
                    }
                }
            }
        }
        if let Some(squash) = sampled.get::<Vec2>("squash") {
            if !playing.done() {
                if let Some(pose) = read.get::<WorldPose>(entity) {
                    let p = pose.0.translation;
                    out.instance("leap-gust")
                        .look(
                            DrawShape::rounded_box(
                                Vec2::new(0.32 * squash.x, 0.14 * squash.y),
                                0.07,
                                [165, 238, 255, 130],
                            )
                            .blend(Blend::Alpha)
                            .layer(4),
                        )
                        .look(Place(at(p.x, p.y - 0.45)));
                }
            }
        }
    });

    // Updraft vents
    present.each::<Updraft>(read, |_, vent, out| {
        let alpha = if vent.cooldown == 0 { 170 } else { 55 };
        out.look(
            DrawShape::capsule(Vec2::new(0.0, 0.75), 0.22, [118, 224, 245, alpha])
                .blend(Blend::Alpha)
                .layer(2),
        );
    });

    // Falling cinders
    present.each::<Cinder>(read, |_, _, out| {
        out.look(
            Sprite::cell(6, Vec2::splat(0.76))
                .blend(Blend::Alpha)
                .layer(6),
        );
        out.look(
            DrawShape::circle(0.46, [255, 98, 42, 75])
                .blend(Blend::Alpha)
                .layer(5)
                .order(Order::Y),
        );
    });

    // Chime sparks
    present.each::<Spark>(read, |_, _, out| {
        out.look(
            Sprite::cell(7, Vec2::splat(0.68))
                .blend(Blend::Alpha)
                .layer(7),
        );
    });
}

pub fn belfry_view(read: &Read, view: &mut ViewTick) {
    let target = read
        .query::<&Climber>()
        .iter()
        .next()
        .map(|(entity, _)| entity);
    let run = read.resource::<RunState>();
    if let Some(target) = target {
        let follow = Follow::new(target, Lens::orthographic(13.0))
            .offset(Vec3::new(0.0, 1.4, 10.0))
            .dead_zone(Vec2::new(0.14, 0.12))
            .half_life(5.5)
            .look_ahead(6.0, 5.0)
            .bounds(Bounds::new(
                Vec2::new(-3.0, -0.5),
                Vec2::new(TOWER_WIDTH as f32 + 3.0, TOWER_HEIGHT as f32 + 0.5),
            ));
        view.rig(|| {
            Shake::max::<Climber>(follow, |c| c.trauma, 17)
                .max_translation(Vec3::new(0.35, 0.35, 0.0))
                .max_rotation(Vec3::ZERO)
                .frequency(0.35)
        });
    } else {
        view.camera(Camera::new(at(9.0, 6.0), Lens::orthographic(13.0)));
    }
    if read.tick() <= Tick(1) || read.tick() == run.reset_at {
        view.cut_camera();
    }
}
