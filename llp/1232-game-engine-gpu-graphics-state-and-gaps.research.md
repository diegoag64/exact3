# LLP 1232: Game engine, GPU executors, and 3D rendering stack — current state and gaps

**Type:** Research
**Status:** Active, 2026-12-08
**Systems:** `gpu/device`, `gpu/bake`, `gpu/manifest`, `gpu/metal`, `gpu/vulkan`, `gpu/ring`, `gpu/wgpu`, `game/render-core`, `game/3d`, `game/2d`, `game/post`, `game/asset`, `game/asset-bake`, `game/bake`, `game/upscale`, `game/clusters`, `game/dev`, `game/web`, `game/starter/3d`, `game/tools/gpu-census`, `apple/tool`, `android/tool`, `pieces.toml`
**Related:** LLP 0000, LLP 1177.010, LLP 1183, LLP 1183.007, LLP 1183.009, LLP 1183.011, LLP 1183.012, LLP 1183.013, LLP 1183.014, LLP 1183.015, LLP 1183.023, LLP 1183.027, LLP 1183.028, LLP 1183.029, LLP 1187, LLP 1187.000, LLP 1187.001, LLP 1187.002, LLP 1207, LLP 1221, LLP 1221.000, LLP 1225, LLP 1225.000, LLP 1225.001, LLP 1225.002, LLP 1225.003, LLP 1225.004
**Scope:** Source-verified empirical audit (revised after Round 1 blind panel review) of Exact 3's GPU runtime (`gpu/`), 3D/2D rendering and post-processing pipeline (`game/render-core`, `game/3d`, `game/2d`, `game/post`), asset and shader baking (`game/asset`, `game/asset-bake`, `game/bake`, `apple/tool`, `android/tool`), unlinked crates (`game/upscale`, `game/clusters`, `game/id-pass`, `game/net`, `game/music`, `game/nav`), shader census (`game/tools/gpu-census`), and developer tooling (`game/dev`, `game/web`) at `7ecad7a05`, framing the sub-RFC series `LLP 1232.000`–`LLP 1232.007`.

## Summary

At commit `7ecad7a05`, Exact 3's game engine (`game/`) and GPU runtime (`gpu/`) provide a verified cross-platform foundation across Web, iOS, and Android:

- **Completed embedded-world foundation (`LLP 1225.000`–`1225.004`):** Unified host shader baking and fail-closed verification (`exact-game-bake`), per-app Android world tables (`exact-android-tool gen-world-table`), Apple release archive auditing (`apple/tool/src/build/world_audit.rs`), single-source Rust Contract HUD projection on Web (`plant-life-contract-web`), and mobile host backpressure, HID keyboard, safe-area, pressure, and FFI safety parity are all landed on `main`.
- **Deterministic simulation and disciplined Web payloads:** Copy-on-write paged simulation storage (`exact-game-store`, with allocation-free query traversal at `game/store/src/lib.rs:933`, page allocation at `game/store/src/page.rs:297`, and shared-page copy after captures at `game/store/src/lib.rs:66`), deterministic math and authored-drive replay proofs (`./game prove` across native and wasm32 histories, `game/dev/tool.mjs:37`), and Brotli byte ratchets (`game/web/bytes-recorded.json`) hold recorded caps of `150,562 B` (`starter-2d` nightly), `162,049 B` (`drift` nightly), and `221,413 B` (`starter-3d` nightly — leaving **`3,867 B`** slack under the `220 KiB` = `225,280 B` capabilities-tier ceiling at `game/web/pages.mjs:16`, and `1,293 B` slack on stable).
- **Recent visual quality and authoring gains (`3adb882aa`, `7bb409cca`, `6b83a73c1`, `7ecad7a05`):** `game/3d` and `game/post` now provide physically calibrated `Lighting` and `LookPreset` presets, seven triplanar procedural PBR `SurfacePattern`s plus planar `world.xz` animated `Water` (`game/3d/src/effects.wgsl:368,389`), height-attenuated exponential fog (`game/3d/src/lib.rs:447`, `game/3d/src/lit.wgsl:229-241`), sunlit `Atmosphere::clouds` reflected in water and glossy surfaces, backlit `Material::translucency`, eight architectural/terrain `Shape` builders (`game/3d/src/arch.rs`), `ShadowQuality::High` (12-tap IGN Vogel-disk PCF with UV-space receiver-plane depth bias and 10% cascade cross-fade/fadeout), horizon-based GTAO (`game/post/src/ao.wgsl`), opt-in screen-space `ContactShadows` (`game/post/src/contact_shadows.{rs,wgsl}`), and deterministic headless screenshot diagnostics via `./game inspect` (`game/dev/inspect.mjs`).

Combining our source audit with Round 1 independent blind panel findings (`llp/reviews/research-2026-12-08-1232-r1.seat-{a,b,c}.md`) exposes **eleven verified gaps (G1–G11)** — including a **live red shader census** (`the_method_census_holds_the_engine` fails on eight unclassified public methods), a **live P13 mid-frame mutation fault in `gpu/ring`**, live animation/particle/deadline bugs in `game/3d`, missing design governance for `LLP 1183.007.002` citations, frozen native GPU capabilities and pass timestamps, cross-executor and shader-baker compute gaps, multi-pass post depth restrictions, unshadowed local lights, missing general screen-space 2D HUD overlays over lit 3D views, incomplete compressed-texture baking/fallback, stubbed `./game dev`, unlinked raw-WGSL compute crates, and tight file-cap/byte headroom.

