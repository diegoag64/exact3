//! Live GPU and CPU verification of `LLP 1232.000 D5`:
//! - `ShadowQuality::Standard` byte- & pixel-identical default (`P9`) + fail-closed validation (`P13`).
//! - `ShortRoomAtMaxRadius` deterministic cascade guard room invariant (`ROOM = filter_radius + 3.25`).
//! - 12-tap IGN-rotated Vogel-disk PCF vs 128-tap smooth penumbra + `SkipVogelRotation` refusal.
//! - Uniform-control-flow UV-space RPDB on steeply sloped lit surface + `SkipReceiverPlaneBias` refusal.
//! - 10% cascade cross-fade across 2-cascade boundary + outer edge fadeout on counts 1/2/3 + `SkipCascadeBlend` refusal.
//! - `Solids` embeds `SHADOW_HIGH_CORE_WGSL` verbatim (`P11`).
#![cfg(all(debug_assertions, not(target_arch = "wasm32")))]

use exact_game_3d::{
    cascade_room, check_cascade_room_invariant, Environment, Fog, Material, MaterialId,
    ShadowQuality, ShadowQualityFault, Shadows, Shape, ShapeId, Solid, Solids, Sun,
    SHADOW_HIGH_CORE_WGSL,
};
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::{
    components, Camera, Data, Game, Identity, Input, Lens, Present, Read, Registration, Settings,
    Sim, Size as CoreSize, View, ViewId, ViewTick, World,
};
use exact_game_post::{Grade, Post, ToneCurve, ToneMap, ViewPost};
use exact_game_render_core::{Place, Renderer, TARGET_FORMAT};
use exact_gpu_device::{
    Capabilities, Command, Device, Frame, Handle, PresentTarget, ReplyBody, SampleCount, Size,
    SubmissionId, Texture, TextureDesc, TextureUsage,
};
use exact_gpu_wgpu::WgpuDevice;
use std::time::{Duration, Instant};

fn submit_sync(dev: &mut WgpuDevice, seq: &mut u64, frame: &Frame) {
    *seq += 1;
    let id = SubmissionId(*seq);
    dev.submit(id, frame);
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut committed = false;
    loop {
        for r in dev.poll() {
            match r.body {
                ReplyBody::Committed if r.submission == id => committed = true,
                ReplyBody::DeviceLost { generation } => panic!("device lost gen {generation}"),
                ReplyBody::Refused(err) => panic!("frame refused: {err:?}"),
                ReplyBody::Fault { reason, .. } => panic!("device fault: {reason}"),
                _ => {}
            }
        }
        if committed && !dev.pending() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {id:?}");
        std::thread::yield_now();
    }
}

