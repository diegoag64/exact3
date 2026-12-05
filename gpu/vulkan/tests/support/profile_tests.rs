use crate::presentation_mode::{Paced, Plain};
use crate::{Capabilities, VulkanDevice, profile::Path};
use ash::vk;
use std::ffi::CStr;

pub(crate) const VULKAN_11_API: u32 = vk::make_api_version(0, 1, 1, 128);

pub(crate) fn restriction() -> Option<String> {
    std::env::var("EXACT_VULKAN_PROFILE").ok()
}

pub(crate) fn api(reported: u32) -> u32 {
    if let Some(m) = crate::model::selected() {
        return reported.min(m.api());
    }
    match restriction().as_deref() {
        Some("vulkan11") => reported.min(VULKAN_11_API),
        Some("extensions11") => reported.min(vk::API_VERSION_1_1),
        _ => reported,
    }
}

pub(crate) fn extension(name: &CStr) -> bool {
    use ash::khr;
    if let Some(m) = crate::model::selected() {
        return m.extension(name);
    }
    restriction().as_deref() != Some("vulkan11")
        || [
            khr::create_renderpass2::NAME,
            khr::maintenance1::NAME,
            khr::swapchain::NAME,
        ]
        .contains(&name)
}

pub(crate) fn restrict(profile: &mut crate::Profile) {
    match restriction().as_deref() {
        None | Some("full" | "vulkan11" | "extensions11") => {}
        Some("adreno620" | "minimum11" | "render_pass1" | "narrow_formats") => {}
        Some("rendering") => profile.rendering = Path::Legacy,
        Some("render_pass2") => profile.render_pass2 = Path::Legacy,
        Some("barriers") => profile.barriers = Path::Legacy,
        Some("copies") => profile.copies = Path::Legacy,
        Some("timeline") => profile.completion = Path::Legacy,
        Some("vertices") => profile.vertex_binding = Path::Legacy,
        Some("maintenance5") => profile.maintenance5 = false,
        Some("robustness2") => profile.robustness2 = false,
        Some("independent_blend") => profile.independent_blend = false,
        Some("indirect_first_instance") => profile.indirect_first_instance = false,
        Some("sample_count_two") => profile.sample_count_two = false,
        Some(profile) => panic!("unknown Vulkan test profile {profile:?}"),
    }
    // What a probe matches of the reference, over whatever the variable narrowed.
    let matched = crate::model::matched();
    if matched.rendering {
        profile.rendering = Path::Legacy;
    }
    if matched.barriers {
        profile.barriers = Path::Legacy;
    }
    if matched.maintenance5 {
        profile.maintenance5 = false;
    }
    if matched.feedback {
        profile.feedback = Path::Legacy;
    }
}

#[test]
#[ignore = "requires the qualification Vulkan driver"]
fn profile_matches_requested_device_and_removals() {
    use Path::{Core, Extension, Legacy};
    let Some(restriction) = restriction() else {
        return;
    };
    let d = VulkanDevice::new(Capabilities::default()).unwrap();
    let p = d.profile();
    let api = p.api_version;
    if let Some(model) =
        crate::model::selected().filter(|m| *m != crate::model::Model::NarrowFormats)
    {
        assert_eq!(api, model.api());
        assert_eq!(
            (p.rendering, p.barriers, p.copies),
            (Legacy, Legacy, Legacy)
        );
        assert_eq!((p.completion, p.vertex_binding), (Legacy, Legacy));
        // No model offers the creation feedback extension.
        assert_eq!(p.feedback, Legacy);
        let second = if model == crate::model::Model::Adreno620 {
            Extension
        } else {
            Legacy
        };
        assert_eq!(p.render_pass2, second);
        eprintln!("selected {restriction}: {p:?}");
        return;
    }
    let mut expected = if restriction == "vulkan11" {
        assert_eq!(api, VULKAN_11_API);
        crate::Profile {
            api_version: api,
            rendering: Legacy,
            render_pass2: Extension,
            barriers: Legacy,
            copies: Legacy,
            completion: Legacy,
            vertex_binding: Legacy,
            feedback: Legacy,
            maintenance5: false,
            robustness2: false,
            ..p
        }
    } else {
        let path = if restriction == "extensions11" {
            assert_eq!(api, vk::API_VERSION_1_1);
            Extension
        } else {
            assert!(api >= vk::API_VERSION_1_3);
            Core
        };
        crate::Profile {
            api_version: api,
            rendering: path,
            render_pass2: path,
            barriers: path,
            copies: path,
            completion: path,
            vertex_binding: path,
            feedback: path,
            maintenance5: true,
            robustness2: true,
            independent_blend: true,
            indirect_first_instance: true,
            ..p
        }
    };
    // Keep the expected selection independent of the restriction implementation.
    match restriction.as_str() {
        "rendering" => expected.rendering = Legacy,
        "render_pass2" => expected.render_pass2 = Legacy,
        "barriers" => expected.barriers = Legacy,
        "copies" => expected.copies = Legacy,
        "timeline" => expected.completion = Legacy,
        "vertices" => expected.vertex_binding = Legacy,
        "maintenance5" => expected.maintenance5 = false,
        "robustness2" => expected.robustness2 = false,
        "independent_blend" => expected.independent_blend = false,
        "indirect_first_instance" => expected.indirect_first_instance = false,
        "sample_count_two" => assert!(!p.sample_count_two),
        _ => {}
    }
    assert_eq!(p, expected);
    eprintln!("selected {restriction}: {p:?}");
}