## 1. Empirical Baseline (`7ecad7a05`)

### 1.1 Workspace Footprints and `pieces.toml` Ceilings

**Physical-line recipe:** `git ls-files` over tracked files with extensions `.rs`, `.wgsl`, `.mjs`, `.js`, `.ts`, `.swift`, `.c`, `.h`, `.java`, `.kt`; files under `tests/` or named `tests.rs`, `*_tests.rs`, `*_test.rs`, or `*.test.*` are classified as `tests`, all others as `src`. These physical totals are reported separately from `pieces.toml`'s governed `source_lines` counts (measured live via `cargo test -p exact-governs --test pieces every_fresh_piece_is_under_its_ceiling -- --nocapture`, which excludes Rust blank/comment lines and tests).

| Subsystem / Piece | Scope | Physical Lines (`src` / `tests`, recipe above) | `pieces.toml` Governed Count / Effective Ceiling | Headroom |
|---|---|---|---|---|
| `gpu` | `12` Cargo members (`device`, `manifest`, `bake`, `metal`, `vulkan`, `d3d12`, `wgpu`, `painter`, `painter/web`, `web`, `web/fixture`, `ring/fixture`) plus JS `gpu/ring/` | `49,148` / `63,758` (`112,906` total) | `43,919` / `43,924` | `5` lines |
| `game` (umbrella) | Core, `render-core`, `2d`, `3d`, `post`, `asset*`, `bake`, `dev`, `web`, `native`, `starter/*`, `fixtures/*`, etc. (`90` workspace members incl. `apple/world`, `android/shell`) | `253,629` / `344,630` across all `game/` (`598,259` total) | `163,110` / `163,110` (umbrella `game` piece) | `0` lines |
| `game/physics` | `physics/core`, `2d`, `3d`, `hulls`, `heightfields`, `sources` | — (included in `game/` total) | `27,597` / `27,600` | `3` lines |
| `game/upscale` | Temporal compute upscalers (`TaauPass`, `Fsr3Pass`), motion vectors, grading (`LLP 1183.028`) | — | `3,324` / `3,324` | `0` lines |
| `game/clusters` | EXCM1 meshlet/QEM-LOD, NPOT Hi-Z compute pyramid, indirect cull (`LLP 1183.029`) | — | `2,307` / `2,400` | `93` lines |
| `game/android` | Standalone & hosted Android Vulkan surface runner | — | `2,428` / `2,428` | `0` lines |
| `game/playtest` | Interactive agent playtest harness (`LLP 1183.027`) | — | `3,279` / `3,279` | `0` lines |
| `game/hosted` | Hosted world surface adapter | — | `1,241` / `1,500` | `259` lines |
| `game/net` | Rollback multiplayer session and relay (`LLP 1183.022`) | — | `833` / `1,000` | `167` lines |
| `game/music` | Streaming music codec and bar-aligned scheduler (`LLP 1183.024`) | — | `791` / `1,000` | `209` lines |
| `game/nav` | Deterministic cell navigation (`LLP 1183.025`) | — | `724` / `900` | `176` lines |
| `game/id-pass` | GPU ID-buffer picking and occlusion (`LLP 1183.023`) | — | `548` / `900` | `352` lines |

Note: `game/3d`, `game/2d`, `game/post`, and `game/render-core` have no dedicated rows in `pieces.toml`; their source lines roll into the `163,110`-line `game` umbrella whose `check` runs only `exact-game-core` tests (`pieces.toml:736-740`).

### 1.2 Web Delivery Ratchet Caps (`game/web/bytes-recorded.json`)

The figures below are the recorded ratchet bounds (`total + grow`, checked with `512 B` checkout-path slack by `game/web/build.mjs:61`), not fresh HEAD builds; staying beneath a ratchet bound is necessary for delivery hygiene, while proving `P9` zero unused cost additionally requires feature-absent byte/symbol equality (`game/web/build.mjs:651`).

| Game / Target | Tier Ceiling (`pages.mjs:16`) | Nightly Bound (`total + grow`) | Nightly Slack | Stable Bound (`total + grow`) |
|---|---:|---:|---:|---:|
| `starter-2d` | `163,840 B` (`160 KiB`) | `150,562 B` | `13,278 B` | `173,034 B` |
| `drift` | `163,840 B` (`160 KiB`) | `162,049 B` | `1,791 B` | `186,014 B` |
| `starter-3d` | `225,280 B` (`220 KiB`) | `221,413 B` | **`3,867 B`** | `259,827 B` (`1,293 B` under `225,280 + 35,840` allowance) |
| `greybox` | `327,680 B` (`320 KiB`) | `293,115 B` | `34,565 B` | `347,682 B` |
| `plant-life` | `315,392 B` (`308 KiB` + allowance) | `315,732 B` | — | `369,845 B` |
| `plant-life-contract-web` | `315,392 B` + `62,464 B` allowance | `374,773 B` | — | `432,039 B` |

Note: `starter-3d-stable` (`bytes-recorded.json:274`) currently folds 3D feature bytes into `tierAllowance` alongside the stable prebuilt `std` delta, weakening `P9` visibility on stable.

### 1.3 GPU Executor Capability Matrix (`7ecad7a05`)

