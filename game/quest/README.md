# OpenXR games on Quest and Windows

Use `exact-game-xr` for tracking and controller input on any test host.
The `exact-game-quest` crate runs the same game on two platforms.

| Host | Graphics | Audio | Entry point |
| --- | --- | --- | --- |
| [Standalone Quest](#android-host) | EGL and OpenGL ES 3 | AAudio | `run` |
| [Windows PC VR](#windows-pc-vr) | WGL and OpenGL 4.3+ | WASAPI | `pcvr::run` |

A game that doesn't register XR keeps its existing save schema.

## Simulation

1. Append `.list(exact_game_xr::list())` to the game's registration. Insert
   `XrInput::default()` as a resource at setup.
2. Queue each tracking sample with `sample.queue(&mut sim)?` before advancing
   the simulation. In a test, set the head, grip and aim poses, mark each
   tracked controller active and tracked, and set its button bits.
3. Call `XrFrame::read(world, input)` once per tick. It consumes the samples
   in order. A press and release between two ticks produce both edges.
   The last pose and held buttons survive a save. See the [input tests](../xr/tests).
4. Use `XrStage` to map world coordinates to tracking space. Positions use
   metres with +Y up and forward along −Z. The host prefers LOCAL_FLOOR, then STAGE.
   When only LOCAL is available, the host estimates a floor 1.6 m below
   the origin. Only changes to the chosen space trigger a recenter.
   On an active controller, a pose gap shorter than 100 ms preserves only
   actions still held. The stick stops immediately. An inactive controller
   or an expired gap releases all actions and invalidates tracking.
   Check the tracking flags before using a pose. The host increments
   `recenters` on the first tracking sample at or after the effective
   change time reported by OpenXR.

## Windows desktop simulator

Run these from the engine root with a Windows OpenGL 4.3 driver. No OpenXR
runtime, loader or headset is needed. The first command opens a window.
Scripts and replay use a hidden WGL window.

```powershell
bun game/quest/pcvr.mjs --sim
bun game/quest/pcvr.mjs --sim --script game/quest/examples/tracking.xr --record first.xrt --save first.png
bun game/quest/pcvr.mjs --sim --replay first.xrt --save replay.png
```

![Tracking example, Windows simulator](examples/tracking.png)

Route a game's `--sim` arguments to `pcvr::simulator::run::<YourGame>(&args)`
as in [the example](examples/pcvr.rs). It calls Game::update with tracking
samples and draws a single 1200 × 800 head view with scene panels. A script
advances at 90 Hz and draws the final state. Use the stereo smoke test and a
tracked run for binocular, compositor and physical comfort checks.

| Controls | Action |
| --- | --- |
| 1 / 2 / 3 | Select head, left or right controller |
| WASD, Q/E, Shift | Move, lower/raise, move precisely. Head translation carries both hands |
| Right drag, Z/X | Turn and pitch, roll |
| Left click, F/J, G/H | Selected trigger, left/right triggers, left/right grips |
| Arrow keys, C/V, M, R | Left stick, selected face buttons, menu, recenter |
| P, N, T | Freeze updates, advance 8.33 ms, quarter speed |
| B, F5/F9, F12, Esc | Toggle game guides, remember/restore poses in memory, save simulator.png, exit |

The title reports scene, selected pose, distance from head to hand, tick and
frame interval. Scripts use one command per line, with # for comments.
Positions are metres in tracking space. Start with [tracking.xr](examples/tracking.xr).

| Command | Meaning |
| --- | --- |
| `head at X Y Z`, `left rotate YAW PITCH ROLL` | Set head or either hand position or rotation in degrees. Moving a hand resets aim to grip |
| `right aim X Y Z` | Point at a position. A hand's aim stays independent of its grip |
| `left grip on`, `right trigger off` | Hold or release grip, trigger, menu, primary or secondary. Use tracked for tracking loss |
| `left stick X Y`, `recenter` | Stick axes in [-1,1] or increment the reference-space counter |
| `focus off`, `guides on` | Simulate focus changes or toggle game-supplied guides |
| `step N`, `expect LABEL` | Run N frames, assert Game::performance_scene |

## Local input recording

Both Android graphics hosts use the same private one-launch marker. In a
Vulkan game, call `Headset::take_recording` before entering the loop. Start
`Capture` only when it returns a file. After the simulation update, enqueue
a trace frame with the input, predicted time, `focused`, `focus_epoch`, tick,
scene and deterministic digest. Keep the writer until session teardown,
even when enqueue reports saturation. The epoch counts transitions between
renderable frames too. Use the same replay ID as the desktop simulator.

Motion data is private. Leave capture off until the player asks. Keep traces
outside source control. No microphone, camera image or network service is
involved. Recording adds CPU and disk work, so measure performance separately.

- On Windows set `EXACT_XR_RECORD` to a new file for a live OpenXR launch.
  Unset it afterward. The simulator accepts `--record NEW_FILE`.
- On a debug Quest build run `adb shell run-as PACKAGE mkdir -p no_backup`,
  then `adb shell run-as PACKAGE touch no_backup/record-next`. The next
  cold launch consumes the marker and replaces `no_backup/session.xrt`.
  Remove the marker before launch to cancel. Quit normally and copy with
  `adb exec-out run-as PACKAGE cat no_backup/session.xrt` using binary-safe
  output. Windows PowerShell text redirection can corrupt the file.
- Use `--sim --replay FILE --until N --save frame.png` for a 1-based prefix.
  Omit --until to check the entire stream. Replay starts from Game::new with
  the recorded predicted times, focus transitions and complete XrInput samples.
  It checks the scene, tick and optional state digest after each update.
  Use the same initial save, seed and game configuration. Override replay_id
  for compatibility, replay_tick for progress and replay_digest for deterministic
  state. The format stores inputs, not arbitrary external state or rendered video.
  Set EXACT_XR_BUILD when building the APK to include revision identity.

A bounded writer stops at 108,000 frames or when it cannot keep up. A damaged
tail fails validation. Replay a shorter complete prefix after an abrupt stop.
The [Exact3 VR skill](skills/exact3-vr/SKILL.md) covers large feature slices,
recording and local measurement. Install its directory in your agent's skills folder.

## Windows PC VR

Use x64 Windows, an OpenGL 4.3 or newer graphics driver, Rust with the
MSVC toolchain, and Bun. Select a Windows OpenXR runtime that advertises
`XR_KHR_opengl_enable`. Connect the headset to that runtime before launch.
For a Quest using Virtual Desktop, connect to the PC in the headset and
use VDXR as the active OpenXR runtime. The host leaves the system runtime
selection unchanged.

Run the [tracking example](examples/pcvr.rs) from the engine root.

```powershell
bun game/quest/pcvr.mjs          # build the example and stage its loader
bun game/quest/pcvr.mjs --probe  # check the headset, WGL context and shaders
bun game/quest/pcvr.mjs --run    # start an immersive session
```

The script verifies the SHA-256 of the Khronos Windows loader archive
and stages the x64 DLL beside `game/target/debug/examples/pcvr.exe`.
On startup, the console reports the runtime, headset and graphics driver.
An unavailable headset means that the loader reached the runtime but the
runtime could not supply a head-mounted display. Connect it and retry.
A successful session logs `FOCUSED` and `submitted stereo frame`.

The example places five blocks in front of you. The left controller is
blue and the right is red. Each ray follows the controller's aim. Pull
a trigger to turn the controller gold and request one vibration. Press
Menu to exit. On Index, left B acts as Menu. The host suggests Touch,
Touch Plus when available, Valve Index, Vive wand, Windows motion and
Khronos simple controller bindings. The runtime chooses the active profile.

### Add PC VR to a game

Depend on `exact-game-quest` for Windows and Android. Keep the JNI entry
point Android-only and share the `Game` implementation, rendering and
simulation between hosts. Use a Windows executable as the PC entry point.

```rust
fn main() -> exact_game_quest::Result<()> {
    exact_game_quest::pcvr::run::<App>()
}
```

After building, stage the loader in your game's Bun packaging script.
For a sibling engine checkout and a game named `room`, use

```js
import { stagePcVr } from "../exact3/game/quest/pcvr.mjs";
await stagePcVr("target/debug/room.exe");
```

`pcvr::run` owns the calling thread until the runtime ends the session
or the game returns true from `should_exit`. Start it on a thread with
no current WGL context. Its hidden window supplies a device context for
OpenXR. The headset is the only display. Select the headset as the
Windows default audio output before opening a sounding game. The audio
adapter sends stereo to the front channels of that device.

The Windows hardware tests below run without a headset. One renders two
views and reads back the projected positions and sRGB values. The other
opens the default output with silence and waits for a callback.

```powershell
cargo test --manifest-path game/Cargo.toml --locked -j4 -p exact-game-quest --lib -- --ignored --nocapture
```

## Android host

Build the game library as both `rlib` and `cdylib`. The activity creates a
current EGL context on its render thread. Export the entry point below
with your game type in place of `App`.

```rust
use exact_game_quest::{self as quest, jni};

#[unsafe(no_mangle)]
unsafe extern "system" fn Java_dev_exact_quest_QuestActivity_run(
    env: *mut jni::JNIEnv,
    activity: jni::jobject,
    display: i64,
    config: i64,
    context: i64,
) {
    // The activity keeps its thread and current context until this returns.
    if let Err(error) = unsafe { quest::run::<App>(env, activity, display, config, context) } {
        quest::log(true, &error.to_string());
    }
}
```

## Shared frame loop

Implement `exact_game_quest::Game`. Create geometry and textures in `new`. In `update`, route interactive
panels with `Pointers::route` before queuing the sample. Compute the step
count with `Clock::steps(time, hz)`, then call `sim.advance` once. Deliver
live effects once per update. The vibration callback accepts a pulse such
as `{"xr":{"hand":"right","amplitude":0.4,"seconds":0.02,"frequency":0}}`.
Use one flat `xr` object with a literal `left` or `right` hand, amplitude and
seconds. Frequency is optional. Unknown, malformed or duplicate fields
reject the entire request on the simulator and headset.
Both hosts call `focused(false)` at initialization, then report each change.
Replay restores focus cycles between samples, including desktop window switches.
For audio, pass an `AudioPull` to `audio`, forward focus changes to
`set_foreground` and call `poll` on each update.

Separate eye passes use 24-bit depth. Windows requests 4× MSAA with
2× and single-sample fallbacks. Android uses single-sample colour for
separate passes. Use `scene::camera` for each asymmetric frustum. The optional
`scene::Renderer` draws indexed meshes. Render the shadow map once per
update and share it across the views. Set `Draw::opaque` only for solid
materials. The default alpha pass handles cutouts. Use
`Draw::blend` for translucent materials that need back-to-front ordering
and depth testing without depth writes.
Set `roughness`, `metallic` and `double_sided` from the material.

Solid opaque draws with no texture and a zero grid skip the texture lookup.
Mesh uploads use 16-bit indices when every index is below 65535.
For a model with multiple opaque materials, use `Renderer::upload_shadow`
to upload a single position-only mesh in model space. Set the first draw's
`shadow` to `Shadow::Proxy(id)` and the remaining draws to `Shadow::None`.
Only combine parts that share a transform, culling mode and visibility.
Restore the default `Shadow::Mesh` on each part when those conditions change.

### Desktop image quality

Windows requests OpenXR 1.1 with a 1.0 fallback and requests 90 Hz only
when the active runtime offers it. The default `Game::pc_eye_scale` is 1.0.
Larger values request supersampling capped at the runtime maximum.
The host can use multiview when both required OVR extensions are present.
Otherwise it resolves each eye separately into a runtime texture.

### Quest stereo rendering

Keep `draw` for Windows and the Android fallback. For single-pass stereo,
implement two more methods on your game.

```rust
fn multiview(&self) -> bool {
    self.renderer.supports_multiview()
}

fn draw_stereo(&self, gl: &glow::Context, eyes: &[xr::View; 2]) -> Result<()> {
    let views = eyes.each_ref().map(|eye| scene::camera(eye, 0.025, 35.));
    self.renderer.draw_stereo(gl, views, &self.draws)
}
```

On supported Android devices the host uses a two-layer array swapchain.
The GPU resolves 2× MSAA into each layer by default. Return 4 from
`Game::samples` to try 4× first. The host first tries dynamic
foveation up to high and requests 1.2 times the recommended dimensions,
capped by the runtime. It checks the attachments with an acquired image.
If that fails it tries multiview at recommended dimensions, then separate
eye passes. OpenXR still receives a single-sample image for each eye.

Where supported, the session requests sustained high CPU performance and
72 Hz by default. Override `Game::quest_refresh_hz` to request 90 Hz. Each
session checks the available rates, tries the preferred mode, then tries
72 Hz before leaving the runtime in control. The request is asynchronous.
Look for a refresh change event and the denominator of VrApi FPS to
verify the mode. Check `adb logcat -s exact-xr VrApi` for the selected target and
submission rate. Every two seconds the host reports mean, p95 and maximum
wall times in microseconds for frame pacing, game update, eye acquisition,
encoding (including page preparation), and total time through submission
excluding the frame wait. Use the compositor counters to check stale frames.

### On-device performance capture

Both development activities support private logs. Vulkan projection records
count successful submissions and report the maximum host work between
`xrBeginFrame` and the call to `xrEndFrame`. The wait and compositor time
are excluded. Blocks close at 180 projections, session transitions, a
change of nominal rate, or teardown. The budget uses each predicted period.

Pass `performanceLog: true` to the development APK builder to keep a local
performance history. The Android activity starts a separate logcat reader
filtered to this PID and the exact-xr and VrApi tags. It needs no additional
permissions. Files live in the package's private no-backup directory.
List them with `adb shell run-as PACKAGE ls no_backup/performance`.
There are up to eight launches and two 2 MiB segments per launch. The
older segment ends in `.1`. Logcat buffers its writes, so the latest few
seconds may still be in the live log when a process is stopped.

Use `Game::performance_scene` to tag windows with a short stable label.
Keep personal data out of labels and diagnostic messages. Scene, focus
and rate changes end a timing window. The reported CPU over-budget count
uses host time from update through submission, excluding the frame wait.
Use VrApi to measure actual compositor staleness and tears.

### Multiview viewport

`Game::viewport_scale` defaults to 1. A game can temporarily use a centered
subregion of the multiview texture without changing its FOV or reallocating
the swapchain. The host clamps each dimension to 50–100% and submits the
same rectangle that GL drew. Separate eye passes and page layers stay full size.

### Page panels

Use `Game::page_layers` to return a slice of `pages::PageLayer`. Each layer
pairs a tracked-space `Panel` with a pixel rectangle from a top-down sRGB
texture. The application supplies the pixels. The host does not interpret
Contract or intercept input. Route presses using the same panel poses and
`Pointers::route`. Leave noninteractive labels out of the target list.

For sharp text, keep logical hit coordinates and rasterize at twice that
density. A menu and an order board can show different regions of one page.
Increment the revision after changing the texture. The host copies each
changed rectangle into a single-sample OpenXR quad on the GPU. Moving a
layer or its pointer reuses the image. Identical pointer crops can share a
swapchain. A bounded cache keeps recently used sizes across layout changes. On Quest, distant quads can request
extra filtering through `XR_FB_composition_layer_settings`.

Use `Game::reserve_pages` to allocate common quad dimensions before the frame
loop. The host tries up to eight entries and retries failed allocations on
demand. Only set `PageLayer::opaque` for crops whose pixels all have full
alpha. The host keeps a margin for head motion and omits quads wholly outside
both views. When no underlay is visible it submits an opaque projection.

Keep scene copies for captures, unsupported formats and layer limits.
When `compose_pages(true)` runs, remove the scene copies of overlays.
For each `under` layer keep the corresponding rectangular mesh and set
`Draw::window` to true. It writes transparent black with depth testing so
objects in front still cover the panel. Rebuild that draw list on every
update. After a rejected quad submission, the next submitted projection
uses scene panels. Skipped frames leave this fallback pending. Three rejected
quad submissions disable quads for that session. Only a successful submission
with visible quads resets the count. Check `exact-xr` for quad sizes and
fallback reasons.

## Quest development APK

Install Bun, the Rust `aarch64-linux-android` target, Android SDK platform
34 or newer, build tools, NDK and a JDK. Set `ANDROID_HOME`,
`ANDROID_NDK_HOME` and `JAVA_HOME`. Use the standard Android debug
keystore in the Android user directory. The first build downloads the
pinned Khronos loader from Maven Central and verifies its SHA-256.

Run a Bun script from the game's Cargo workspace with a checked-in
`Cargo.lock`. Set `library` to the Rust library name with underscores.

```js
import { quest } from "../exact3/game/quest/build.mjs";
await quest({
  id: "dev.example.room",
  title: "Room",
  library: "room",
  run: process.argv.includes("--run"),
});
```

The output is `target/quest/game.apk`. With `--run` the script installs
it and requests launch. Check `adb logcat -s exact-xr` for a focused
session, two active controllers and submitted stereo frames. Test focus
loss, resume, recentering and each hand's vibration on a tracked headset.

Run these checks from the engine root.

```sh
cargo test --manifest-path game/Cargo.toml --locked -j4 -p exact-game-xr -p exact-game-math -p exact-game-quest
cargo check --manifest-path game/Cargo.toml --locked -j4 -p exact-game-quest --target aarch64-linux-android
```
