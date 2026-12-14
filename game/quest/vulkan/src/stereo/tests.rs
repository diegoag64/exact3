use super::*;
use exact_game_core::math::{Quat, Vec3};

#[cfg(not(feature = "optimized"))]
#[test]
fn upstream_only_accepts_ordinary_separate_eyes() {
    use crate::{check_projection, ProjectionOptions};
    let ordinary = ProjectionOptions::default();
    assert!(check_projection(StereoMode::TwoPass, ordinary).is_ok());
    assert!(check_projection(StereoMode::Multiview, ordinary).is_err());
    assert!(check_projection(
        StereoMode::TwoPass,
        ProjectionOptions {
            fixed_medium: true,
            ..ordinary
        }
    )
    .is_err());
    assert!(check_projection(
        StereoMode::TwoPass,
        ProjectionOptions {
            implicit_resolve: true,
            ..ordinary
        }
    )
    .is_err());
    assert!(check_output(false).is_ok());
    assert!(check_output(true).is_err());
}

fn view() -> xr::View {
    xr::View {
        pose: xr::Posef::IDENTITY,
        fov: xr::Fovf {
            angle_left: (-0.5f32).atan(),
            angle_right: 1.5f32.atan(),
            angle_up: 0.75f32.atan(),
            angle_down: (-0.25f32).atan(),
        },
    }
}
const SIZE: Size = Size {
    width: 800,
    height: 800,
};

#[test]
fn asymmetric_rays_hit_edges_independently_of_texture_aspect() {
    let mut eye = view();
    let q = Quat::from_rotation_y(0.65);
    eye.pose.orientation = xr::Quaternionf {
        x: q.x,
        y: q.y,
        z: q.z,
        w: q.w,
    };
    eye.pose.position = xr::Vector3f {
        x: 1.,
        y: 2.,
        z: 3.,
    };
    let camera = camera(eye, SIZE, 0.05).unwrap();
    for (x, y, px, py) in [
        (-0.5, 0.75, 0., 0.),
        (1.5, -0.25, 800., 800.),
        (0., 0., 200., 600.),
    ] {
        let world = Vec3::new(1., 2., 3.) + q.rotate(Vec3::new(x, y, -1.));
        let [u, v, z] = camera.project(world).unwrap();
        assert!((u - px).abs() < 0.001 && (v - py).abs() < 0.001 && (z - 0.05).abs() < 0.00001);
    }
}
#[test]
fn eye_offsets_create_parallax_and_reversed_depth() {
    let mut left = view();
    left.pose.position.x = -0.032;
    let mut right = left;
    right.pose.position.x = 0.032;
    let [l, r] = [left, right].map(|eye| camera(eye, SIZE, 0.05).unwrap());
    let disparity = |d: f32| {
        let p = Vec3::new(0., 0., -d);
        l.project(p).unwrap()[0] - r.project(p).unwrap()[0]
    };
    assert!(disparity(1.) > disparity(2.) && disparity(2.) > 0.);
    assert_eq!(l.project(Vec3::new(0., 0., -0.05)).unwrap()[2], 1.);
    assert!(l.project(Vec3::Z).is_none());
}
#[test]
fn refuses_invalid_projection_and_tracking_data() {
    let mut bad = view();
    bad.fov.angle_up = bad.fov.angle_down;
    assert!(camera(bad, SIZE, 0.05).is_err());
    bad = view();
    bad.pose.orientation.w = f32::NAN;
    assert!(camera(bad, SIZE, 0.05).is_err());
    assert!(camera(view(), SIZE, 0.).is_err());
}

#[test]
fn loss_of_focus_cancels_both_hands_without_losing_the_head() {
    let mut input = XrInput {
        head_tracked: true,
        ..Default::default()
    };
    for hand in &mut input.hands {
        hand.active = true;
        hand.tracked = true;
        hand.trigger = 1.;
        hand.buttons = exact_game_xr::XrButton::Trigger.bit();
    }
    assert_eq!(visible_input(input, true), input);
    let hidden = visible_input(input, false);
    assert!(hidden.head_tracked);
    assert!(hidden
        .hands
        .iter()
        .all(|h| !h.active && !h.tracked && h.trigger == 0. && h.buttons == 0));
}

#[test]
fn multiview_uses_both_layers_of_one_chain_in_eye_order() {
    assert_eq!(StereoMode::TwoPass.locations(), [(0, 0), (1, 0)]);
    assert_eq!(StereoMode::Multiview.locations(), [(0, 0), (0, 1)]);
}

#[test]
fn direct_pipeline_matches_the_runtime_channel_order() {
    assert_eq!(
        scene_format(vk::Format::R8G8B8A8_SRGB).unwrap(),
        Format::Rgba8UnormSrgb
    );
    assert_eq!(
        scene_format(vk::Format::B8G8R8A8_SRGB).unwrap(),
        Format::Bgra8UnormSrgb
    );
    assert!(scene_format(vk::Format::R8G8B8A8_UNORM).is_err());
}