| Feature / Command | `gpu/device` (Wire v5) | `gpu/wgpu` (Dev Oracle) | `gpu/metal` (Apple Ship) | `gpu/vulkan` (Android Ship) | `gpu/ring` + `game/web` (Web Ship) | `gpu/bake` & `game/bake` |
|---|---|---|---|---|---|---|
| Render passes, MSAA, reverse-Z, `StorageRead`, `ReadTexture`, graphics indirect draws | Supported | Supported | Supported | Supported | Supported (1×/4×; `ring.mjs:534,590`, `command-reader.mjs:198-214`) | Vertex + Fragment |
| Compute pipelines & passes (`31..=37`) | Validated (`validate_compute.rs`; RW+R alias check missing at `:304`) | Created (`execute.rs:430-444`), dispatched (`execute.rs:686-718`, `submit.rs:414-425`) | **Refused** (`validate.rs:67-73`) | **Refused** (`preflight.rs:361-367`) | **Create refused at staging (`ring.mjs:551`); pass commands fault mid-frame (`ring.mjs:605,430`)** | **Refused** (`reflect.rs:37-41`, `metal.rs:62,103`, `vulkan.rs:69-75`, `dxil.rs:269-283`, `game/bake/src/lib.rs:312`) |
| `STORAGE_BINDING`, `StorageReadWrite`, `StorageTextureWrite*`, `TextureUint`, `TextureUnfilterable` | Validated | Executed | **Refused** (`validate.rs:81-107`) | **Refused** (`preflight.rs:375-401`) | **`Stages::Compute` mapped to fragment `2` (`ring.mjs:532`); new kinds throw `'binding kind'` (`:537`)** | **Refused / unmodeled** (`reflect.rs:100-141`) |
| `CreateTextureViewMip` (`39`) | Validated | Executed (`execute.rs:209`) | **Refused** (`validate.rs:75`) | **Refused** (`preflight.rs:369`) | **Refused at staging (`ring.mjs:551`)** | N/A |
| `ReadBuffer` (`38`) -> `BufferReadback` | Validated | Matched (`execute.rs:445`), executed (`execute.rs:720`) | **Refused** (`validate.rs:74`) | **Refused** (`preflight.rs:368`) | **Faults mid-frame after prior writes (`ring.mjs:569,605,430`)** | N/A |
| `Astc4x4`/`Astc8x8`/`Bc7` compressed textures (ETC2 has cap bit only, no `Format`) | Validated (`types.rs:117-164`) | Conditionally mapped (`convert.rs:223-244`) | Format mapped (`resources.rs:495`), **grant missing** (`lib.rs:226-247`) | Format mapped (`convert.rs:16-18`), **hardcoded `false`** (`profile.rs:191-193`) | Format/write mapped (`ring.mjs:76-78,304-311`), **zero `requiredFeatures`** (`worker.mjs:40`, `page.mjs:22`) | `model_picture::write_encoded` exists (`game/asset:142`); `asset-bake` emits v1 RGBA8 only (`model_picture.rs:40`) |
| `TransientAttachments`, `ShaderF16`, `MultiDrawIndirect`, `MultiDrawIndirectCount`, `FramebufferFetch` | Declared (`types.rs:117-118`) | `ShaderF16` & `MultiDrawIndirectCount` conditional; `MultiDrawIndirect` & `TransientAttachments` refused (`convert.rs:198-207`); `FramebufferFetch` hits `c.0 & !511` (`:208`) | Grants `ShaderF16` & off-sim `TransientAttachments` (`lib.rs:231-242`) | **All hardcoded `false`** (`profile.rs:187-195`) | Not negotiated | N/A |
| `TimestampQueries` (`PassTime.nanos`) | Validated | Pass writes (`execute.rs:525-529,692-696`; fallback `None` at `submit.rs:426-430`) | **Grant missing; always `None`** (`lib.rs:226-247,892-895`) | **Hardcoded `false`; always `None`** (`profile.rs:194`, `lib.rs:762-767`) | **Not requested; always `null`** (`worker.mjs:40`, `page.mjs:22`, `ring.mjs:589`) | N/A |

## 2. Verified Gaps (G1–G11)

### G1. Red `gpu-census` method check, incomplete parity coverage, and missing design record (BLOCKING — Wave 0)

1. **Live red census at HEAD (`game/tools/gpu-census/tests/corpus/axes.rs:87-138`, `tests/census.rs:129`):**
   Running `cargo test --manifest-path game/Cargo.toml -p exact-gpu-census --test census` **fails today** in `the_method_census_holds_the_engine` with eight unclassified public methods:
   - `Solids::anisotropy`, `Solids::dither_discard`, `Solids::ibl`, `Solids::inject_shadow_quality`, `Solids::mip_lod_bias`, `Solids::translucency` (`game/3d/src/producer.rs:266,303,317,326,333`, `game/3d/src/models.rs:1307`)
   - `Shadows::filter_radius`, `Shadows::quality` (`game/3d/src/lib.rs:403+`)
   Because `corpus::collect()` calls `axes::check` first (`game/tools/gpu-census/tests/corpus/mod.rs:204`), every Metal/Vulkan bake, bundle, parity, and key census panics before checking any game.
