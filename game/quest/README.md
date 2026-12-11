# Standalone Quest games

Use `exact-game-xr` for tracking and controller input on any test host. Add
`exact-game-quest` as an Android dependency for the OpenXR session, stereo
OpenGL ES 3 rendering, controller vibration and AAudio output. A game that
doesn't register XR keeps its existing save schema.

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
   metres with +Y up and forward along −Z. The host requests STAGE, then
   LOCAL if STAGE is unavailable. LOCAL has no guaranteed floor height.
   Check the tracking flags before using a pose. A recenter increments
   `recenters`.

## Android host

Build the game library as both `rlib` and `cdylib`. Implement
`exact_game_quest::Game` in an Android-only module. The activity creates a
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

Create geometry and textures in `new`. In `update`, route interactive
panels with `Pointers::route` before queuing the sample. Compute the step
count with `Clock::steps(time, hz)`, then call `sim.advance` once. Deliver
live effects once per update. The vibration callback accepts a pulse such
as `{"xr":{"hand":"right","amplitude":0.4,"seconds":0.02,"frequency":0}}`.
For audio, pass an `AudioPull` to `audio`, forward focus changes to
`set_foreground` and call `poll` on each update.

The host calls `draw` twice with the eye framebuffer and viewport bound.
Use `scene::camera` for each asymmetric frustum. The optional
`scene::Renderer` draws indexed meshes. Render its shadow pass once per
update and share the resulting map across the views. The host uses
single-sample colour and 24-bit depth. The renderer's objects live until
the EGL context is destroyed.

## Development APK

Install Bun, the Rust `aarch64-linux-android` target, Android SDK platform
34 or newer, build tools, NDK and a JDK. Set `ANDROID_HOME`,
`ANDROID_NDK_HOME` and `JAVA_HOME`. Use the standard Android debug
keystore at `~/.android/debug.keystore`. The first build downloads the
pinned Khronos loader from Maven Central and verifies its SHA-256.

Run a Bun script from the game's Cargo workspace with a checked-in
`Cargo.lock`. Set `library` to the Rust library name with underscores.

```js
import { quest } from "../exact3/game/quest/build.mjs";
await quest({
  id: "dev.example.kitchen",
  title: "Kitchen",
  library: "kitchen",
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
