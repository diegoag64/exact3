# WgpuDevice::read_window commits window.read and COPY_SRC usage before configure_window succeeds, corrupting window state on refusal

**Status:** Closed
**Systems:** exact-gpu-wgpu native window readback
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Reordered `WgpuDevice::read_window` through `arm_read` so `window.held` is dropped and surface configuration with `COPY_SRC` succeeds before committing `window.setup.usage` and `window.read`.
**Severity:** P2
**Related:** LLP 1184 (Halfway failure)

Verification: verified by reading.

At `9166f412`:
- `gpu/wgpu/src/window.rs:253-268`: `WgpuDevice::read_window` commits `window.read = Some(into)` (line 262) and `window.setup.usage |= wgpu::TextureUsages::COPY_SRC` (line 264) before calling the fallible `self.configure_window(id, self.surfaces[&id].1)?` (line 265).
- `gpu/wgpu/src/window.rs:363-402`: `configure_window` delegates to `configure`, which runs `surface.configure(&self.raw, ...)` inside an `ErrorFilter::Validation` scope and returns `Err(...)` when `wgpu` reports a surface configuration validation error (such as `GpuWaitTimeout`, `InvalidSurface` on an outdated/occluded/lost/timed-out surface, `PreviousOutputExists`, or `UnsupportedUsage`).
- `gpu/wgpu/src/window.rs:484-495`: `present_window` consumes `window.read.take()` (line 485) and unconditionally calls `self.copy_out(&current.texture, &desc, into, 0)`.

### Reachable trigger
Call `WgpuDevice::read_window(id, readback_id)` on a windowed surface whose `setup.usage` does not yet include `COPY_SRC` when `configure_window` returns `Err(...)` (e.g., transient `GpuWaitTimeout` or `InvalidSurface` during `surface.configure`), then either retry `read_window(id, readback_id)` or submit a frame with `Command::Present` to `id`.

### Actual vs. expected
- **Actual:** Even though `read_window` returned `Err`, both `window.read = Some(into)` and `window.setup.usage |= COPY_SRC` remain committed in memory:
  1. A subsequent retry of `read_window` sees `window.setup.usage.contains(COPY_SRC) == true` at line 263, skips `configure_window` entirely, and falsely returns `Ok(())` without ever configuring the surface with `COPY_SRC` (leaving the surface either unconfigured if `wgpu-core` took `surface.presentation` before failing, or still configured with `RENDER_ATTACHMENT` only if `configure_surface` failed earlier such as on `GpuWaitTimeout` or `UnsupportedUsage`).
  2. If the caller continues presenting after the failed `read_window` (or after the false-`Ok` retry on an unchanged `RENDER_ATTACHMENT`-only swapchain), `present_window` still sees `window.read == Some(into)` and calls `self.copy_out(&current.texture, ...)` on a surface texture lacking `COPY_SRC`, producing an unexpected readback attempt or GPU validation fault.
- **Expected:** Under `rules/RULES.md` P13 ("Nothing is committed before the step that can refuse it"), and matching the sibling methods `WgpuDevice::renew` and `WgpuDevice::resize`, a refused `read_window` must leave `window.setup.usage` and `window.read` unchanged so retries re-attempt surface configuration and subsequent presents do not arm an unwanted readback.

### Verification and sibling sites
Verified by reading `gpu/wgpu/src/window.rs:253-268, 363-402, 484-495` and `wgpu-core-30.0.2/src/device/resource.rs:5259-5415` (confirming `configure_surface` can fail both before and after clearing `surface.presentation` with `ErrorType::Validation`).

Siblings checked:
- `gpu/wgpu/src/window.rs:184-203` (`WgpuDevice::renew`): runs `setup` and `configure` before inserting the new `Window`.
- `gpu/wgpu/src/window.rs:335-353` (`WgpuDevice::hand_windows`): configures every surface into a temporary `setups` list before moving windows to `next`.
- `gpu/wgpu/src/surfaces.rs:56-61` (`WgpuDevice::resize`, native): calls `configure_window` before updating `self.surfaces[&surface].1`.
- `gpu/wgpu/src/browser.rs:15-37` (`WgpuDevice::attach`, `WgpuDevice::resize`, `wasm32`): awaits `self.configure` before updating `self.surfaces` and `self.table`.
- `gpu/ring/ring.mjs:409-417` (`attach`, `resize`): runs `#configure` before updating `#surfaces`.

### Suggested fix and regression test
In `WgpuDevice::read_window` (`gpu/wgpu/src/window.rs:262-267`), compute the candidate `Setup` with `usage | wgpu::TextureUsages::COPY_SRC`, drop `window.held = None`, and call `self.configure(&window.surface, candidate, self.surfaces[&id].1)?` when `COPY_SRC` is not yet set; assign `window.setup = candidate` and `window.read = Some(into)` only after configuration succeeds. Extract the state-transition helper (as `give_back` in `window.rs:100-111` does) and add a unit test in `gpu/wgpu/src/window.rs` asserting that a failing `configure` callback leaves both `setup.usage` and `read` unchanged and causes a retry to invoke `configure` again.

### Siblings checked

Checked WgpuDevice::renew (gpu/wgpu/src/window.rs:184-203), WgpuDevice::hand_windows (gpu/wgpu/src/window.rs:335-353), native WgpuDevice::resize (gpu/wgpu/src/surfaces.rs:56-61), wasm32 WgpuDevice::attach/resize (gpu/wgpu/src/browser.rs:15-37), and RingDevice::attach/resize (gpu/ring/ring.mjs:409-417). All siblings configure before committing state mutations.