2. **Incomplete shader-option and pixel-parity coverage (`game/tools/gpu-census/fixtures/options/mod.rs:51-147`, `fixtures/record.mjs:38-41`, `tests/frames/scenes.rs:141-249`):**
   The `plant-life` bake fixture already covers `AmbientOcclusion` (`sets.tsv:308,388`) and `Particles3D` (`reading.tsv:8`), and unit/GPU tests cover `ShadowQuality::High` (`game/3d/tests/shadow_quality.rs:411`) and `ContactShadows` (`game/post/tests/contact_shadows.rs`). However, `ShadowQuality::High`, `ContactShadows`, `Solids::ibl`, `Solids::translucency`, `Solids::mip_lod_bias`, `Solids::dither_discard`, and `game/starter/3d` are absent from the Metal/Vulkan bake tables (`shaders.tsv`) and options sweep, and picture parity (`tests/frames/scenes.rs:222-236`) only renders `planar` and a single-cascade `Post::builtins().lit()` `spatial` scene.
3. **Dangling `LLP 1183.007.002` citations and stale `gpu/AGENTS.md`:**
   Nine files (`game/3d/src/{lib,producer,shadow_quality}.rs`, `shadow_high*.wgsl`, `game/3d/tests/shadow_quality.rs`, `game/post/src/contact_shadows.{rs,wgsl}`, `game/post/tests/contact_shadows.rs`) cite `LLP 1183.007.002`, which has no document in `llp/` and uses a three-level number not permitted by `llp/AGENTS.md:3-5`. Additionally, `gpu/AGENTS.md:3-6` still refers to `census` under `gpu/`.

### G2. Live correctness bugs in `gpu/ring`, `gpu/device`, `game/3d`, and `game/post` (MATERIAL — Wave 0)

1. **Web ring P13 mid-frame mutation fault (`gpu/ring/ring.mjs:241-279,532,569,605,430`):**
   `RingDevice` promises to preflight every external frame before any GPU call (`ring.mjs:125`). Creation commands unknown to `#create` fail cleanly during staging (`Refused`), **but** non-creation wire-v5 commands (`BeginComputePass`..`EndComputePass`, `ReadBuffer`) pass `#checkCommand` and `#preflightCommand` untouched. A frame containing `WriteBuffer` followed by `ReadBuffer` executes the write before throwing `'unimplemented command'` at `:605`, emitting a post-mutation `Fault` (`:430`). In addition, `CreateBindGroupLayout` (`:532`) silently maps `Stages::Compute` to fragment visibility (`2`) for `Uniform`, `StorageRead`, and `Texture` bindings instead of refusing.
2. **Incomplete compute buffer alias validation (`gpu/device/src/validate_compute.rs:304-324`):**
   Compute dispatch validation checks only for duplicate `StorageReadWrite` bindings of the same buffer; binding the same buffer once as `StorageRead` and once as `StorageReadWrite` in the same dispatch escapes validation.
3. **Animated water and surface effects freeze when a scene settles (`game/3d/src/effects.rs:322-332`, `effects.wgsl:370,439`):**
   `SurfacePattern::Water` and `SurfaceEffect::{Rainbow,Gold,Shocked}` animate from `fx_seconds()`, yet `Effects::until()` requests continuous redraws only when atmosphere wind or moving clouds are active (both `0.0` in `Atmosphere::default()` at `effects.rs:35`). A calm scene with animated water stops redrawing once simulation ticks settle.
4. **`Particles3D` overflow, sorting, deadline, and reporting defects (`game/3d/src/particles.rs:106,213,253,298,315,329`):**
   - `Emitter3D::life` accepts unbounded or nonfinite floats (`:106`); `sync` computes `(life[1] * tick_hz).ceil() as u64 + 2` (`:298`) *after* mutating live state/payloads, risking checked-overflow panic (`profile.release` has `overflow-checks = true`).
   - Alpha-blended particles (`:213-220`) disable depth writes without registering back-to-front ordering (`:315`), causing order-dependent overlap artifacts.
   - Removing burst emitters (`:253`) or growth-track models (`game/3d/src/effects.rs:315`) never shrinks `self.deadline`, leaving settled scenes waking unnecessarily.
   - `Particles3D::report` is empty (`:329`), so structured look reports cannot observe 3D particle emitters.
5. **Post AO and ContactShadows darken emissive surfaces (`game/post/src/ao.wgsl:163`, `contact_shadows.wgsl:134`):**
   Both post shaders multiply final `colour.rgb` directly, darkening emissive lights/glows alongside diffuse ambient and sun illumination. Selective HDR/emissive attenuation (or explicit contract documentation + emissive-preserving weighting) is needed so glowing lamps and blooms stay crisp.

### G3. Native GPU capability admission and pass `TimestampQueries` are frozen across Metal, Vulkan, `wgpu`, and Web (MATERIAL)

