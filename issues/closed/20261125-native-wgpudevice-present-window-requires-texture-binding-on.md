# Native WgpuDevice::present_window requires TEXTURE_BINDING on presented textures that validation and check_limits never enforce

**Status:** Closed
**Systems:** exact-gpu-device validation and exact-gpu-wgpu native window presentation
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Enforced `TextureUsage::TEXTURE_BINDING` for native windowed `PresentTarget::Surface` commands in `WgpuDevice::check_limits` before commit while keeping offscreen surface presentation unchanged.
**Severity:** P2
**Related:** LLP 1184 (Asymmetric pairs)

Verification: verified by reading.

At `9166f412`:
- `gpu/device/src/validate.rs:697-724`: shared validation for `Command::Present { target: PresentTarget::Surface { surface, texture } }` requires only that `surface` is attached, `texture` is a single-sample non-array color texture, and `d.usage.contains(TextureUsage::RENDER_ATTACHMENT)`. It does not require `TextureUsage::TEXTURE_BINDING`.
- `gpu/wgpu/src/submit.rs:73-91`: `WgpuDevice::check_limits` checks `Command::Present { target: PresentTarget::Surface { .. } }` only under `#[cfg(target_arch = "wasm32")]` (enforcing canvas size, `Rgba8Unorm`, and `TextureUsage::COPY_SRC`); on native targets, `Present` falls through to `_ => true` at line 92.
- `gpu/wgpu/src/surfaces.rs:62-69` and `gpu/wgpu/src/window.rs:135-141, 431-496`: on a native windowed device, `present_surface` calls `present_window`, which writes `window.presented = Some((self.current, Presented::Shown))` at line 441 and then binds the presented texture into a `wgpu::BindGroup` for the `BLIT` pipeline (`@group(0) @binding(0) var t: texture_2d<f32>;`) at lines 455-464.

### Reachable trigger
From the public `exact-gpu-wgpu` API, open a windowed device via `WgpuDevice::for_window(window_surface, SurfaceId(0), Size { width: 256, height: 256 }, Capabilities::default())` (or attach a window via `WgpuDevice::renew`) and submit any validated `PresentTarget::Surface` frame whose presented texture omits `TextureUsage::TEXTURE_BINDING` — including the workspace's own acceptance fixture `exact_gpu_web_fixture::scene_at(1, SurfaceId(0), Size { width: 256, height: 256 }, 0)` (`gpu/web/fixture/src/lib.rs:85` declares `TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC`).

### Actual vs. expected
- **Actual:** `validate()` and `check_limits()` accept the frame, creation scopes succeed, `present_window` records `window_presented(id) == Some((submission, Presented::Shown))`, `finish()` commits `self.table` and emits `ReplyBody::Committed`, and `wgpu::Device::create_bind_group` fails validation inside the post-commit execution scope because the texture lacks `TEXTURE_BINDING`. The window presents an unblitted swapchain texture, and `poll()` emits a post-commit `ReplyBody::Fault` (`gpu/wgpu/src/lib.rs:416`).
- **Expected:** Under `rules/RULES.md` P13 ("Nothing is committed before the step that can refuse it") and `gpu/README.md:41-42` (a post-validation execution `Fault` marks a validation gap to fix, not a transactional refusal), presenting a texture that lacks `TextureUsage::TEXTURE_BINDING` to a native window must be refused transactionally before commit and before reporting `Presented::Shown`, matching how `check_limits` enforces the browser canvas copy contract on `wasm32`.

### Verification and sibling sites
Verified by reading `gpu/device/src/validate.rs:697-724`, `gpu/wgpu/src/submit.rs:73-91, 183-235`, `gpu/wgpu/src/surfaces.rs:62-69`, and `gpu/wgpu/src/window.rs:135-141, 431-496`. Supplemented by a standalone probe against `exact_gpu_device` and `wgpu 30.0.2` (Metal) confirming `validate()` returns `Ok` for `PresentTarget::Surface` with `RENDER_ATTACHMENT | COPY_SRC` and that creating a `BindGroup` for the exact `BLIT` pipeline with that texture fails `wgpu` validation with `MissingTextureUsage` (`expected: TextureUsages(TEXTURE_BINDING)`). Note that `game/session/src/lib.rs:537-539` happens to add `TEXTURE_BINDING` to its view targets, which masked the missing check in `exact-gpu-wgpu`.

Siblings checked:
- `gpu/wgpu/src/submit.rs:73-91` and `gpu/wgpu/src/browser.rs:71-95` (`wasm32` canvas presentation): already enforces `COPY_SRC`, `Rgba8Unorm`, and matching canvas size in `check_limits`.
- `gpu/ring/ring.mjs:230-234, 362-369` (browser ring executor): already enforces `COPY_SRC`, `Rgba8Unorm`, and matching canvas size in `#preflightCommand`.
- `gpu/device/src/validate.rs:725-728` (`PresentTarget::SharedTexture`): already requires `TextureUsage::TEXTURE_BINDING`.
- Native offscreen `PresentTarget::Surface` without an attached window (`gpu/wgpu/src/window.rs:432`): returns early without blitting, so it does not require `TEXTURE_BINDING`.

### Suggested fix and regression test
In `WgpuDevice::check_limits` (`gpu/wgpu/src/submit.rs`), add a `#[cfg(not(target_arch = "wasm32"))]` arm for `Command::Present { target: PresentTarget::Surface { surface, texture: h } }` that, when `self.windows.contains_key(surface)`, verifies `d.usage.contains(TextureUsage::TEXTURE_BINDING)` and returns a `Refusal` naming the missing `TEXTURE_BINDING` usage and its fix before commit. Add a unit test in `gpu/wgpu/src/checks.rs` (or `gpu/wgpu/src/window.rs`) asserting that presenting a `RENDER_ATTACHMENT`-only texture to a windowed surface is refused by `check_limits` without committing or faulting, while an offscreen surface without a window continues to accept it.

### Siblings checked

Checked wasm32 canvas presentation (gpu/wgpu/src/submit.rs:73-91, gpu/wgpu/src/browser.rs:71-95), browser ring presentation (gpu/ring/ring.mjs:230-234, 362-369), PresentTarget::SharedTexture (gpu/device/src/validate.rs:725-728), and native offscreen PresentTarget::Surface (gpu/wgpu/src/window.rs:432). Only native windowed presentation lacks a pre-commit usage check.
