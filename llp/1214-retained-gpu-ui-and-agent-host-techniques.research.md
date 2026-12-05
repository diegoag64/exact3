# LLP 1214: Retained GPU UI, agent host protocols, motion culling, and pack-time ABI verification

**Type:** Research
**Status:** Recorded, 2026-12-05
**Systems:** `game/playtest/`, `motion/`, `toolchain/`, `painted/`, `gpu/`, `android/`, `session/`
**Related:** LLP 0000, LLP 1115, LLP 1172 (P1, P9, P11, P12, P13, P16, P19), LLP 1172.023.006, LLP 1172.025, LLP 1181, LLP 1183.026, LLP 1183.027, LLP 1186, LLP 1187, LLP 1206, LLP 1207; sub-RFCs LLP 1214.000, LLP 1214.001, LLP 1214.002

## Summary

This research note evaluates twelve concrete architectural techniques across retained GPU-rendered UI stacks, agent-inspection harnesses, motion schedulers, Android host bridges, and native binary packaging pipelines against Exact 3's rules (`rules/RULES.md`, `rules/DEFERRED.md`), values ([LLP 1206](1206-exact3-values.principle.md)), and beta-vs-M3 phasing ([LLP 1207](1207-refocusing-exact3-around-shipped-apps.rfc.md), [LLP 1172.023.006](1172.023.006-ink-for-exact3.rfc.md)).

Every technique was audited directly against the current `exact3` source tree to separate real gaps from capabilities Exact 3 already implements (such as APK 16 KiB ELF checks in `android/tool/src/verify.rs`, hostless `ReachabilityReport` in `session/verify/src/scene_checks.rs`, `IdBuffer` occlusion in `game/playtest/src/session.rs`, `Engine::observe_settled` and `EngineLinks::SETTLE` in `motion/`, and deterministic 1/64 px resumable layout in `layout/`).

The findings divide cleanly into three dispositions:

1. **Adopt now in beta (zero `DEFERRED.md` waivers, active in-tree consumers):**
   - **Agent input safety, per-player gesture leases, CoW-atomic multi-event enqueue, and failure honesty (`phase` + `may_have_applied`)** in `game/playtest/` — [LLP 1214.000](1214.000-agent-playtest-gesture-leases-and-failure-honesty.rfc.md).
   - **Motion visibility culling for infinite animations, `Application` vs `Environment` layout-cause separation, and replacing thread-local `STILL` state (`P12`)** in `motion/` — [LLP 1214.001](1214.001-motion-visibility-culling-and-layout-cause-separation.rfc.md).
   - **Pure-Rust, pack-time native payload ABI verification (mobile `Component` variants, ELF64 16 KiB `PT_LOAD`, `DT_NEEDED` allowlist, `DT_RPATH`/`DT_RUNPATH` hygiene, iOS ARM64 Mach-O/platform and BSD archive verification)** in `toolchain/` — [LLP 1214.002](1214.002-pack-time-native-payload-abi-verification.rfc.md).
2. **Bookmark for M3 / post-beta (no code built before authorization per `rules/DEFERRED.md` and LLP 1172.023.006 D7):**
   - Analytic SSBO clip chains (up to 10 nested rounded-rect and quadratic-Bézier path-band clips) and fragment-stage analytic path fills/strokes for Ink M3 (`LLP 1172.023.006` F9 and Windows fling path re-rasterization; requires reversing `LLP 1172.023.006 §5` `F19` if adopted).
   - Curve-encoded GPU glyph texel atlases (`hb-gpu`, 8 B/texel) for resolution-independent painted text without FreeType/Skia dependencies.
   - Scene-compiler offscreen layer elision, subtree draw-slice caching, 32-child culling blocks, and compute mip-pyramid backdrop blur for Ink's M3 feeder (`LLP 1172.023.006` D1/D3).
   - Zero-copy cross-API external GPU texture import contracts (DMA-BUF + DRM format-modifier negotiation, D3D11/D3D12 NT handles + shared fences, `MTLTexture`/`IOSurface` + `MTLSharedEvent`, `AHardwareBuffer`) with consumer-driven frame-sampled pacing and exact-once release callbacks for `LLP 1187` D1 composition and future video/camera surfaces.
   - Source-independent generator mode and build-time SPIR-V descriptor/push-constant ABI validation for user fragment shaders (`LLP 1181`; requires reversing `LLP 1172.023.006 §5` `B35` for painted pages if adopted).
   - Android UI host input, IME, and TalkBack edge-case checklist for the Android HWUI host (`android/`).