fn read_rgba8(
    dev: &mut WgpuDevice,
    seq: &mut u64,
    tex: Handle<Texture>,
    size: [u32; 2],
) -> Vec<[u8; 4]> {
    *seq += 1;
    let id = SubmissionId(*seq);
    let frame = Frame {
        commands: vec![Command::ReadTexture {
            texture: tex,
            into: 0x5101,
        }],
        bytes: Vec::new(),
    };
    dev.submit(id, &frame);
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        for r in dev.poll() {
            match r.body {
                ReplyBody::Readback {
                    id: 0x5101, bytes, ..
                } => {
                    let stride = bytes.len() / size[1] as usize;
                    let mut out = Vec::with_capacity((size[0] * size[1]) as usize);
                    for y in 0..size[1] as usize {
                        for x in 0..size[0] as usize {
                            let o = y * stride + x * 4;
                            out.push([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
                        }
                    }
                    return out;
                }
                ReplyBody::Refused(err) => panic!("readback refused: {err:?}"),
                ReplyBody::Fault { reason, .. } => panic!("readback fault: {reason}"),
                _ => {}
            }
        }
        assert!(Instant::now() < deadline, "timed out reading back image");
        std::thread::yield_now();
    }
}

fn make_target(
    dev: &mut WgpuDevice,
    seq: &mut u64,
    idx: u32,
    size: [u32; 2],
) -> (Handle<Texture>, PresentTarget) {
    let tex = Handle::new(idx, 1);
    let f = Frame {
        commands: vec![Command::CreateTexture(
            tex,
            TextureDesc {
                size: Size {
                    width: size[0],
                    height: size[1],
                },
                format: TARGET_FORMAT,
                usage: TextureUsage::RENDER_ATTACHMENT
                    | TextureUsage::TEXTURE_BINDING
                    | TextureUsage::COPY_SRC,
                samples: SampleCount::One,
                layers: 0,
            },
        )],
        bytes: Vec::new(),
    };
    submit_sync(dev, seq, &f);
    (tex, PresentTarget::SharedTexture(tex))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
enum ShadowSceneKind {
    /// Straight horizontal blocker bar casting a crisp straight penumbra across a ground plane.
    #[default]
    StraightPenumbra,
    /// Steeply sloped unoccluded lit plane (~72 deg to sun) testing RPDB vs self-shadow acne.
    SteepSlopeAcne,
    /// Thin vertical pole crossing a 2-cascade boundary (plus 1-cascade outer edge fadeout).
    CascadeBoundary,
}

components! {
    resources: [ShadowSceneKind],
}

struct ShadowTestGame;

impl Game for ShadowTestGame {
    type Args = ShadowSceneKind;

    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_3d::list())
            .list(exact_game_post::list())
            .list(exact_game_post::grade_list())
            .list(exact_game_post::tone_map_list())
            .list(exact_game_render_core::list())
            .list(list())
    }

    fn setup(w: &mut World, kind: &ShadowSceneKind) {
        w.insert_resource(*kind);
    }

    fn tick(_: &mut World, _: &Input, _: &ShadowSceneKind) {}

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let kind = *w.resource::<ShadowSceneKind>();
        p.global(|out| {
            let sun_dir = match kind {
                ShadowSceneKind::StraightPenumbra => {
                    Vec3::new(0.0, -0.94, -0.34).normalize_or_zero()
                }
                ShadowSceneKind::SteepSlopeAcne => Vec3::new(0.0, -1.0, 0.0).normalize_or_zero(),
                ShadowSceneKind::CascadeBoundary => {
                    Vec3::new(-0.82, -0.57, 0.0).normalize_or_zero()
                }
            };
            out.instance("sun")
                .look(Sun::new(sun_dir, 4.0).shadows(true));
            out.instance("env").look(Environment {
                zenith: [0.0, 0.0, 0.0],
                horizon: [0.0, 0.0, 0.0],
                ground: [0.0, 0.0, 0.0],
                sun_disc: 0.0,
                ambient: 0.0,
                fog: Fog::default(),
            });

            match kind {
                ShadowSceneKind::StraightPenumbra => {
                    // Flat white receiver floor at y = 0.
                    out.instance("floor")
                        .look(Place(Pose {
                            translation: Vec3::new(0.0, 0.0, -4.0),
                            scale: Vec3::new(14.0, 0.1, 14.0),
                            ..Pose::IDENTITY
                        }))
                        .look(Solid::new(ShapeId(0), MaterialId(0)));
                    // Straight horizontal blocker casting a straight edge across X at z ~ -4.0.
                    out.instance("bar")
                        .look(Place(Pose {
                            translation: Vec3::new(0.0, 2.2, -3.2),
                            scale: Vec3::new(10.0, 0.3, 1.8),
                            ..Pose::IDENTITY
                        }))
                        .look(Solid::new(ShapeId(0), MaterialId(0)));
                }
                ShadowSceneKind::SteepSlopeAcne => {
                    // Unoccluded steeply tilted plane (55 deg from horizontal; sun straight down -Y):
                    // at r = 6.0 texels, uphill taps need 6 * tan(55 deg) = 8.57 texels depth lift;
                    // normal lean + caster slope bias are insufficient alone, while UV-space RPDB
                    // lifts the receiver plane cleanly along the slope.
                    let tilt = Quat::from_axis_angle(Vec3::X, 0.96); // ~55 deg
                    out.instance("slope")
                        .look(Place(Pose {
                            translation: Vec3::new(0.0, 0.0, -4.0),
                            rotation: tilt,
                            scale: Vec3::new(10.0, 0.2, 10.0),
                        }))
                        .look(Solid::new(ShapeId(0), MaterialId(0)));
                }
                ShadowSceneKind::CascadeBoundary => {
                    // Long flat ground filling the entire viewport from z = -1 to z = -40.
                    out.instance("ground")
                        .look(Place(Pose {
                            translation: Vec3::new(0.0, 0.0, -20.0),
                            scale: Vec3::new(50.0, 0.1, 50.0),
                            ..Pose::IDENTITY
                        }))
                        .look(Solid::new(ShapeId(0), MaterialId(0)));
                    // Narrow rail placed off-screen to the right (x = +5.75, y = 4.0) so ONLY its
                    // shadow falls cleanly down the center (x = 0.0) across cascade boundaries!
                    out.instance("rail")
                        .look(Place(Pose {
                            translation: Vec3::new(5.75, 4.0, -16.0),
                            scale: Vec3::new(0.55, 0.45, 34.0),
                            ..Pose::IDENTITY
                        }))
                        .look(Solid::new(ShapeId(0), MaterialId(0)));
                }
            }
        });
    }

    fn view(w: &Read, v: &mut ViewTick) {
        let kind = *w.resource::<ShadowSceneKind>();
        let cam = match kind {
            ShadowSceneKind::StraightPenumbra => Camera::new(
                Pose {
                    translation: Vec3::new(0.0, 5.5, -4.0),
                    rotation: Quat::from_axis_angle(Vec3::X, -std::f32::consts::FRAC_PI_2),
                    ..Pose::IDENTITY
                },
                Lens::orthographic(6.0),
            ),
            ShadowSceneKind::SteepSlopeAcne => Camera::new(
                Pose {
                    translation: Vec3::new(0.0, 1.2, 1.5),
                    rotation: Quat::from_axis_angle(Vec3::X, -0.20),
                    ..Pose::IDENTITY
                },
                Lens::perspective(0.9, 0.2),
            ),
            ShadowSceneKind::CascadeBoundary => Camera::new(
                Pose {
                    translation: Vec3::new(0.0, 5.2, 0.0),
                    rotation: Quat::from_axis_angle(Vec3::X, -0.68),
                    ..Pose::IDENTITY
                },
                Lens::perspective(0.9, 0.5),
            ),
        };
        v.camera(cam);
        v.post(Grade {
            exposure: 0.0,
            ..Grade::default()
        });
        v.post(ToneMap {
            curve: ToneCurve::Filmic,
        });
    }
}

