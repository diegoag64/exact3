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