3. **Reject (incompatible with Exact 3 rules or superseded by stronger in-tree designs):**
   - Imperative retained component-tree diffing over Contract/Plan IR and Lean-checked semantics.
   - Floating-point layout solvers (superseded by `LLP 1186` 1/64 px integer layout).
   - Uniform GPU-painted UI on all platforms (violates `LLP 1115` on Web, iOS, macOS, and Android).
   - Process-wide or thread-local mutable coordinators (violates `P12`).
   - Unconditional sRGB-only blending on 3D/game surfaces and adding a second shader source language alongside WGSL + `gpu/bake`.

---

## 1. Audit of beta-ready gaps in `exact3`

### 1.1 Agent playtest input safety and failure honesty (`game/playtest/`)

Inspecting `game/playtest/src/session.rs` and `game/playtest/src/json.rs` revealed four concrete failure modes when autonomous agents drive multi-step input over JSONL:

| Gap | Observed location | Concrete failure mode |
|---|---|---|
| Non-atomic multi-event input | `game/playtest/src/session.rs:333-375` (`release_all`, `tap`), `:482-565` (`enqueue_click`, `drag`) | If an intermediate `admit_event` fails (e.g., queue refusal on a later `Move`, `Up`, or `Released`), earlier events remain committed in `Sim` and `input_log`, leaving stuck holds. |
| Missing gesture lease / pointer reset | `game/playtest/src/session.rs` | Multi-call `pointer(Down)` → `Move` → `Up` or `press` → `release` sequences have no per-player `gesture_id` ownership token, retired-ID guard, or unified `reset_input` verb that cancels active pointers alongside `release_all`. |
| Opaque error envelopes | `game/playtest/src/json.rs:387-456` (`step`, `run_until`, `batch`), `:720-725` | Refused responses omit `tick`, `phase` (`parse`/`validate`/`execute`), and `may_have_applied`. Inline `"observe"` parsing also runs *after* `step`/`run_until`/`batch` mutates `Sim`, and destructive `observe` masks (`EVENTS`, `FACTS_DELTA`, `AUDIO`) mutate session state even before a later batch step fails. |
| Coarse `looks` observation JSON | `game/playtest/src/json.rs:846-855` | `encode_observation` emits only `seen_count` and `rejected_count`, hiding grouped per-owner actionability (`actionable`, `action_point_px`, `occluded`, `entity`) that `PlaytestSession::click_owner` already resolves. |

**Disposition:** Address directly in [LLP 1214.000](1214.000-agent-playtest-gesture-leases-and-failure-honesty.rfc.md). `game/playtest` is an opt-in 2-dependency `#![forbid(unsafe_code)]` dev/test crate (zero shipping bytes under `P9`).

### 1.2 Motion visibility culling, layout cause separation, and `P12` stillness (`motion/`)

Inspecting `motion/src/engine.rs`, `motion/src/engine/links.rs`, `motion/src/engine/schedule.rs`, `motion/src/engine/animate.rs`, and `motion/src/engine/first_frame.rs` (currently consumed in-tree by `host/web/src/motion.rs` and `host/web-js/motion`, with `EngineLinks::SETTLE` guarding the 24 KiB `P9` ratchet in `apple/ledger.toml`) revealed three concrete defects:

| Gap | Observed location | Impact |
|---|---|---|
| Thread-local mutable state (`P12`) | `motion/src/engine.rs:245-266` | `std::thread_local! { static STILL: Cell<bool> }` shares mutable stillness across every `Engine` on the thread. Two independent sessions on one thread (`P12`) leak stillness into each other. Only one call site exists in-tree (`motion/tests/it/presence.rs:223`). |
| Conflated layout change causes | `motion/src/engine.rs:538-690` | `Engine::observe_settled` snaps idle row shifts silently without marking `dirty`, but delegates running slots back to `observe` (retargeting or killing curves). There is no `Environment` cause that snaps idle layout changes cleanly while shifting an in-flight `Application` layout transition's endpoints to preserve residual offset and velocity. |
| Unculled offscreen infinite animations (`P1`) | `motion/src/engine/schedule.rs:37-56`, `animate.rs:207,411`, `engine.rs:839,848` | Infinite CSS animations keep their node in `self.animating`, holding `quiescent() == false`, `spatial() == true` (120 Hz), and `next_change() == Some(now)` even when the host knows the node is offscreen or clipped empty. Because `motion::Engine` samples animations in closed form, culling invisible infinite animations costs zero phase drift on resume. |

**Disposition:** Address directly in [LLP 1214.001](1214.001-motion-visibility-culling-and-layout-cause-separation.rfc.md) while preserving `EngineLinks::SETTLE` (`P9`) and the `copied/kernel.toml` oracle.

