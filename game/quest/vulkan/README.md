# OpenXR Vulkan binding

The opt-in crate opens an OpenXR session on Exact's Vulkan executor.
Both Android and Windows can run the tracked 3D example. Existing games keep their current graphics paths unless they opt in.

## Qualify the external host against upstream Vulkan

The default `optimized` Cargo feature uses the fork's multiview, direct
resolve, compositor crops, presentation timings and pipeline cache import.
Disable it to compile the same tracking, input, focus, session and teardown
code using only `VulkanDevice::with_provider`, two ordinary sRGB swapchains,
`submit_to_image` and `drain_images`. The executor still owns the device and
queue. Each acquired image is used for a single submission. The host releases
it after submission on the bound queue and drains the device before
destroying the swapchains.

The host dependency enables both upstream Vulkan features. Ordinary GPU
builds can enable either feature independently or leave both off. On this
fork, run the following commands from the engine root to exercise the
separate-eye path without changing any sources.

```powershell
cargo test --locked -j4 --manifest-path game/Cargo.toml -p exact-game-quest-vulkan --lib --example vk_session --no-default-features -- --include-ignored --test-threads=1
bun game/quest/vulkan/tracking.mjs --offscreen --upstream
bun game/quest/vulkan/tracking.mjs --quest --upstream
```