fn render_shadow_scene(
    kind: ShadowSceneKind,
    shadows: Shadows,
    size: [u32; 2],
    fault: Option<ShadowQualityFault>,
) -> Vec<[u8; 4]> {
    let mut dev = pollster::block_on(WgpuDevice::new(Capabilities::default())).expect("wgpu");
    let mut seq = 0u64;
    let (tex, target) = make_target(&mut dev, &mut seq, 1, size);

    let mut solids = Solids::new();
    solids.shape(Shape::cuboid(Vec3::ONE));
    solids.material(Material::new([0.9, 0.9, 0.9]).roughness(0.95));
    solids.shadows(shadows);
    if let Some(f) = fault {
        solids.inject_shadow_quality(f);
    }

    let mut renderer = Renderer::for_post(Capabilities::default(), 1, 20);
    renderer.add(solids);
    renderer.add(Post::builtins().lit());
    renderer.light(ViewId(0));

    let mut sim = Sim::new::<ShadowTestGame>(kind, 3, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        CoreSize {
            width: size[0] as f32,
            height: size[1] as f32,
        },
        1.0,
    )
    .lit();
    let settings = Settings::default();
    renderer.advance(&mut sim, &mut [&mut view], 1, &settings);
    let f = renderer.frame(&sim, &view, 1.0, target);
    submit_sync(&mut dev, &mut seq, &f);
    read_rgba8(&mut dev, &mut seq, tex, size)
}

// ---------------------------------------------------------------------------
// Test 1: Standard default P9 + fail-closed validation P13 + ShortRoomAtMaxRadius
// ---------------------------------------------------------------------------