#[test]
fn seeded_missing_robust_buffer_access_refuses_the_adapter() {
    let result = crate::Profile::select::<Plain>(
        vk::API_VERSION_1_1,
        &Default::default(),
        |_| false,
        &Default::default(),
        None,
    );
    assert!(matches!(result, Err(reason) if reason.contains("robustBufferAccess")));
}

/// LLP 1187 §3: a driver says how it made each pipeline in core from Vulkan 1.3. Below it a
/// device that offers `VK_EXT_pipeline_creation_feedback` has the profile enable it, and one
/// that does not has a profile that reads none.
#[test]
fn a_device_below_vulkan_1_3_reads_creation_feedback_only_through_the_extension_it_offers() {
    use Path::{Core, Extension, Legacy};
    use ash::ext::pipeline_creation_feedback::NAME;
    let mut robust = crate::profile::Features::default();
    robust.core.robust_buffer_access = vk::TRUE;
    for (api, offered, path) in [
        (vk::API_VERSION_1_1, true, Extension),
        (vk::API_VERSION_1_2, true, Extension),
        (vk::API_VERSION_1_1, false, Legacy),
        (vk::API_VERSION_1_2, false, Legacy),
        (vk::API_VERSION_1_3, true, Core),
        (vk::API_VERSION_1_3, false, Core),
    ] {
        let has = |name: &CStr| offered && name == NAME;
        let p =
            crate::Profile::select::<Plain>(api, &robust, has, &Default::default(), None).unwrap();
        assert_eq!(p.feedback, path, "{api:#x}, offered {offered}");
        // Only the extension path enables the extension.
        let enabled = p.extension_names::<Plain>().contains(&NAME);
        assert_eq!(enabled, path == Extension, "{api:#x}, offered {offered}");
    }
}

/// Enabling that extension draws one advisory from the validation layer, which is dropped by
/// its name and the extension's. The same advice about another extension, and any other
/// message about this one, stay.
#[test]
fn only_the_layer_s_advice_against_the_feedback_extension_is_dropped() {
    let advice = |id: &str, extension: &str| {
        format!(
            "WARNING: Validation Warning: [ UNASSIGNED-BestPractices-vkCreateDevice-{id} ] vkCreateDevice(): Attempting to enable extension {extension}, but this extension is intended to support developer tools"
        )
    };
    let dropped = crate::ffi::adapter::feedback_advisory;
    let devtools = "specialuse-extension-devtools";
    assert!(dropped(&advice(
        devtools,
        "VK_EXT_pipeline_creation_feedback"
    )));
    assert!(!dropped(&advice(devtools, "VK_EXT_tooling_info")));
    let deprecated = "deprecated-extension";
    assert!(!dropped(&advice(
        deprecated,
        "VK_EXT_pipeline_creation_feedback"
    )));
}

/// Three consecutive serials, across the 32-bit boundary, use three different fences.
fn check_fence_slots() {
    for first in [0, 0xffff_fffe, 0xffff_ffff, u64::from(u32::MAX) * 3] {
        let slots: Vec<_> = (first..first + 3).map(crate::ffi::fence_slot).collect();
        assert!(
            slots[0] != slots[1] && slots[1] != slots[2] && slots[0] != slots[2],
            "fence slots {slots:?} from serial {first:#x} collide"
        );
    }
}

