use super::*;

#[test]
fn intersects_loader_runtime_and_backend_versions() {
    let range = |minor, max| xr::vulkan::Requirements {
        min_api_version_supported: xr::Version::new(1, minor, 0),
        max_api_version_supported: xr::Version::new(1, max, 0),
    };
    assert_eq!(
        negotiate(vk::API_VERSION_1_3, range(1, 2)).unwrap(),
        vk::API_VERSION_1_2
    );
    assert_eq!(
        negotiate(vk::API_VERSION_1_1, range(0, 3)).unwrap(),
        vk::API_VERSION_1_1
    );
    assert!(negotiate(vk::API_VERSION_1_1, range(2, 3)).is_err());
    assert!(negotiate(vk::API_VERSION_1_3, range(0, 0)).is_err());
}

#[test]
fn reports_both_failure_domains() {
    let xr_error =
        created::<()>("instance", Err(xr::sys::Result::ERROR_RUNTIME_FAILURE)).unwrap_err();
    let vk_error =
        created::<()>("device", Ok(Err(vk::Result::ERROR_DEVICE_LOST.as_raw()))).unwrap_err();
    assert!(xr_error.starts_with("OpenXR create Vulkan instance"));
    assert!(vk_error.contains("ERROR_DEVICE_LOST"));
}