### 1.3 Pack-time native binary ABI verification (`toolchain/`)

Inspecting `toolchain/api/src/lib.rs`, `toolchain/src/{lib,main,parts,release}.rs`, `toolchain/pack.py`, and `android/tool/src/verify.rs` showed two gaps:

- `toolchain/api/src/lib.rs` defines mobile `Component::{IosHost, AndroidHost}` variants, yet `validate_manifest`, `CommitRecord::parse`, and `toolchain/src/parts.rs` still restrict optional parts to `["javascript", "browser"]` and fall back to `Component::Browser` on unknown names.
- `android/tool/src/verify.rs:201-243` checks ELF64 AArch64 16 KiB `PT_LOAD` alignment only *after* APK assembly. `toolchain/pack.py` verifies macOS binaries via external `/usr/bin/lipo` and `/usr/bin/otool` without cross-host ELF64 alignment, `DT_NEEDED`, Linux `DT_RPATH`/`DT_RUNPATH` host-path leak checks, iOS ARM64 Mach-O platform load commands (`LC_BUILD_VERSION`), or BSD static archive object member verification, leaving mobile and Linux host payloads unverified until user install (`P13` violation).

**Disposition:** Address directly in [LLP 1214.002](1214.002-pack-time-native-payload-abi-verification.rfc.md) by extending `toolchain/api::Component` (`W3`), adding a `#![forbid(unsafe_code)]`, zero-external-tool binary verifier (`toolchain/src/payload.rs`) wired into `exact-bootstrap` and `toolchain/pack.py`, and cross-checking ELF64 parity against `android/tool/src/verify.rs` (`P11`).

---

## 2. M3 and post-beta techniques (recorded for future authorization)

None of the items below open code before their governing milestones (`rules/DEFERRED.md`, [LLP 1172.023.006](1172.023.006-ink-for-exact3.rfc.md) D7). Each records its mechanism, measured problem in Exact 3, and explicit trigger for opening a future RFC.

### 2.1 Analytic GPU clip chains and quadratic-Bézier path bands (Ink M3)

- **Mechanism:** Pack nested clip stacks (up to depth 10) into two storage buffers: a clip-chain table of rounded-box and path-band descriptors, and a curve-band buffer containing horizontal/vertical spatial bands of quadratic Bézier curves. Fragment shaders evaluate nested rounded-rect SDF coverage and analytic winding coverage (ray-curve root classification per band) inline without allocating intermediate clip-mask textures or re-rasterizing paths on CPU when transforms or scroll offsets change.
- **Exact 3 problem addressed:** [LLP 1172.023.006](1172.023.006-ink-for-exact3.rfc.md) §1/§3 identifies two confirmed costs in Ink: CPU path coverage re-rasterization on Windows flings (`8.6 ms/s`) and deep clip-mask allocation (`F9`) at 125%/150% fractional scales.
- **Trigger:** Open only if M3's Ink M2 layered-stream measurements show clip-mask bandwidth or path re-rasterization exceeding the 120 Hz desktop frame budget, explicitly reversing [LLP 1172.023.006](1172.023.006-ink-for-exact3.rfc.md) §5 (`F19`).

### 2.2 Curve-encoded GPU glyph atlases (`hb-gpu`, Ink M3 and `game/` UI)

- **Mechanism:** HarfBuzz 15's GPU encoder packs glyph outline curves into an 8-byte-per-texel buffer (`VkBufferView` / storage texel buffer), evaluated analytically in the fragment shader, paired with a separate color bitmap atlas for color emoji (`COLR`/bitmap glyphs). Eliminates FreeType/Skia dependencies and avoids glyph-atlas thrashing across zoom, pinch, DPI changes, and fractional subpixel scroll phases.
- **Exact 3 problem addressed:** Subpixel glyph phase churn under fractional scroll ([LLP 1172.023.006](1172.023.006-ink-for-exact3.rfc.md) `F14`) and native binary size on painted hosts.
- **Trigger:** Evaluate at M3 for Ink on Windows/Linux (and optionally `game/native-ui` high-DPI overlays) against native DirectWrite/Core Text hinting fidelity (`LLP 1115`) before adopting.

### 2.3 Ink M3 scene-compiler feeder optimizations