1. **Vulkan capability freezes (`gpu/vulkan/src/profile.rs:185-198`, `lib.rs:762-767`):** `Profile::grant` hardcodes seven device-queryable capabilities to `false`: `MultiDrawIndirect`, `MultiDrawIndirectCount`, `TransientAttachments`, `ShaderF16`, `TextureCompressionAstc`, `TextureCompressionBc`, `TextureCompressionEtc2`, `TimestampQueries`, and `FramebufferFetch`. On tile-based Android GPUs, lacking `TransientAttachments` leaves MSAA/depth attachments memory-backed (avoidable memory and bandwidth cost; `game/render-core/src/renderer.rs:307` already requests it when granted). `PassTime.nanos` is always `None`.
2. **Metal capability omissions (`gpu/metal/src/lib.rs:226-247,892-895`):** `MetalDevice::make` grants `BASE_INSTANCE`, `INDIRECT_FIRST_INSTANCE`, `TRANSIENT_ATTACHMENTS` (off-simulator), `SAMPLE_COUNT_TWO`, and `SHADER_F16`, but never grants `TEXTURE_COMPRESSION_ASTC`, `TEXTURE_COMPRESSION_BC`, or `TIMESTAMP_QUERIES`, and always emits `PassTime { nanos: None }`.
3. **`wgpu` oracle capability asymmetry (`gpu/wgpu/src/convert.rs:198-208`):** Refuses `MultiDrawIndirect` and `TransientAttachments` (preventing parity tests against Metal/Vulkan for those grants), and lets `FRAMEBUFFER_FETCH` fall through as unknown.
4. **WebGPU feature negotiation (`game/web/worker.mjs:40`, `gpu/ring/page.mjs:22`, `gpu/ring/ring.mjs:589`):** Both entry points call `adapter.requestDevice()` with zero `requiredFeatures`, so browser sessions never acquire `texture-compression-astc`, `texture-compression-bc`, or `timestamp-query`, and `ring.mjs:589` always replies `PassTime { nanos: null }`. Note also `ring.mjs:600-602,649` performs a full-frame `copyTextureToTexture` into a fixed `rgba8unorm` canvas every frame.
5. **Hardcoded host/bake capabilities (`game/bake/src/lib.rs:65`, `game/android/src/vulkan.rs:18`):** Target capabilities are fixed at `0` or `BASE_INSTANCE` with no capability-negotiation seam for optional compression or timing.

### G4. Compute passes, read-write storage, `CreateTextureViewMip`, `ReadBuffer`, and baked compute shaders stop at `gpu/wgpu` (MATERIAL)

`StorageRead`, `ReadTexture` (used by `game/id-pass/src/gpu_frame.rs:52`), and graphics indirect draws (`gpu/ring/command-reader.mjs:198-214`) already ship across Metal, Vulkan, and Web. What stops at `gpu/wgpu` is the `LLP 1187.002` compute and readback subset:
- **Executors:** `gpu/metal/src/validate.rs:67-107`, `gpu/vulkan/src/preflight.rs:361-401`, and `gpu/ring/ring.mjs:515-607` do not execute `CreateComputePipeline`..`EndComputePass`, `STORAGE_BINDING`, `StorageReadWrite`, `StorageTextureWrite*`, `TextureUint`, `TextureUnfilterable`, `CreateTextureViewMip`, or `ReadBuffer` -> `ReplyBody::BufferReadback`.
- **Shader bakers:** `gpu/bake/src/reflect.rs:37-41,100-141` skips `ShaderStage::Compute` and lacks `StorageReadWrite`, `StorageTextureWrite*`, `TextureUint`, and unfilterable texture reflection; `gpu/bake/src/metal.rs:62,103-106`, `vulkan.rs:69-75`, and `dxil.rs:269-283` fail closed on compute modules (`metal.rs` also needs `@workgroup_size` metadata in `gpu/manifest`); and `game/bake/src/lib.rs:312` explicitly refuses `Command::CreateComputePipeline`.
- **Release WGSL scanners:** `apple/tool/src/build/world_audit.rs:56` and `android/tool/src/hybrid_verify.rs:295` check only vertex/fragment markers (`@vertex`, `@fragment`, `fn vs_main`, `fn fs_main`), missing compute-only WGSL leaks (`@compute`, `@workgroup_size`).
- **Wire / determinism constraints:** `Stages` (`gpu/device/src/types.rs:190`) is an enum (`Vertex | Fragment | VertexFragment | Compute`), preventing a single binding from declaring `Compute | Fragment` visibility. Any `ReadBuffer` data is backend-dependent GPU output and MUST be strictly forbidden from entering deterministic `Sim::tick` or saved state (`rules/RULES.md` determinism / replay).

### G5. Multi-pass `game/post` effects cannot read `post.depth` (MATERIAL)

`game/post/src/lib.rs:676-682` asserts `!E::DEPTH` whenever `E::STEPS.is_some()` (`"effect `{}` reads depth: use a single-pass effect or declare colour-only steps"`), and `game/post/src/steps.rs:104-106` binds every step input strictly as `Sampled::Color`. Even though `EffectStep.level` (`steps.rs:14-15,158-160`) already supports half-res/quarter-res pyramid targets:
- Horizon GTAO (`game/post/src/ao.wgsl:35,95,114-117`: `taps` `4..=16`, `slices = clamp(taps/3, 2, 5)` × 2 directions × 4 steps = **16–40 horizon depth fetches** plus neighbor normal-reconstruction reads per pixel) and `ContactShadows` (`game/post/src/contact_shadows.rs:23-37`, `contact_shadows.wgsl:36`: **4–24** ray-march steps, default 12) must run single-pass at full resolution with zero spatial bilateral denoising.
- Enabling multi-pass depth reads requires typed colour/depth step bindings in `steps.rs` and dual-arm updates for `exact_baked_shaders` (`game/post/src/lib.rs:1165-1168`, `steps.rs:131-137`).

### G6. Unshadowed local lights (`Lamp`/`Spot`) and `render-core` depth-atlas scheduling limits (MATERIAL)

