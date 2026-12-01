#[cfg(any(target_os = "android", target_os = "linux"))]
#[path = "../../measurements/quads.rs"]
mod quads;
#[cfg(any(target_os = "android", target_os = "linux"))]
fn main() {
    let dir = std::path::PathBuf::from(std::env::args_os().nth(1).expect("fixture directory"));
    let mut device = exact_gpu_vulkan::VulkanDevice::new(Default::default()).unwrap();
    device
        .register_manifest(&std::fs::read(dir.join("quad.exm")).unwrap())
        .unwrap();
    quads::check(
        &mut device,
        &std::fs::read(dir.join("quad.vulkan")).unwrap(),
    );
}
#[cfg(not(any(target_os = "android", target_os = "linux")))]
fn main() {}