#[test]
fn density_images_require_matching_valid_handles_and_extents() {
    use xr::sys::SwapchainImageFoveationVulkanFB as Map;
    let map = Map {
        ty: Map::TYPE,
        next: std::ptr::null_mut(),
        image: 17,
        width: 42,
        height: 56,
    };
    let target = foveation::pair(9, map).unwrap();
    assert_eq!(target.color.as_raw(), 9);
    let (density, size) = target.density.unwrap();
    assert_eq!(density.as_raw(), 17);
    assert_eq!((size.width, size.height), (42, 56));
    assert!(foveation::pair(0, map).is_err());
    assert!(foveation::pair(17, map).is_err());
    assert!(foveation::pair(9, Map { image: 0, ..map }).is_err());
    assert!(foveation::pair(9, Map { height: 0, ..map }).is_err());
}

#[test]
fn foveation_requires_the_full_extension_set() {
    let mut extensions = xr::ExtensionSet::default();
    let mut available = xr::ExtensionSet::default();
    available.fb_foveation = true;
    available.fb_foveation_configuration = true;
    available.fb_swapchain_update_state = true;
    assert!(foveation::enable(&available, &mut extensions).is_err());
    assert!(!extensions.fb_foveation);
    available.fb_foveation_vulkan = true;
    foveation::enable(&available, &mut extensions).unwrap();
    assert!(
        extensions.fb_foveation
            && extensions.fb_foveation_vulkan
            && extensions.fb_foveation_configuration
            && extensions.fb_swapchain_update_state
    );
}

#[test]
fn preparation_requires_commit_and_propagates_late_failures() {
    let reply = |body| Reply {
        submission: SubmissionId(u64::MAX),
        generation: 1,
        body,
    };
    let committed = || reply(ReplyBody::Committed);
    assert!(prepared(vec![]).is_err());
    assert!(prepared(vec![committed()]).is_ok());
    let lost = reply(ReplyBody::DeviceLost { generation: 2 });
    assert!(prepared(vec![committed(), lost]).is_err());
}

#[test]
fn implicit_resolve_requires_only_the_requested_openxr_extensions() {
    let mut options = crate::ProjectionOptions::default();
    let mut extensions = xr::ExtensionSet::default();
    let mut available = xr::ExtensionSet::default();
    foveation::configure(options, &available, &mut extensions).unwrap();
    assert!(!extensions.meta_vulkan_swapchain_create_info);
    options.implicit_resolve = true;
    assert!(foveation::configure(options, &available, &mut extensions).is_err());
    available.meta_vulkan_swapchain_create_info = true;
    foveation::configure(options, &available, &mut extensions).unwrap();
    assert!(extensions.meta_vulkan_swapchain_create_info);
    assert!(!extensions.fb_foveation);
    options.fixed_medium = true;
    assert!(foveation::configure(options, &available, &mut extensions).is_err());
}

#[test]
fn seeded_focus_loss_without_a_frame() {
    let mut events = Vec::new();
    {
        let mut focus = Focus::new(|value| events.push(value));
        for state in [true, true, false, true] {
            focus.set(state);
        }
        assert_eq!(focus.epoch, 3);
        // No render callback between events. Returning must revoke focus too.
    }
    assert_eq!(events, [false, true, false, true, false]);
}

#[test]
fn uncertain_completion_blocks_reuse_but_reported_errors_do_not() {
    let mut lifecycle = Lifecycle {
        failed: false,
        #[cfg(target_os = "android")]
        activity: None,
    };
    let diagnostics = lifecycle
        .complete(|| Ok(vec!["ERROR: invalid resource".into()]))
        .unwrap();
    assert!(check_messages(diagnostics).is_err());
    assert!(lifecycle.ensure_live().is_ok());
    let failure = lifecycle
        .complete::<()>(|| Err("queue stalled".into()))
        .unwrap_err();
    assert_eq!(failure.to_string(), "queue stalled");
    assert!(lifecycle.ensure_live().is_err());
    assert!(lifecycle
        .complete::<()>(|| panic!("retried failed drain"))
        .is_err());
}

#[test]
fn seeded_frame_timing_epoch() {
    let mut stats = FrameTimings::default();
    let ms = std::time::Duration::from_millis;
    stats.record(ms(12), 11_000_000, 1);
    assert_eq!((stats.frames, stats.over, stats.worst), (1, 1, 12000));
    stats.record(ms(4), 11_000_017, 1);
    assert_eq!((stats.frames, stats.over, stats.worst), (2, 1, 12000));
    stats.record(ms(2), 11_000_000, 3);
    assert_eq!((stats.frames, stats.over, stats.worst), (1, 0, 2000));
    stats.record(ms(12), 13_000_000, 3);
    assert_eq!((stats.frames, stats.over, stats.worst), (1, 0, 12000));
}