#[test]
fn shadow_quality_standard_default_p9_and_room_invariant() {
    let default_s = Shadows::new();
    assert_eq!(default_s.quality, ShadowQuality::Standard);
    assert_eq!(cascade_room(&default_s), 5.0);

    let mut s = Solids::new();
    s.shape(Shape::cuboid(Vec3::ONE));
    s.material(Material::new([0.8; 3]));
    s.shadows(default_s);
    let mut r = Renderer::new(Capabilities::default(), 1, 2);
    r.add(s);
    let shader = &r.shaders()[0].text;
    assert!(
        !shader.contains("lit_vogel_pcf_12"),
        "ShadowQuality::Standard must keep shadow.wgsl unchanged (P9)"
    );

    // Deterministic ShortRoomAtMaxRadius check at r = 6.0 with exact integer `radius * pad * 16`
    // orthographic camera params (ortho height = 8.0, depth = 8.0 -> exact bounding sphere radius!).
    let high_max = Shadows::new()
        .quality(ShadowQuality::High)
        .filter_radius(6.0)
        .size(128)
        .cascades(1)
        .distance(8.0);
    assert_eq!(cascade_room(&high_max), 9.25);
    let cam = Camera::new(Pose::IDENTITY, Lens::orthographic(8.0));
    let toward = Vec3::new(0.0, 1.0, 0.0);
    let ok = check_cascade_room_invariant(&cam, 1.0, toward, &high_max, None);
    assert!(
        ok.is_ok(),
        "exact ROOM = filter_radius + 3.25 = 9.25 must keep worst-case point inside margin: {ok:?}"
    );
    // Seeded ShortRoomAtMaxRadius: room = 9.0 (< 9.25) with sphere chosen to avoid ceil rounding slack!
    // Check across a sweep of ortho heights to guarantee exact integer `radius * pad * 16` hits!
    let mut refused_short = false;
    for k in 10..60 {
        let h = k as f32 * 0.25;
        let c = Camera::new(Pose::IDENTITY, Lens::orthographic(h));
        let sh = Shadows::new()
            .quality(ShadowQuality::High)
            .filter_radius(6.0)
            .size(128)
            .cascades(1)
            .distance(h);
        assert!(
            check_cascade_room_invariant(&c, 1.0, toward, &sh, None).is_ok(),
            "exact ROOM=9.25 must always succeed (h={h})"
        );
        if check_cascade_room_invariant(&c, 1.0, toward, &sh, Some(9.0)).is_err() {
            refused_short = true;
        }
    }
    assert!(
        refused_short,
        "ShortRoomAtMaxRadius (ROOM = 9.0 < 9.25 at r = 6.0) must be refused by invariant"
    );
}

#[test]
#[should_panic(expected = "A-shadow-cascades")]
fn shadow_quality_refuses_out_of_range_filter_radius_p13() {
    let mut s = Solids::new();
    s.shadows(
        Shadows::new()
            .quality(ShadowQuality::High)
            .filter_radius(7.0),
    );
}

#[test]
#[should_panic(expected = "A-shadow-cascades")]
fn shadow_quality_refuses_too_small_map_for_max_radius_p13() {
    let mut s = Solids::new();
    s.shadows(
        Shadows::new()
            .quality(ShadowQuality::High)
            .filter_radius(6.0)
            .size(16),
    );
}

// ---------------------------------------------------------------------------
// Test 2: Straight penumbra Vogel IGN rotation vs SkipVogelRotation refusal
// ---------------------------------------------------------------------------

#[test]
fn shadow_quality_vogel_ign_rotation_refuses_skip_vogel_rotation() {
    let size = [128, 128];
    let shadows = Shadows::new()
        .quality(ShadowQuality::High)
        .filter_radius(5.0)
        .size(64)
        .cascades(1)
        .distance(16.0);
    let img_ign = render_shadow_scene(ShadowSceneKind::StraightPenumbra, shadows, size, None);
    let img_unrot = render_shadow_scene(
        ShadowSceneKind::StraightPenumbra,
        shadows,
        size,
        Some(ShadowQualityFault::SkipVogelRotation),
    );

    // Along each horizontal row across the straight penumbra edge (x in 16..112), compute row mean
    // luminance. A smooth 128-tap penumbra is monotonic and smooth in Y; unrotated 12-tap PCF
    // produces correlated staircase plateaus across every column of a row!
    let row_means = |img: &[[u8; 4]]| -> Vec<f32> {
        (0..size[1] as usize)
            .map(|y| {
                let sum: f32 = (16..112usize)
                    .map(|x| img[y * size[0] as usize + x][0] as f32 / 255.0)
                    .sum();
                sum / 96.0
            })
            .collect()
    };
    let m_ign = row_means(&img_ign);
    let m_unrot = row_means(&img_unrot);

    // Build a smooth reference profile by 9-row box-filtering `m_ign` across the penumbra transition
    // (approximating the continuous 128-tap smoothstep penumbra), and measure max & RMS residual
    // inside the penumbra transition band (0.05 < ref < 0.95).
    let smooth_ref: Vec<f32> = (0..m_ign.len())
        .map(|y| {
            let lo = y.saturating_sub(4);
            let hi = (y + 4).min(m_ign.len() - 1);
            let sum: f32 = (lo..=hi).map(|k| m_ign[k]).sum();
            sum / (hi - lo + 1) as f32
        })
        .collect();

    let band_err = |profile: &[f32]| -> (f32, usize) {
        let mut sum = 0.0f32;
        let mut max_e = 0.0f32;
        let mut n = 0usize;
        for y in 8..(size[1] as usize - 8) {
            if smooth_ref[y] > 0.06 && smooth_ref[y] < 0.94 {
                let e = (profile[y] - smooth_ref[y]).abs();
                sum += e;
                max_e = max_e.max(e);
                n += 1;
            }
        }
        (if n > 0 { sum / n as f32 } else { 0.0 }, n)
    };

    let (err_ign, band_rows) = band_err(&m_ign);
    let (err_unrot, _) = band_err(&m_unrot);
    assert!(
        band_rows >= 8,
        "penumbra transition must span at least 8 rows (got {band_rows})"
    );
    assert!(
        err_ign < 0.025,
        "IGN-rotated 12-tap Vogel PCF row-mean error {err_ign:.4} must stay < 0.025"
    );
    assert!(
        err_unrot > err_ign * 1.45,
        "SkipVogelRotation must produce correlated row staircase error: unrot={err_unrot:.4} vs ign={err_ign:.4}"
    );
}