Four concrete data structures map directly onto Ink's fresh M3 feeder over `exact-scene` ([LLP 1172.023.006](1172.023.006-ink-for-exact3.rfc.md) D1, D3):
1. **Offscreen layer elision:** Prove when an opacity group has at most one non-overlapping paint layer, or when a rounded-clip container's descendants/borders never intersect the four corner arc probe boxes, avoiding offscreen render target allocation.
2. **Subtree draw-slice cache:** Cache compiled draw record ranges keyed by mount generation, paint version, opacity bits, sibling ordinal, parent clip-chain digest, world and scroll-excluded transforms, effective clip rectangle, and subtree bounds so unchanged subtrees replay by slice copy rather than re-emitting primitives.
3. **32-child culling blocks:** Maintain conservative bounding boxes per 32-child block so viewport culling skips offscreen list blocks in `O(N/32)` during scroll.
4. **Compute mip-pyramid backdrop blur:** Downsample backdrop snapshots through a 4-tap compute mip chain (`8×8` workgroups) before sampling large-radius frosted glass blurs.

### 2.4 Zero-copy cross-API external GPU surface interop

- **Mechanism:** Session-scoped external texture import with explicit format and DRM format-modifier negotiation (`VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT` + format list for sRGB/UNORM aliasing), cross-API completion fences (`SyncFd`, Vulkan timeline semaphore, D3D12 shared fence, `MTLSharedEvent`), consumer-driven frame-sampled pacing matching the presenting window's cadence, and exact-once release callbacks distinguishing released, superseded/dropped, closed, and device-lost outcomes.
- **Exact 3 problem addressed:** Directly informs [LLP 1187](1187-direct-native-gpu-backends-and-2d-painter.rfc.md) D1 (D3D12 game canvas shared into D3D11 Ink via shared texture + `ID3D12Fence`/`ID3D11Fence`) and future camera/video surfaces (`LLP 1172.008.000`).
- **Trigger:** Open when M3 authorizes Windows Ink + D3D12 composition or a shipping video/camera GPU-surface package.

### 2.5 Build-time shader effect ABI and source-independent generator mode (`LLP 1181`)

- **Mechanism:** Validate user-authored fragment shader SPIR-V reflection at build time against a fixed descriptor and push-constant ABI (zero runtime shader compiler, matching `LLP 1187` D3) and mark generator shaders that do not sample their element subtree as source-independent to elide the offscreen source-capture pass while retaining layout, transforms, clipping, and accessibility.
- **Trigger:** Fold into [LLP 1181](1181-shader.rfc.md) when its stub is promoted to a full RFC (reversing [LLP 1172.023.006](1172.023.006-ink-for-exact3.rfc.md) §5 `B35` only if painted UI pages admit author fragment shaders).

### 2.6 Android UI host input, IME, and TalkBack edge-case checklist (M-F)

For the Android HWUI UI host (`android/`, distinct from `game/android` which intentionally tracks held keys for gameplay):
- Let Android own physical key-repeat timing for text editing (dispatch each `ACTION_DOWN` including repeats without synthetic host-side repeat timers that can stick on dropped `KEY_UP`).
- Bind `InputConnection` to a focus generation so stale IME commits cannot mutate a newly focused field.
- Suppress surrounding and extracted text replies to the IME on password fields.
- Preserve Android virtual accessibility node IDs across `SurfaceView` replacement while clearing reading focus, and suppress stale live-region replays across Activity resume.

### 2.7 Bounded MCP doc/runtime inspection conventions

For future agent plugins wrapping `exact`:
- Cap documentation reads by UTF-8 byte budget with continuation cursors, section IDs, and content-hash provenance so agents never exhaust context windows on monolithic reference files.
- Keep tool schemas and a positive/negative self-verification fixture suite in one machine-checked table (`P15`).

---

## 3. Rejected patterns

| Pattern | Reason rejected in Exact 3 |
|---|---|
| Imperative retained component-tree diffing | Superseded by Contract/Plan IR, compiled-once `ComponentDef`, and Lean-checked deterministic semantics (`LLP 1172.024`, `LLP 1190`). |
| Floating-point flex/grid layout | Superseded by `LLP 1186` resumable 1/64 px integer layout with bit-exact incremental reuse and Chrome parity. |
| Uniform GPU-painted UI on all platforms | Violates `LLP 1115` ("write the web, ship the platform") on Web (DOM), iOS (UIKit), macOS (AppKit), and Android (HWUI + native interaction primitives). |
| Process-wide / thread-local device & layout coordinators | Violates `P12` (no process-wide mutable state; everything hangs off a session). |
| Unconditional sRGB UNORM blending everywhere | Incompatible with linear-light lit 3D (`LLP 1183.007`) and Oklab/linear color interpolation (`color/`). |
| Adding a second shader language alongside WGSL | `gpu/bake` already compiles WGSL once at build time to Metal, SPIR-V, and DXIL under one ABI (`LLP 1187` D3). |
