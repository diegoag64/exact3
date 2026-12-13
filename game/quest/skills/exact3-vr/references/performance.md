# Local performance checks

Use the game's local benchmark entry if available. Keep the reference fixed while iterating. Match device, build profile, refresh rate, eye dimensions, sample count, workload and render path. Compare clocks and thermal conditions where available. Stop if a playtest is active.

Exercise cold entry, moving controllers, a busy scene, repeated UI changes and focus return. Check the rendered state or haptic count so a skipped interaction cannot appear faster. Compare p95, p99 and worst frame with the reference. Investigate repeated changes above noise. Budget in milliseconds is 1000 divided by actual refresh rate.

Keep synchronized offscreen GPU completion separate from CPU submission and live compositor counters. For a real playtest split startup, scene switches, focus loss and sustained play. Report duration, stale frames, tears and sampling limits. Use a per-action benchmark for short hitches that one-second samples can hide.

## Unworn Quest 3 runs

Always prepare unattended OpenXR tests for a stationary, unworn headset. Use the user's existing confirmation for the batch. If a playtest is active, stop. Leave ordinary APKs, on-head tests, tracking tests and sleeping-device offscreen checks unchanged.

1. Use a separate development package that supplies scripted poses. In its isolated manifest set `android:required="false"` on `android.hardware.vr.headtracking`. Keep version 1. Check the signed APK with `aapt dump badging` for `uses-feature-not-required` on that feature. This prevents the 6DoF launch check in low light. Pausing Guardian alone still leaves that check in place.
2. Pin ADB to one serial. Run `bun scripts/quest-handoff.mjs SERIAL check` from this skill's directory. Save its original Guardian value (`empty` or `0`) and serial outside the driver before any change. If the detector is already overridden or a developer setting is on, stop and resolve it before starting. Never infer physical sensor control from `set_proximity_close=false`.
3. Enclose **all** overrides in the driver's try/finally block. Inside the try, send `adb -s SERIAL shell am broadcast -a com.oculus.vrpowermanager.prox_close`, wake if asleep and temporarily set `debug.oculus.guardian_pause` to `1`. Verify the readback. Back out of a stale LaunchCheckRequires6dofDialogActivity once and launch from Home. Leave unrelated prompts alone. Use a bounded driver and require focused submissions and simulation checkpoints.
4. In finally stop the isolated app. Even if stopping it fails, run `bun scripts/quest-handoff.mjs SERIAL restore empty` (use `0` for an original zero). This restores Guardian, sends `com.oculus.vrpowermanager.automation_disable` and checks the power service. **Never use prox_far for cleanup.** It forces the headset to stay unmounted. After a disconnect or killed driver, reconnect the same device and repeat the recorded restore command before any other run.
5. Require a successful read-only `check` before inviting the player back. In `adb -s SERIAL shell dumpsys vrpowermanager`, virtual proximity must be DISABLED and ProxDonDetector enabled. Check that Guardian, developer overrides and auto-sleep are back to normal. Leave the physical sensor in charge. No forced sleep or wake to simulate a successful handoff. If verification fails, report the exact state and keep live launch blocked.

Keep these runs separate from real pose and controller qualification. See Meta's [optional head tracking](https://developers.meta.com/vr/documentation/unity/unity-ovrcamerarig/) and [scriptable testing](https://developers.meta.com/vr/documentation/android-apps/spatial-sdk/ts-scriptable-testing/) documentation.
