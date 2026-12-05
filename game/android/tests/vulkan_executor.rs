#![cfg(any(target_os = "android", target_os = "linux"))]

use exact_android_shell::LaunchClock;
use exact_game_android::{AndroidClocks, AndroidFrameHost, AndroidSurfaceOps, AtomicSaveWriter};
use exact_game_host::{Refusal, WallTime};
use exact_game_mount::{channel, Closure, FrameHost};
use exact_gpu_device::{FrameExecutor, SurfaceId, Wait};
use exact_gpu_vulkan::{monotonic_ns, PacedVulkanDevice, VulkanFrameExecutor};

struct HostServices;

impl AndroidClocks for HostServices {
    fn monotonic_ns(&self) -> u64 {
        monotonic_ns()
    }

    fn boottime_ns(&self) -> u64 {
        0
    }
}

impl AndroidSurfaceOps<PacedVulkanDevice> for HostServices {
    #[cfg(target_os = "android")]
    type Window = exact_gpu_vulkan::AndroidWindow;
    #[cfg(target_os = "linux")]
    type Window = ();

    #[cfg(target_os = "android")]
    fn attach(
        &mut self,
        device: &mut PacedVulkanDevice,
        window: &Self::Window,
        [width, height]: [u32; 2],
    ) -> Result<SurfaceId, Refusal> {
        let surface = SurfaceId(1);
        device
            .attach_android_surface(
                surface,
                exact_gpu_device::Size { width, height },
                exact_game_android::ANDROID_FORMAT,
                window,
            )
            .map_err(Refusal)?;
        Ok(surface)
    }

    #[cfg(target_os = "linux")]
    fn attach(
        &mut self,
        _: &mut PacedVulkanDevice,
        _: &(),
        _: [u32; 2],
    ) -> Result<SurfaceId, Refusal> {
        unreachable!("no window in the wake test")
    }

    fn resize(&mut self, _: &mut PacedVulkanDevice, _: [u32; 2]) -> Result<(), Refusal> {
        unreachable!("no window in the wake test")
    }

    fn fits(&mut self, _: &mut PacedVulkanDevice, _: [u32; 2]) -> bool {
        unreachable!("no window in the wake test")
    }

    fn detach(&mut self, _: &mut PacedVulkanDevice) -> Result<Closure, Refusal> {
        unreachable!("no window in the wake test")
    }

    fn close_lost(&mut self, _: &mut PacedVulkanDevice) {
        unreachable!("no device loss in the wake test")
    }
}

#[cfg(target_os = "android")]
fn executor() -> VulkanFrameExecutor<exact_gpu_vulkan::AndroidUpdateSource> {
    VulkanFrameExecutor::android(Default::default(), false)
}

#[cfg(target_os = "linux")]
mod hostless {
    use exact_gpu_vulkan::{monotonic_ns, UpdateSink, UpdateSource};
    use std::time::{Duration, Instant};

    pub(super) struct DisabledSource;

    impl UpdateSource for DisabledSource {
        fn now(&self) -> u64 {
            monotonic_ns()
        }

        fn start(&mut self, _: UpdateSink) -> Result<(), String> {
            unreachable!("updates stay disabled")
        }

        fn ready(&mut self) -> Result<bool, String> {
            unreachable!("updates stay disabled")
        }

        fn resume(&mut self) {
            unreachable!("updates stay disabled")
        }

        fn stop(&mut self) {
            unreachable!("updates stay disabled")
        }

        fn end(&mut self, _: Instant) -> Result<bool, String> {
            unreachable!("updates stay disabled")
        }

        fn park(&mut self, _: Option<Duration>) {
            unreachable!("the wake is already posted")
        }
    }
}

#[cfg(target_os = "linux")]
fn executor() -> VulkanFrameExecutor<hostless::DisabledSource> {
    VulkanFrameExecutor::with_source(hostless::DisabledSource, Default::default(), false, None)
}

#[test]
fn android_host_drives_the_vulkan_executor_through_the_shared_wake() {
    let saves = AtomicSaveWriter::open(std::env::temp_dir(), "exact-android-vulkan-wake").unwrap();
    let mut host = AndroidFrameHost::new(
        executor(),
        HostServices,
        HostServices,
        LaunchClock::start(|| (0, 0)),
        saves,
        1,
    );
    let (mut handle, notices) =
        channel::<(), <HostServices as AndroidSurfaceOps<PacedVulkanDevice>>::Window>();
    let wake = notices.wake();
    wake.bind();
    assert!(matches!(
        host.executor().wait(&wake, Some(0), 0).unwrap(),
        Wait::Deadline
    ));
    handle.visible(false, WallTime(1)).unwrap();
    assert!(matches!(
        host.executor().wait(&wake, Some(0), 0).unwrap(),
        Wait::Wake
    ));
}
