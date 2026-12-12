# OpenXR Vulkan binding

The opt-in crate opens an OpenXR session on Exact's Vulkan executor.
An Android host supplies an initialized OpenXR instance with
`XR_KHR_vulkan_enable2` enabled. The existing Quest and Windows hosts still
use their original graphics paths.

From the engine root on Windows x64, connect a headset to the active runtime
and run the session probe in a development build.

```powershell
cargo build --locked -j4 --manifest-path game/Cargo.toml -p exact-game-quest-vulkan --example vk_session
bun -e "import {stagePcVr} from './game/quest/pcvr.mjs'; await stagePcVr('game/target/debug/examples/vk_session.exe')"
game/target/debug/examples/vk_session.exe
```

The probe prints the runtime and swapchain formats, then closes the session.
A runtime name alone only confirms loader discovery. A missing headset or
incompatible Vulkan device fails the probe without switching GPUs.

```powershell
cargo test --locked -j4 --manifest-path game/Cargo.toml -p exact-game-quest-vulkan
cargo check --locked -j4 --manifest-path game/Cargo.toml -p exact-game-quest-vulkan --target aarch64-linux-android
```

## Stereo projection probe

After the session probe works, run
`game/target/debug/examples/vk_session.exe --stereo`. Check each eye separately.
The left eye should see an upright L and the right eye an upright R. The probe
requests exit after 180 submitted stereo pairs. It uses a static image in each
eye. It exercises acquisition, presentation and composition without testing a
tracked 3D camera or controller input.

`Headset::run_stereo` calls the renderer once per renderable pair. Both eyes
share the device resource table. Supply one command frame ending in a
`SharedTexture` presentation per eye. Use the supplied predicted time, LOCAL
poses and fields of view. Returning `None` requests session exit. The first
implementation supports opaque stereo and single-sample sRGB attachments.
If teardown cannot confirm GPU completion it retains that session and its
resources until process exit. Treat this as a terminal error.

Run the marker submission test on Windows without a headset using
`cargo test --locked -j4 --manifest-path game/Cargo.toml -p exact-game-quest-vulkan --example vk_session -- --ignored`.