#[test]
fn fence_slots_come_from_the_whole_serial() {
    check_fence_slots();
}

#[test]
#[should_panic(expected = "collide")]
fn seeded_fence_slots_from_a_truncated_serial_are_refused() {
    crate::model::truncate_fence_serials(true);
    check_fence_slots();
}

fn adapters() -> Vec<(vk::PhysicalDeviceType, Result<u32, String>)> {
    vec![
        (vk::PhysicalDeviceType::CPU, Ok(3)),
        (
            vk::PhysicalDeviceType::DISCRETE_GPU,
            Err("ungranted IndirectFirstInstance".into()),
        ),
        (vk::PhysicalDeviceType::INTEGRATED_GPU, Ok(1)),
    ]
}

#[test]
fn a_preferred_adapter_lacking_a_capability_does_not_hide_one_that_has_it() {
    assert_eq!(crate::ffi::adapter::choose(adapters()), Ok(1));
    let none = vec![(
        vk::PhysicalDeviceType::DISCRETE_GPU,
        Err::<u32, _>("ungranted X".into()),
    )];
    assert!(
        crate::ffi::adapter::choose(none)
            .unwrap_err()
            .contains("ungranted X")
    );
}

#[test]
#[should_panic(expected = "ungranted")]
fn seeded_ranking_before_the_grant_is_refused() {
    // Ranks every adapter that probed, then grants only the winner.
    let ranked: Vec<_> = adapters()
        .into_iter()
        .map(|(kind, granted)| (kind, Ok(granted)))
        .collect();
    let chosen = crate::ffi::adapter::choose(ranked).unwrap();
    assert_eq!(chosen, Ok(1));
}

#[test]
fn the_profile_enables_only_listed_display_timing_with_swapchain_support() {
    use crate::SurfacePlatform;
    use crate::profile::{Features, Profile};
    use ash::{google, khr};
    let mut features = Features::default();
    features.core.robust_buffer_access = vk::TRUE;
    for (timing, swapchain) in [(true, true), (true, false), (false, true), (false, false)] {
        let listed = |name: &CStr| {
            (timing && name == google::display_timing::NAME)
                || (swapchain && name == khr::swapchain::NAME)
        };
        let selected = Profile::select::<Paced>(
            vk::API_VERSION_1_1,
            &features,
            listed,
            &Default::default(),
            Some(SurfacePlatform::Android),
        )
        .unwrap();
        assert_eq!(selected.display_timing, timing && swapchain);
        assert_eq!(
            selected
                .extension_names::<Paced>()
                .contains(&google::display_timing::NAME),
            timing && swapchain
        );
    }
    for platform in [
        None,
        Some(SurfacePlatform::Headless),
        Some(SurfacePlatform::Xlib),
        Some(SurfacePlatform::Wayland),
    ] {
        let selected = Profile::select::<Paced>(
            vk::API_VERSION_1_1,
            &features,
            |name| {
                assert_ne!(name, google::display_timing::NAME, "{platform:?}");
                true
            },
            &Default::default(),
            platform,
        )
        .unwrap();
        assert!(!selected.display_timing);
        assert!(
            !selected
                .extension_names::<Paced>()
                .contains(&google::display_timing::NAME)
        );
    }
}

#[test]
fn plain_android_profile_does_not_probe_or_request_display_timing() {
    use ash::google::display_timing;
    let mut features = crate::profile::Features::default();
    features.core.robust_buffer_access = vk::TRUE;
    let profile = crate::Profile::select::<Plain>(
        vk::API_VERSION_1_1,
        &features,
        |name| {
            assert_ne!(
                name,
                display_timing::NAME,
                "plain Android must not probe display timing"
            );
            true
        },
        &Default::default(),
        Some(crate::SurfacePlatform::Android),
    )
    .unwrap();
    assert!(!profile.display_timing);
    assert!(
        !profile
            .extension_names::<Plain>()
            .contains(&display_timing::NAME)
    );
    let advertised = crate::Profile {
        display_timing: true,
        ..profile
    };
    assert!(
        !advertised
            .extension_names::<Plain>()
            .contains(&display_timing::NAME)
    );
    assert!(
        advertised
            .extension_names::<Paced>()
            .contains(&display_timing::NAME)
    );
}
