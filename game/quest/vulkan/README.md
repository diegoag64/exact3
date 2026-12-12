# OpenXR Vulkan binding

The opt-in crate opens an OpenXR session on Exact's Vulkan executor.
Both Android and Windows can run the tracked 3D example. Existing games keep their current graphics paths unless they opt in.

## Standalone Quest 3

Build from the engine root with the Android SDK, NDK and JDK configured
as in [the Quest host](../README.md). Point `SPIRV_VAL` at SPIRV-Tools v2025.1
or put that version on PATH. The copy in an older Android NDK may be too old.
The build uses the local debug keystore.

```powershell
bun game/quest/vulkan/tracking.mjs --quest
bun game/quest/vulkan/tracking.mjs --quest --run
```

The first command writes `game/target/quest-vulkan/game.apk`. The second
also installs and starts **Exact Vulkan Tracking** (`dev.exact.vulkan.tracking`)
on the connected headset. Wear the headset in Quest Home. This path uses
the device's Android OpenXR runtime and Vulkan GPU. The PC only builds,
installs and reads logs.

Once focused and head tracked, the scene runs for 20 seconds. Lean and
turn to check that the towers remain in place. Move both controllers and
press each index trigger past halfway. The hand and ray should turn green
and return to their original color on release. The launcher checks the
new process for a stereo submission and the final tracking result for
up to 60 seconds. An unconfirmed run may still be waiting for focus.
Use `adb logcat -s exact-xr:I VrApi:I` to inspect the runtime.

### Using the Android host in another game

Build an arm64 `cdylib` exporting the JNI entry in
[`examples/vk_quest.rs`](examples/vk_quest.rs). Call `android::run` synchronously
from the activity's render thread. Its callback receives the headset and
the packaged manifest bytes. Register the manifest on that headset and
consume it with `run_stereo` before returning. The activity owns the thread.
Destruction requests exit even between renderable frames.

Pass `vulkanManifest` to `quest()` in [the development APK builder](../build.mjs).
It must be a manifest from a trusted Exact Vulkan bake. The builder pins
its SHA-256 at compile time and packages the same bytes as `assets/shaders.vk`.
Omit `examplePackage` for a regular game library. Omitting `vulkanManifest`
keeps the GLES entry point and packaging. This Vulkan example uses two
single-sample eye targets and the runtime's default refresh rate.

## Windows session probe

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

## Tracked 3D room on Windows

Use SPIRV-Tools v2025.1. Set `SPIRV_VAL` to its `spirv-val.exe` or put
that version on PATH. From the engine root, run the local development checks.

```powershell
bun game/quest/vulkan/tracking.mjs --offscreen
bun game/quest/vulkan/tracking.mjs --tracking
```

Each invocation validates and bakes the example shader with Exact's Vulkan
baker, then pins the manifest digest in a development build. The host loads
the binary manifest beside the executable. No source shader is compiled in
the frame loop. Use the launcher after changing the shader or rebuilding
the example without its pin.

The offscreen check uses synthetic poses and real Vulkan readback. It checks
the center cube's stereo disparity, the shift when both eyes move 10 cm to
the right and the trigger highlight turning off. The initial and translated
pairs are saved under `game/target/debug/examples/` as `tracking-{0,1}.png`
and `moved-{0,1}.png`.

![Left eye, offscreen Vulkan, right trigger held](examples/tracking/left.png)

For the live check, connect a headset to the active Windows OpenXR runtime,
wear it and hold both controllers. During the 20-second run, turn and lean.
The three towers should stay fixed. The floor is a visual reference placed
1.6 metres below the initial head pose. Each grip has a block and each aim
pose has a ray. Press both index triggers past halfway, then release. The
corresponding hand and ray should turn green and return to their original
color. The probe reports submitted stereo pairs, focus, tracked poses and
trigger samples. It fails if either hand or trigger was never observed.
These counts do not measure compositor delivery or dropped frames.

The demo queues one head and controller sample into an Exact simulation per
pair and steps it at 120 Hz. Both eyes share the resulting scene geometry.
The final per-eye cameras use the predicted OpenXR poses and fields of view
directly. This example exercises the Windows Vulkan host. For the Android development APK use the standalone commands above.