`Lamp` (`game/3d/src/lamps.rs:12,15`) and `Spot` (`lamps.rs:29,33`) are unshadowed clustered lights (`16×9×24` cells, up to 256 lights, `clusters.rs:8,262,331`). Shadowing them hits three layered constraints:
1. **`MAX_READS = 4` (`game/render-core/src/gpu.rs:51`) and single depth declarer (`game/render-core/src/producer.rs:770-783`):** Three sun cascades (`sun.0/1/2`, `cascade.rs:23,47,77`) already occupy three of four pass-read slots, leaving **one** slot for all local light shadows combined.
2. **Wire view limits (`gpu/device/src/types.rs:191,371`):** `CreateTextureView` takes only `(handle, texture)` (no layer/mip-targeted render view, no cube view, no depth-array binding kind).
3. **Schedule tile limits (`game/render-core/src/frame.rs:177-203`):** `ScheduledPass` has no per-pass viewport/scissor tile rect (`SetViewport`/`SetScissor` exist in `gpu/device/src/types.rs:385` but `render-core` emits them only for `PixelArt` at `pixel.rs:610-618`) and no multi-pass shared-atlas clear/load ownership contract. Packing local shadow tiles (1 tile per shadowed `Spot`, 6 face tiles per shadowed `Lamp`) into **one** shared `PassTarget::Depth("local.atlas", [S, S])` with per-pass tile viewport/scissor and clear-first/load-rest semantics fits cleanly in the remaining 4th `MAX_READS` slot without breaking wire v5 compatibility.

### G7. No general camera-independent 2D screen-space HUD overlay over lit 3D views (MATERIAL)

`game/GUIDE.md:455` documents the only built-in workaround today — attaching `PixelArt` and placing looks on a parallax-0 layer (`game/2d/src/pixel.rs:13,36`) — and explicitly notes: *"There is no general camera-independent HUD transform."*
- `post.encoded` (`game/post/src/lib.rs:1152-1160`) uses `ScheduledPass::color()` (`PassCamera::View`, `frame.rs:208-212`) and loads 3D scene depth (`depth_from(scene)`).
- Every depth-attached producer pipeline hardcodes `Compare::GreaterEqual` (`game/render-core/src/gpu.rs:944`): disabling depth writes does *not* disable depth testing. A true HUD pass needs a depth-free (`color_only` / `depth: None`) post-tonemap pass with logical-point screen projection (`PassCamera::Screen`).
- `Draw::clip != 0` is currently refused (`game/render-core/src/producer.rs:1332`), and `game/2d/src/font.rs:1-4,25,33,51` links two overlapping built-in bitmap fonts (14-glyph `BITMAPS` + 95-glyph `ASCII_BITMAPS`, while `game/2d/src/text.rs:11,477` already supports custom `GlyphSet`s with pair kerning up to 128 bytes).
- **Strict scope boundary:** Screen-space sprites, shapes, numbers, and text ONLY — **never** a layout or widget engine (`rules/DEFERRED.md` §Substrates), coexisting cleanly alongside outer Contract HUDs (`LLP 1225.003`).

### G8. Compressed texture baking (`ASTC`/`BC7`), per-target encoding selection, and bounded asset authoring limits (MATERIAL)

1. **Baker writes RGBA8 v1 only (`game/asset-bake/src/model_picture.rs:40`):** `model_picture::write_encoded` (`game/asset/src/model_picture.rs:142-162`) and `game/3d/src/models.rs:366-377,431` already support v2 `Astc4x4`, `Astc8x8`, and `Bc7` mip chains (`4×`–`16×` nominal GPU texture-storage reduction before mip block rounding at `model_picture.rs:51`; actual Brotli download savings must be measured separately), but `asset-bake` never produces v2 records.
2. **Single-encoding pools without target fallback (`game/3d/src/models.rs:431-439`):** Desktop WebGPU adapters commonly lack ASTC while mobile adapters lack BC7; a single-encoding catalogue fails across targets unless catalogues/bakes support per-target variant selection with an RGBA8 fallback (and `Capability::TextureCompressionEtc2` at `types.rs:118` currently has no `Format` variant).
3. **Documented glTF/texture authoring bounds (non-blocking inventory):** `game/asset-bake/src/gltf.rs:57,103,114,355,434` rejects required extensions and morph targets, requires vertex normals, accepts UV set 0 and URI PNG images only, and quantizes model pictures to square `256`/`512`/`1024` classes (`game/asset/src/model_picture.rs:8`).

### G9. `./game dev` transactional reload loop (`LLP 1183.009` lanes 2–5) and `./game inspect` look-report fusion (MATERIAL)

- `game/dev/tool.mjs:80,93` stubs `./game dev` to `later`. Existing modules (`serve.mjs`, `reload.mjs`, `session.mjs`, `panel.mjs`, `playtest.mjs`) provide building blocks, **but** `stageReload` (`reload.mjs:12,78`) only swaps one artifact file and defaults determinism scanning and replay verification off — it does not yet implement the full transactional watch -> snapshot -> build -> determinism check -> rollback-safe live-serve/SSE reload workflow.
- `./game inspect` (`game/dev/inspect.mjs`) reports objective PNG metrics but lacks `--look-report` structured scene-report fusion (`exact-game-native` look report beside pixel diagnostics). (Native backend parity belongs in `gpu-census`, not `./game inspect`.)

