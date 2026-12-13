# Local performance checks

Use the game's local benchmark entry if available. Keep the reference fixed while iterating. Match device, build profile, refresh rate, eye dimensions, sample count, workload and render path. Compare clocks and thermal conditions where available. Stop if a playtest is active.

Exercise cold entry, moving controllers, a busy scene, repeated UI changes and focus return. Check the rendered state or haptic count so a skipped interaction cannot appear faster. Compare p95, p99 and worst frame with the reference. Investigate repeated changes above noise. Budget in milliseconds is 1000 divided by actual refresh rate.

Keep synchronized offscreen GPU completion separate from CPU submission and live compositor counters. For a real playtest split startup, scene switches, focus loss and sustained play. Report duration, stale frames, tears and sampling limits. Use a per-action benchmark for short hitches that one-second samples can hide.

## Unworn Quest 3 runs

Always prepare unattended OpenXR tests for a stationary, unworn headset. Use the user's existing confirmation for the batch. If a playtest is active, stop. Leave ordinary APKs, on-head tests, tracking tests and sleeping-device offscreen checks unchanged.

1. Use a separate development package that supplies scripted poses. In its isolated manifest set `android:required="false"` on `android.hardware.vr.headtracking`. Keep version 1. Check the signed APK with `aapt dump badging` for `uses-feature-not-required` on that feature. This prevents the 6DoF launch check in low light. Pausing Guardian alone still leaves that check in place.
2. Pin ADB to one device. Read `adb shell getprop debug.oculus.guardian_pause` and `adb shell content call --uri content://com.oculus.rc --method GET_PROPERTY`. Record the original value (including empty) and `set_proximity_close` before changing either. If proximity is open, send `adb shell am broadcast -a com.oculus.vrpowermanager.prox_close`. Wake with `adb shell input keyevent KEYCODE_WAKEUP` if asleep.
3. In a try/finally block covering every change, temporarily run `adb shell setprop debug.oculus.guardian_pause 1` and check the readback. Back out of a stale `LaunchCheckRequires6dofDialogActivity` with one `KEYCODE_BACK` and relaunch the scripted APK from Home. Leave unrelated prompts alone. Use a bounded driver. Require focused stereo submissions and matching simulation checkpoints.
4. Stop the test app in cleanup, restore the original property (for empty, run `adb shell "setprop debug.oculus.guardian_pause ''"`) and send `adb shell am broadcast -a com.oculus.vrpowermanager.prox_far` only if you changed proximity. Verify both values, also after failure or reconnection, before anyone wears the headset. Never leave Guardian paused for play.

Keep these runs separate from real pose and controller qualification. See Meta's [optional head tracking](https://developers.meta.com/vr/documentation/unity/unity-ovrcamerarig/) and [scriptable testing](https://developers.meta.com/vr/documentation/android-apps/spatial-sdk/ts-scriptable-testing/) documentation.