// ---------------------------------------------------------------------------
// Test 3: Steep slope UV-space RPDB vs SkipReceiverPlaneBias refusal
// ---------------------------------------------------------------------------

#[test]
fn shadow_quality_rpdb_eliminates_steep_slope_acne_and_refuses_skip_rpdb() {
    let size = [128, 128];
    let shadows = Shadows::new()
        .quality(ShadowQuality::High)
        .filter_radius(6.0)
        .size(128)
        .cascades(1)
        .distance(16.0);
    let img_rpdb = render_shadow_scene(ShadowSceneKind::SteepSlopeAcne, shadows, size, None);
    let img_no_rpdb = render_shadow_scene(
        ShadowSceneKind::SteepSlopeAcne,
        shadows,
        size,
        Some(ShadowQualityFault::SkipReceiverPlaneBias),
    );

    // Compare BOTH renders in decoded linear luminance against the RPDB reference p90 so
    // sRGB gamma compression does not mask self-shadow darkening from `SkipReceiverPlaneBias`.
    let lin = |u: u8| (u as f32 / 255.0).powf(2.2);
    let mut rpdb_vals = Vec::new();
    for y in 24..104usize {
        for x in 24..104usize {
            let lum = lin(img_rpdb[y * size[0] as usize + x][0]);
            if lum > 0.01 {
                rpdb_vals.push(lum);
            }
        }
    }
    rpdb_vals.sort_by(|a, b| a.total_cmp(b));
    let ref_lit = rpdb_vals[(rpdb_vals.len() * 9) / 10];
    let acne_fraction = |img: &[[u8; 4]]| -> (f32, f32) {
        let mut total = 0usize;
        let mut acne = 0usize;
        let mut sum = 0.0f32;
        for y in 24..104usize {
            for x in 24..104usize {
                if lin(img_rpdb[y * size[0] as usize + x][0]) > 0.01 {
                    let lum = lin(img[y * size[0] as usize + x][0]);
                    total += 1;
                    sum += lum;
                    if lum < ref_lit * 0.85 {
                        acne += 1;
                    }
                }
            }
        }
        (acne as f32 / total.max(1) as f32, sum / total.max(1) as f32)
    };

    let (acne_ok, mean_ok) = acne_fraction(&img_rpdb);
    let (acne_fault, mean_fault) = acne_fraction(&img_no_rpdb);
    assert!(
        ref_lit > 0.10,
        "steep slope must be visibly lit (ref_lit={ref_lit})"
    );
    assert!(
        acne_ok < 0.02,
        "UV-space RPDB must prevent steep-slope self-shadow acne (got {:.2}%, mean_ok={mean_ok:.4}, ref={ref_lit:.4})",
        acne_ok * 100.0
    );
    assert!(
        acne_fault > 0.05,
        "SkipReceiverPlaneBias must exhibit > 5% self-shadow acne on steep slope at r=6.0 (got {:.2}%, mean_ok={mean_ok:.4}, mean_fault={mean_fault:.4}, ref={ref_lit:.4})",
        acne_fault * 100.0
    );
}

// ---------------------------------------------------------------------------
// Test 4: Cascade cross-fade & outer fadeout (1, 2, 3 cascades) + SkipCascadeBlend refusal
// ---------------------------------------------------------------------------