To verify independence from fork extensions, repeat the commands above in
a fresh worktree with the [landed GPU sources](https://github.com/expo/exact3/commit/65e0cc272420189d30f6f42ffbd6b6b02f8ab905).
Only the new worktree should have staged changes.

```powershell
$gpu = "65e0cc272420189d30f6f42ffbd6b6b02f8ab905"
git fetch --no-tags https://github.com/expo/exact3.git $gpu
git worktree add --detach ../exact3-upstream-xr HEAD
if ($LASTEXITCODE) { throw "Choose a fresh worktree path" }
Set-Location ../exact3-upstream-xr
git restore --source=$gpu --staged --worktree -- gpu
if ($LASTEXITCODE) { throw "Could not stage the selected GPU sources" }
git diff --exit-code $gpu -- gpu
if ($LASTEXITCODE) { throw "The GPU sources differ from the selected revision" }
```

The Windows tests include a Vulkan driver check and a hardware-free replay
of the tracking room. The replay compares eight simulation hashes against
the same scripted head and hand inputs used on Quest and VirtualDesktopXR.
It never sends synthetic motion to a headset.

The Quest build uses `dev.exact.vulkan.upstream`. For a worn run, add
`--run` to the Quest command or use `--tracking --upstream` on Windows.
The probe rejects multiview, direct output, profiling, foveation and 4× MSAA
in this configuration. A match between offscreen images checks the scene
and camera transforms. Only a live run exercises acquired images. Keep
the optimized game on its pinned engine in a separate checkout.

## Scripted live qualification

Only run these probes with a stationary, unworn Quest 3. Keep the headset
off until the physical detector check passes. The script moves the camera
and both hands. It uses real OpenXR sessions, swapchains and submission.
Keep worn tracking tests separate.

Set `ANDROID_HOME` and `ANDROID_SERIAL` for the USB-connected headset. Follow
the validation setup below. For standalone tests set `EXACT_XR_VALIDATION_LAYER`
and start in Quest Home. For Windows, connect Virtual Desktop and leave it
in the foreground, with USB still connected. Use `--tracking` in place of
`--quest` for that runtime.

```powershell
bun game/quest/vulkan/tracking.mjs --quest --upstream --scripted --unworn
bun game/quest/vulkan/tracking.mjs --quest --multiview --direct --scripted --unworn
```

Omit `--unworn` to build only. Never start a scripted APK by hand. The local
driver checks the foreground app, validates the isolated APK, records the
original Guardian setting and restores physical proximity on exit. It
removes the test package and writes logs and a JSON report under
`game/target/qualification`. A pass requires 1,440 focused pairs, all eight
simulation hashes, the requested output mode and validation through shutdown.
Simulation time advances at 90 Hz independently of the display rate.

After interruption, reconnect the same device. Use the saved arguments in
`game/target/qualification/restore.txt` with
`bun game/quest/skills/exact3-vr/scripts/quest-handoff.mjs`. Run the same
helper with `SERIAL check` before clearing the recovery file. Remove any
leftover `dev.exact.vulkan.script.upstream` or `dev.exact.vulkan.script.direct`
test package. See the [handoff procedure](../skills/exact3-vr/references/performance.md#unworn-quest-3-runs).

## Compositor panels

Use `Headset::run_direct_with_layers` with multiview. After updating the
scene, call `layers.prepare(&pages)` once. Each `exact_game_xr::PageLayer`
supplies a tracking-space panel and a top-down crop of a live single-sample
RGBA8 sRGB texture with `COPY_SRC`. Increment the revision after changing
the crop's pixels. Allocate a fresh index for a replacement texture, even
if it has the same dimensions. Device commands retire a destroyed index for
the entire generation. The copy shares the direct submission, including when
the projection uses foveation or MSAA.

If accepted, omit overlay meshes and replace underlay meshes with
depth-writing transparent black. Keep foreground objects and pointers
in the projection. If declined, render all panels as textured geometry.
The runtime needs space for the projection and every requested quad.
A session retains up to eight quad swapchains. When the next crop size
cannot fit, render scene panels for one frame. The host drains submissions
and releases the old pool before retrying. More than eight distinct images
in one batch always use scene panels. Logs give the submitted quad
count and cumulative copies on changes and periodically during use.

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

### Run stereo multiview

```powershell
bun game/quest/vulkan/tracking.mjs --quest --multiview --profile --run
bun game/quest/vulkan/tracking.mjs --tracking --multiview
```

The first command installs **Exact Vulkan Multiview**
(`dev.exact.vulkan.multiview`) alongside the two-pass profile. Omit
`--profile` to run at the runtime's default rate. The second command
runs the same scene on a Windows OpenXR runtime. Both require two
Vulkan views and matching recommended eye sizes. If either is unavailable,
omit `--multiview` to build the ordinary two-pass app.

For a game, choose `StereoMode::Multiview` with `Headset::open_with_mode`
or `android::run_with_mode`. Bake a shader using `@builtin(view_index)`.
Pass the left and right camera matrices in that order. In `run_views`,
return `StereoDraw::Multiview` with a single frame that presents one
shared render target. Describe the per-eye extent. The device allocates
both color and depth layers and the host projects each layer into its eye.

The dedicated queue currently supports direct draws with one instance at
index zero. Render targets have one mip level. They can be read back as
two vertically stacked views. Use separate textures for sampled assets,
uploads and storage. Both presentation draws use the existing fullscreen
pipeline. Use the direct path below to skip both draws.

A multiview profile reports scene and presentation intervals **per pair**.
The scene uses one pass and the presentation interval includes both
fullscreen draws. The two-pass profile reports **per eye**. Compare
runtime frame counters under matching conditions. Doubling per-eye
percentiles does not give a per-pair percentile.

### Render directly into OpenXR images

```powershell
bun game/quest/vulkan/tracking.mjs --quest --multiview --direct --profile --run
bun game/quest/vulkan/tracking.mjs --tracking --multiview --direct
```

The first command installs **Exact Vulkan Direct** (`dev.exact.vulkan.direct`).
The second uses the Windows OpenXR runtime. Omit `--multiview` to use
separate eye swapchains. Omit `--direct` to compare the same scene with
the existing shared texture path. The offscreen example has no runtime
swapchain. The Vulkan driver test `direct_rendering_uses_only_the_acquired_image`
checks direct attachment readback on a local GPU.

Call `Headset::run_direct` with a callback that accepts the stereo frame
and the runtime color format. Match the pipeline and texture to that format
and the eye extent. For each submission declare a new single-sample color
texture with only `TextureUsage::RENDER_ATTACHMENT` and a single view.
For single-sample drawing, clear and store that view directly. For MSAA,
use it as the resolve destination of a clearing pass and discard the
multisample source. Omit the `Present` command in both cases. The runtime
color handles are local to the submission. They may
use the same indices on the next frame. Keep the depth buffer and pipeline
as ordinary persistent resources.

The runtime supplies the color storage. The host retains the view through
queue completion and returns the image to OpenXR in color attachment
layout. The profile checks scene intervals alone on this path. Do not
request `time_presentations` because there is no final draw.

### Resolve 4x MSAA directly on standalone Quest

    bun game/quest/vulkan/tracking.mjs --quest --multiview --direct --foveated --msaa4 --profile --run

This installs **Exact Vulkan MSAA 4x** (`dev.exact.vulkan.msaa4`). The scene
uses four samples for color, depth and the render pipeline. The resolve
writes one sample per pixel to the acquired OpenXR image during that
same pass. The runtime density map stays attached. The profile reports
the scene sample count and includes the resolve in the scene interval.

Look at the floor lines and controller rays while leaning. Check both eyes
for gaps, shimmer or flicker. Omit `--msaa4` to compare the same
foveated scene at one sample per pixel. Omit `--foveated` to test without a density map. The two-pass
variant works without `--foveated` and `--multiview`.

For this configuration the Android headset must grant
`Capabilities::TRANSIENT_ATTACHMENTS`.
Use `RENDER_ATTACHMENT | TRANSIENT` on the private multisample
textures, clear them and discard them at the end of the pass. Declare the
runtime view with only `RENDER_ATTACHMENT` and one sample. The launcher
rejects a completed run with a different resolve mode or sample count.

### Check 4x MSAA on Windows

    bun game/quest/vulkan/tracking.mjs --offscreen --multiview --msaa4
    bun game/quest/vulkan/tracking.mjs --tracking --multiview --direct --msaa4

The offscreen check compares the resolved images from both stereo modes
at two poses. It also checks that each image differs from the single-sample
reference rendered in the same run. The second command runs the direct
resolve on a Windows headset. Omit `--multiview` to use two eye swapchains.

Windows Vulkan offscreen views, same synthetic poses and shader.

| Scene samples | Left | Right |
|---|---|---|
| 1x | ![Left](examples/tracking/left.png) | ![Right](examples/tracking/right.png) |
| 4x | ![Left resolved](examples/tracking/left-4x.png) | ![Right resolved](examples/tracking/right-4x.png) |

### Fixed foveation on standalone Quest

```powershell
bun game/quest/vulkan/tracking.mjs --quest --multiview --direct --foveated --profile --run
```

This installs **Exact Vulkan Foveated** (`dev.exact.vulkan.foveated`).
The app requests a fixed medium profile. It keeps the same eye dimensions
and single-sample targets as the direct test. The runtime supplies a
two-layer fragment density map for each color image. The scene pass uses
that map to shade the edges at lower density. No eye tracking is required.

Check the center and edges of each eye while moving your head. Look for
missing tiles, flicker or uneven sharpness between eyes. The launcher
requires confirmation of the foveated path after GPU completion. With
`--profile`, it reports the observed VrApi `Fov` levels when available.
The first sample can precede the profile taking effect. Compare
with the same command without `--foveated` for ordinary direct rendering.

Use `android::run_foveated` with a multiview manifest and call
`Headset::run_direct` in its callback. This path requires OpenXR Vulkan
foveation, profile configuration and swapchain updates, plus Vulkan
dynamic rendering and `VK_EXT_fragment_density_map` with support for
non-subsampled images. A missing feature returns an error. The app can
open a new ordinary session if it wants to continue without foveation.

### Measure the 90 Hz path

```powershell
bun game/quest/vulkan/tracking.mjs --quest --profile --run
```

This builds **Exact Vulkan Profile** (`dev.exact.vulkan.profile`) as a
separate development app. Repeat the same gestures as in the tracking
check. The profile requests an advertised rate near 90 Hz after session
begin, and requires Vulkan timestamp support. Other apps and the ordinary
tracking check keep the runtime default.

The 20-second run excludes the first two seconds from the measurements
and reserves the last second for asynchronous GPU replies. The report
includes focused, head-tracked pairs with a runtime display rate within
0.1 Hz of 90 and a predicted period within 0.1 ms of 11.11 ms. The check
requires at least 1,350 complete timed pairs (15 seconds' worth) during
that 17-second window. It also requires the usual controller checks.

- Predicted time gaps are differences between consecutive eligible display
  times. An ineligible pair breaks the sequence. The launcher reports stale
  frames and tears separately from VrApi samples still present in the
  process log. Rotation can truncate this sample and some runtimes omit it.
- In two-pass mode GPU figures pool both eyes from complete pairs.
  Each interval runs from top to bottom of the pipeline. Scene rendering
  and the final draw into the runtime image can overlap. Do not add the
  percentiles or treat a GPU interval as whole-frame time.
- The report gives nearest-rank p95, p99 and maximum values in milliseconds.
  It checks measurement coverage. It sets no performance regression limit.

For another app, open the headset with `Capabilities::TIMESTAMP_QUERIES`
and call `Headset::time_presentations` with a pass id distinct from any
render or compute pass in the frame. Match each `ReplyBody::PassTime`
against the original eye submission in `StereoFrame::submissions`.
`Headset::prefer_refresh_rate` is independent of timing. The runtime
can decline a request. Read `StereoFrame::display_hz` and `period` to
check the reported display rate and predicted app cadence.

### Tracked game scenes

Call `Headset::use_floor` before starting the session to share floor-relative
tracking with the GL host. With no floor request the origin stays in LOCAL.
Use `run_direct_with_haptics` for the direct path with controller feedback.
Its last callback argument accepts the same pulse requests as the GL host
and ignores them while unfocused.

A depth-only shadow pass may precede the direct color pass. Use the same
light matrix in both views. A single-sample depth attachment with texture
binding exposes layer zero to the comparison sampler. The projection
pass still renders both eyes. Keep the shadow map separate from the
transient eye depth buffer.

Pass `cargoFeatures` to the Android builder to enable Cargo
features for a particular app. The default is an empty list.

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

### Check Vulkan multiview offscreen

On Windows, run `bun game/quest/vulkan/tracking.mjs --offscreen --multiview`.
This bakes each shader separately, renders the same poses on the same local
Vulkan driver and checks all four PNGs against the two-pass baseline. Set
`EXACT_VK_VALIDATE=1` to require the Khronos validation layer for multiview.
The stereo shader reads two matrices using the Vulkan view index. Both
views share the vertex buffer, scene pass and draw call.

Windows Vulkan offscreen views with synthetic tracking, left and right.

| Left | Right |
| --- | --- |
| ![Left eye](examples/tracking/left.png) | ![Right eye](examples/tracking/right.png) |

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

### Prepare persistent resources

After registering the manifest, a direct renderer can call
`Headset::prepare_direct` with a closure that builds a resource-only
`Frame` for the supplied color format. Upload geometry and textures and
create pipelines here. Keep size-dependent targets and swapchain bindings
in the drawing callback. Preparation waits for completion before XR frame
pacing starts. Its replies stay separate from the first stereo submission.

### Android pipeline cache

The packaged Vulkan activity supplies the app-private cache directory.
After direct preparation the host saves the driver's bounded envelope
before pacing starts. A later process can reuse it on the same adapter
and driver. The OS may evict this file. Cache misses, damaged envelopes
and write failures leave the cold path available. The log distinguishes
loading an envelope from driver-reported pipeline hits. Only a complete
set of reported hits on a loaded cache qualifies as warm.

## Validate a live session

For desktop set `EXACT_XR_VALIDATE=1` before running the tracking probe.
For Quest set `EXACT_XR_VALIDATION_LAYER` to an absolute path to the arm64
Khronos validation shared library before building a Vulkan development APK.
On Windows, if no system validation layer is installed, set `VK_LAYER_PATH`
for the probe process to the directory containing the x64 Khronos layer
manifest and its matching DLL. Check `vulkaninfo --summary` for the layer.
VirtualDesktopXR supplies its own timeline feature. The host selects fence
completion and waits for runtime queue work only until first submission.

Run the direct multiview probe. Check the device log for `Vulkan live validation
enabled`, focused stereo submissions and `Vulkan live validation complete`
after a normal exit. Inspect warnings separately. Errors fail the run. A
forced stop cannot certify teardown. Unset the variable and rebuild before
taking timings. The layer is never packaged by default.

## Focus and loss

Use `run_direct_with_focus` for audio, clocks and interaction cancellation.
The focus callback starts with false. It receives changes before the next
render callback, even while the compositor skips rendering. Unfocused
input has no active controllers. A focused session can still lose tracking
of either hand. Require a new press before beginning a new grab.

On Android a destroyed activity requests exit. The render loop observes a
three-second deadline between runtime calls after requesting exit. It
cannot interrupt a blocked OpenXR or driver call. A replacement activity
waits off the UI thread for the previous renderer. Loss of the session,
instance or device ends the run. Reopen the whole session and device,
including action bindings, swapchains and GPU resources. After a failed
drain the process must restart before another session can enter.
