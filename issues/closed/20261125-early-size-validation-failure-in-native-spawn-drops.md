# Early size-validation failure in native spawn drops WindowSurface on the world thread instead of retiring it to the main thread

**Status:** Closed
**Systems:** game/native window startup and surface ownership
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Validate display pixel dimensions on the caller thread before creating a surface or spawning the world thread, and wrap in-transit window surfaces in `Handed` so any early exit retires them to the main thread.
**Severity:** P2
**Related:** LLP 1184 (Mid-flight cancellation and teardown)

Verification: verified by reading.

1. **Location.** At `ae43d6e8`, in `game/native/src/window.rs:198-224` (`App::open`) and `game/native/src/lib.rs:270-276` (`spawn`), with `Command::parse` at `game/native/src/lib.rs:125-130, 145, 150` and `Session::pixels` at `game/session/src/lib.rs:42, 474-477, 1008-1013`.
   - `App::open` creates `surface: WindowSurface` on the main thread (`game/native/src/window.rs:198`), moves both `surface` and `renewal` by value into the `display` closure (`window.rs:215-221`), and transfers that closure onto the `"world"` thread via `spawn` (`window.rs:224`, `lib.rs:300`).
   - Inside the `"world"` thread (`game/native/src/lib.rs:275`), `let display = display(start::sized(seed).pixels(points, scale)?)?;` evaluates `Session::pixels(points, scale)?` **before** calling `display`. When `pixels` returns `Err(invalid_size)`, `?` exits early without invoking `display`; after `tell(Note::Stopped(...))` (`lib.rs:298`), the `"world"` thread drops the uncalled `display` closure — and thus `WindowSurface` — directly on the `"world"` thread.
   - In the same closure (`game/native/src/window.rs:216`), `Gpu::for_window(surface, pixels)?` (`game/native/src/display.rs:171-178`) also moves `surface` into `ready(WgpuDevice::for_window(surface, ...))?`; if the outer `Result` ever returns `Err` (i.e., `Poll::Pending`), `surface` is dropped inside `ready` on the `"world"` thread before `Gpu::window` can call `renewal.retire(surface)`. (Under debug `Seed::HeldMakesTwice`, a failure at `lib.rs:273` exits before `display` in the same way.)

2. **Reachable trigger.** From `exact_game_native::run` (`game/native/src/lib.rs:170`):
   - Pass CLI flags accepted by `Command::parse` (`v.is_finite() && *v > 0.0` at `lib.rs:128`) whose rounded pixel size (`View::size_pixels`, `game/core/src/view.rs:374-377`) falls outside `1..=8192` (`MOST = 8192`, `game/session/src/lib.rs:42, 1008-1013`), or overflows `f32` to infinity — for example `--held --window --size 0.1x0.1` (`0x0` px), `--held --window --size 10000x10000`, or `--held --window --size 100x100 --scale 100`. Because `command.held` is `true`, `App::open` (`window.rs:203-205`) leaves `command.size` and `command.scale` untouched.
   - For a live window (`!command.held`), opening a window whose initial `window.inner_size()` is `0x0` or exceeds `8192` px (e.g., `--size 5000x5000` on a `2.0` scale display) writes those dimensions into `command.size`/`command.scale` (`window.rs:199-205`), hitting the same `pixels` refusal on the `"world"` thread.

3. **Actual vs. expected result.**
   - *Actual:* `WindowSurface` is dropped on the `"world"` thread instead of being retired via `Renewal::retire` (`game/native/src/display.rs:49-52`) for the main thread (`Side`) to drop.
   - *Expected:* `WindowSurface` is always dropped on the main thread before its `Window`. This invariant is stated in `gpu/wgpu/src/window.rs:12-15` (surface created on the main thread must be given back to be dropped on that thread before the window), `game/native/src/display.rs:18-21, 144-147, 202-217`, and enforced by `Seed::ConstructionDrops` in `game/native/tests/turns.rs:705-728` — which currently bypasses `spawn` by calling `Gpu::window(Err(...), renewal)` directly (`turns.rs:655-667`).

4. **Verification and siblings.** Verified by reading the complete call path from `exact_game_native::run` through `Command::parse`, `window::main`, `App::open`, `spawn`, and `Session::pixels`.
   - Siblings checked: `game/native/src/lib.rs:194-213` (`offscreen`) and `game/native/src/held.rs:242-276` (`held::run_on`) use offscreen targets or a caller-provided `Display` without transferring a `WindowSurface`; `gpu/wgpu/src/window.rs:148-213` (`WgpuDevice::for_window`, `renew`, `take_window`) all return `WindowSurface` inside their `Err` variants so callers can retire it; `gpu/wgpu/src/browser.rs:24` runs single-threaded in the web worker with no cross-thread surface retirement.

5. **Suggested fix and regression test.**
   - Validate `start::sized(command.seed).pixels(points, scale)?` on the main thread before creating `WindowSurface` or spawning `"world"` (or compute/pass validated `pixels` into `spawn`), and wrap `surface` in a small guard tied to `Renewal` inside `App::open`'s `display` closure so any early return or panic before `Gpu::window` takes ownership retires `surface` to `Renewal::retire` on drop instead of dropping it on `"world"`.
   - Add a hostless test in `game/native/tests/turns.rs` that invokes `exact_game_native::spawn` with a `Mark("surface", log)` wrapped like `App::open`'s `display` closure and an invalid `Command { size: Some([0.1, 0.1]), .. }` (and `Some([10000.0, 10000.0])`), asserting that `Mark("surface")` drops on the main thread before `Mark("window")` rather than on `"world"`.

### Siblings checked

Checked game/native/src/lib.rs:194-213 (offscreen), game/native/src/held.rs:242-276 (held::run_on), gpu/wgpu/src/window.rs:148-213 (for_window/renew/take_window), and gpu/wgpu/src/browser.rs:24; only App::open + spawn transfer WindowSurface across threads before size validation.