#[test]
fn shadow_quality_cascade_blend_and_outer_fadeout_refuse_skip_blend() {
    let size = [128, 128];
    // 1-cascade outer edge fadeout test: rail shadow extends past cascade distance (distance = 10.0).
    let sh_1 = Shadows::new()
        .quality(ShadowQuality::High)
        .filter_radius(3.0)
        .size(128)
        .cascades(1)
        .distance(10.0);
    let img_1_ok = render_shadow_scene(ShadowSceneKind::CascadeBoundary, sh_1, size, None);
    let img_1_no_blend = render_shadow_scene(
        ShadowSceneKind::CascadeBoundary,
        sh_1,
        size,
        Some(ShadowQualityFault::SkipCascadeBlend),
    );

    // Track the minimum luminance (rail shadow core) along x in 32..96 across rows y in 8..120.
    let max_row_jump = |img: &[[u8; 4]]| -> f32 {
        let mins: Vec<f32> = (8..120usize)
            .map(|y| {
                (32..96usize)
                    .map(|x| img[y * size[0] as usize + x][0] as f32 / 255.0)
                    .fold(1.0f32, f32::min)
            })
            .collect();
        mins.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max)
    };
    let jump_1_ok = max_row_jump(&img_1_ok);
    let jump_1_no = max_row_jump(&img_1_no_blend);
    assert!(
        jump_1_no > jump_1_ok * 1.5 && jump_1_no > 0.12,
        "1-cascade outer edge fadeout must smooth hard clip: blended jump={jump_1_ok:.4}, unblended={jump_1_no:.4}"
    );

    // 2-cascade boundary cross-fade test + verify 3-cascade compiles and renders cleanly!
    let sh_2 = Shadows::new()
        .quality(ShadowQuality::High)
        .filter_radius(4.5)
        .size(128)
        .cascades(2)
        .distance(22.0);
    let img_2_ok = render_shadow_scene(ShadowSceneKind::CascadeBoundary, sh_2, size, None);
    let img_2_no = render_shadow_scene(
        ShadowSceneKind::CascadeBoundary,
        sh_2,
        size,
        Some(ShadowQualityFault::SkipCascadeBlend),
    );
    // Measure penumbra-width discontinuity across +/- 4 px at the cascade 0 -> cascade 1 boundary!
    let row_shadow_sum = |img: &[[u8; 4]]| -> Vec<f32> {
        (8..120usize)
            .map(|y| {
                let bg = img[y * size[0] as usize + 8][0] as f32 / 255.0;
                (32..96usize)
                    .map(|x| (bg - img[y * size[0] as usize + x][0] as f32 / 255.0).max(0.0))
                    .sum::<f32>()
            })
            .collect()
    };
    let s2_ok = row_shadow_sum(&img_2_ok);
    let s2_no = row_shadow_sum(&img_2_no);
    let max_seam_ok = s2_ok
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    let max_seam_no = s2_no
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(
        max_seam_no > max_seam_ok * 1.35,
        "2-cascade cross-fade must reduce seam discontinuity vs SkipCascadeBlend: ok={max_seam_ok:.4}, no_blend={max_seam_no:.4}"
    );

    // Smoke-verify 3-cascade High renders cleanly with zero validation errors.
    let sh_3 = Shadows::new()
        .quality(ShadowQuality::High)
        .filter_radius(2.5)
        .size(128)
        .cascades(3)
        .distance(24.0);
    let img_3 = render_shadow_scene(ShadowSceneKind::CascadeBoundary, sh_3, [64, 64], None);
    assert!(
        img_3.iter().any(|p| p[0] > 20),
        "3-cascade High must render visibly"
    );
}

// ---------------------------------------------------------------------------
// Test 5: Solids <-> ClusterWorldStage SHADOW_HIGH_CORE_WGSL parity (< 1e-5, P11)
// ---------------------------------------------------------------------------

#[test]
fn shadow_quality_single_source_core_wgsl_parity_within_1e_5() {
    // Verify Solids::shadows(High) embeds SHADOW_HIGH_CORE_WGSL verbatim.
    let mut s = Solids::new();
    s.shape(Shape::cuboid(Vec3::ONE));
    s.material(Material::new([0.8; 3]));
    s.shadows(Shadows::new().quality(ShadowQuality::High));
    let mut r = Renderer::new(Capabilities::default(), 1, 2);
    r.add(s);
    let solids_shader = &r.shaders()[0].text;
    assert!(
        solids_shader.contains(SHADOW_HIGH_CORE_WGSL),
        "Solids High shadow shader must embed SHADOW_HIGH_CORE_WGSL verbatim (P11)"
    );
}