### G10. Unlinked crates (`game/upscale`, `game/clusters`, `game/id-pass`, `game/net`, `game/music`, `game/nav`) and policy/architectural reality (MATERIAL)

1. **Policy clarification (`LLP 1207 D9`, `rules/RULES.md:11`, `rules/DEFERRED.md:53`):** `LLP 1207 D9` (`llp/1207-...:118`) and `rules/DEFERRED.md:53` exempt `game/` and `gpu/` from the new-crate freeze and permit parallel capability work. However, **`rules/RULES.md:11` binds**: *"No second fresh-substrate slice before the first is linked and measured on hardware"* (`game/upscale` already grew from 1,200 to 3,324 lines with zero linked product and duplicates `game/post` tonemapping).
2. **Architectural disconnect (rewrite, not wiring):**
   - `game/upscale` (`taau.rs:423`, `fsr3.rs:711`, `pipeline.rs:284`) and `game/clusters` (`hiz.rs:190`, `cull.rs:622`) emit raw source-WGSL `CreateShaderModule` with caller-minted handles, bypassing `render-core` handle spaces, shader keys, and `--cfg exact_baked_shaders` (`P18`). Note `upscale` does *not* require `CreateTextureViewMip` while `clusters/hiz.rs` does; `upscale`'s `CameraMotionPass` (`pipeline.rs:25,62`) reconstructs camera motion from depth only and lacks moving-object/skin motion history.
   - `game/id-pass` (`gpu_frame.rs:43,52`) already runs on `ReadTexture`, lacks a depth attachment, and is depended on only by `game/playtest`.
   - `game/net`, `game/music`, and `game/nav` are deterministic CPU-only crates outside the GPU seam with zero fixture consumers.
3. **Disposition:** Do not wire raw-WGSL crates onto `render-core` prematurely. Establish baked compute execution (`LLP 1232.002`) with one minimal baked compute consumer first; freeze `net`/`music`/`nav` and hold `upscale`/`clusters` against the `RULES.md:11` hardware-measurement bar until migrated to baked shader keys (`exact_baked_shaders`) for a named consumer (and eliminate raw-WGSL/unbaked violations before any second slice).

### G11. `pieces.toml` headroom, 1,500-line file caps, and `starter-3d` byte slack (Cross-cutting constraint)

- **Piece headroom:** `gpu` (`43,919 / 43,924`, `5` lines), umbrella `game` (`163,110 / 163,110`, `0` lines), `game/physics` (`27,597 / 27,600`, `3` lines), `game/upscale` (`3,324 / 3,324`, `0`), `game/android` (`2,428 / 2,428`, `0`), `game/playtest` (`3,279 / 3,279`, `0`).
- **Tracked source files `>= 1,410` lines (1,500-line physical cap at `loop/src/checks.rs:519,557-560`):**
  `game/physics/core/src/tier_sweep_paths.rs` (`1,500`), `game/core/src/hier.rs` (`1,498`), `game/2d/src/lib.rs` (`1,494`), `game/render-core/src/frame.rs` (`1,483`), `game/scenario/src/run.rs` (`1,483`), `game/store/src/column.rs` (`1,481`), `gpu/vulkan/src/ffi.rs` (`1,478`), `game/render-core/src/renderer.rs` (`1,474`), `game/physics/3d/src/ccd.rs` (`1,474`), `game/physics/3d/src/solver/lanes.rs` (`1,458`), `game/render-core/src/producer.rs` (`1,457`), `game/session/src/lib.rs` (`1,453`), `game/core/src/save/autosave.rs` (`1,446`), `game/3d/src/producer.rs` (`1,444`), `game/render-core/src/records.rs` (`1,410`) — plus `gpu.rs` (`1,348`), `models.rs` (`1,327`), and test files up to `1,499` lines (`gpu/vulkan/tests/support/pacing.rs`, `game/render-core/tests/passes.rs` `1,493`).
- **Mandatory RFC rules:** Every sub-RFC below must (a) extract new modules before modifying any file above `1,400` lines, (b) prove `P9` `0 B` unused overhead and check `starter-3d` against `225,280 B` (recording any explicit trade), (c) update both `exact_baked_shaders` and source-assembly arms, (d) budget explicit `pieces.toml` `grow` lines (or dedicated sub-pieces for rendering crates), and (e) preserve render-only determinism (`Sim::hash` independent of GPU timing/readbacks/HUD).

## 3. Explicit Non-Goals and Deferrals (`rules/DEFERRED.md`)

- **Direct3D 12 runtime executor (`gpu/d3d12`):** Deferred behind Metal, Vulkan, and the Web command ring (`rules/DEFERRED.md:33`, `LLP 1207 D9`). (Public `gpu/bake/src/dxil.rs` compute guard is kept consistent with `gpu/bake` reflection, while `gpu/d3d12` runtime stays deferred.)
- **Desktop app hosts (`macOS`/`Windows`/`Linux`/`watchOS`/`tvOS`):** Deferred post-Beta (`rules/DEFERRED.md:30-32`).
- **Mobile embedded-world audio output and multi-workspace lockfile convergence:** Recorded deferrals (`LLP 1225` F8, F9; note `game/session/src/hosted/native.rs:107` discards unread confirmed cues on silent mounts).
- **WebGL2 fallback backend and second UI/widget layout engine:** WebGPU via `gpu/ring` remains the single browser GPU backend; Contract remains the single UI layout surface.
- **Unlinked CPU/GPU crate expansion without a shipping consumer:** `game/net`, `game/music`, `game/nav`, `game/id-pass`, `game/upscale`, and `game/clusters` receive no speculative feature expansion outside a baked, hardware-measured consumer (`rules/RULES.md:11`).

## 4. Sub-RFC Series (`LLP 1232.000`–`LLP 1232.007`)

Following panel feedback, the gaps partition into eight single-responsibility, dependency-ordered sub-RFCs:

| Sub-RFC | Gaps Closed | Dependency Order & Core Scope |
|---|---|---|
| **`LLP 1232.000`** | G1, G2 | **Wave 0 correctness, red `gpu-census` repair, and `ShadowQuality::High` / `ContactShadows` governance:** Fix the 8 unclassified methods failing `gpu-census`, widen census options & picture parity (`ShadowQuality::High`, `ContactShadows`, `ibl`, `translucency`, `mip_lod_bias`, `dither_discard`, `starter/3d`), fix `gpu/AGENTS.md`, formally govern `ShadowQuality::High`/`ContactShadows` (replacing dangling `1183.007.002` citations) with an explicit whole-buffer linear-HDR radiometric modulation contract, fix `gpu/ring` P13 preflight refusal + `Stages::Compute` leak, fix `gpu/device` compute RW+R/indirect buffer alias check, fix `Effects::until` animated water/FX wakeups, and fix `Particles3D` overflow/sorting/deadlines/`report`. |
| **`LLP 1232.001`** | G3 | **Shipping GPU capability admission and pass `TimestampQueries`:** Query and grant hardware capabilities in `gpu/metal` (`ASTC`, `BC`, `TimestampQueries`), `gpu/vulkan` (`ASTC`, `BC`, `ETC2`, `TransientAttachments`, `ShaderF16`, `MultiDrawIndirect`, `TimestampQueries`), `gpu/wgpu` (oracle alignment), and Web (`worker.mjs` + `ring/page.mjs` optional `requiredFeatures`); implement opt-in `PassTime.nanos` across Metal, Vulkan, and `gpu/ring` at `0` overhead when unrequested. |
| **`LLP 1232.002`** | G4, G10 | **Cross-executor compute, read-write storage, `CreateTextureViewMip`, `ReadBuffer`, and baked compute shaders:** Enable compute reflection + `@workgroup_size` + Metal/Vulkan/DXIL bake in `gpu/bake` & `gpu/manifest`, compute capture in `game/bake`, compute markers in Apple/Android release WGSL scanners, and full wire-v5 compute/mip-view/`ReadBuffer` execution in `gpu/metal`, `gpu/vulkan`, and `gpu/ring` with W1 cross-backend parity + determinism rule + one verified baked compute consumer; explicitly bound/freeze unlinked raw-WGSL crates until migrated. |
| **`LLP 1232.003`** | G5 | **Depth-aware multi-pass `game/post` effects:** Lift `!E::DEPTH` for multi-step effects via typed colour/depth step bindings in `game/post/src/steps.rs` (both baked & source shader arms), and upgrade `AmbientOcclusion` (Horizon GTAO) and `ContactShadows` to half-res (`level: 1`) trace + separable depth-aware bilateral blur/upsample with small-viewport fallback and W1 edge-preservation tests. |
| **`LLP 1232.004`** | G6 | **Shared depth-atlas tile scheduling in `render-core` and opt-in shadowed local lights (`Spot` & `Lamp`):** Extract schedule types out of `render-core/src/frame.rs`, add per-pass viewport/scissor tile rects and shared-target load/clear ownership to `ScheduledPass`, and add opt-in `Solids::local_shadows(LocalShadows)` packing shadowed `Spot` (1 tile) and `Lamp` (6 face tiles) into one `PassTarget::Depth("local.atlas", ...)` slot (`MAX_READS = 4` safe, `0 B` when unused). |
| **`LLP 1232.005`** | G7 | **Camera-independent 2D screen-space HUD overlay over lit 3D views:** Add `PassCamera::Screen` (logical-point ortho + DPI/safe-area aware), depth-free post-tonemap `post.hud` pass, bounded scissor clipping, folded built-in ASCII/digit font (`game/2d/src/font.rs`), and opt-in `Sprites::screen_hud()` (sprites/shapes/text only — zero layout/widget engine, `0 B` when unused, coexists cleanly with Contract HUD). |
| **`LLP 1232.006`** | G8 | **Deterministic compressed texture baking (`ASTC`/`BC7` v2) and per-target runtime fallback:** Add deterministic v2 block-compressed mip encoding/ingestion in `game/asset-bake/src/model_picture.rs` (`model_picture::write_encoded`) plus per-target variant selection with graceful RGBA8 fallback in `game/asset` and `game/3d/src/models.rs`, verified with live GPU sampling and measured VRAM/Brotli readings. |
| **`LLP 1232.007`** | G9 | **Transactional `./game dev` live reload loop (amending `LLP 1183.009` lanes 2–5), `./game inspect --look-report`, and opt-in organic 3D shapes:** Wire watch -> snapshot -> determinism scan -> staged build -> rollback-safe loopback `serve.mjs` + SSE live reload into `./game dev`; fuse structured `LookReport` JSON into `./game inspect --look-report`; add opt-in `Shape::{boulder, canopy, ribbon}` in `game/3d/src/arch.rs` (`0 B` when unused). |
