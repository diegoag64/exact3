# Shared validation performs O(N^2) scans in CreateBindGroup and O(D * T * R) linear pass.reads scans on every Draw

**Status:** Closed
**Systems:** exact-gpu-device shared frame validator
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Indexed bind-group layout bindings in `Live::Layout(BTreeMap<u32, BindingKind>)` and active render-pass texture reads in `Validator::pass_reads: BTreeSet<Handle<Texture>>`, replacing linear scans during `CreateBindGroup` and `Draw`.
**Severity:** P2
**Related:** LLP 1184 (Quadratic work, stack depth and allocation)

Verification: verified by running.

At `9166f412`, `exact_gpu_device::validate` performs two unbounded linear scans inside nested loops over `Vec` fields on every validated frame before any backend limit checks run:

1. **Bind-group validation (`gpu/device/src/validate.rs:10, 368-396`)**: `Live::Layout(Vec<BindingLayout>)` stores layout entries in a `Vec` (even though `CreateBindGroupLayout` at lines `369-373` already builds a `BTreeSet` of binding numbers). In `CreateBindGroup` (lines `386-395`), the loop over `entries` calls `expected.iter().find(|x| x.binding == e.binding)` on every entry. Neither `wire::decode` (`gpu/device/src/wire.rs:70-76`) nor `CreateBindGroupLayout` caps entry count, and `WgpuDevice::check_limits` (`gpu/wgpu/src/submit.rs:28-107`) runs only after `validate()` succeeds (and checks no bind-group binding limit). A single frame with `N` layout and group bindings executes `O(N^2)` comparisons.
2. **Per-draw sampled texture check (`gpu/device/src/validate.rs:296, 581-591, 610, 775-804`)**: `Validator.pass` retains `PassDesc` with `reads: Vec<Handle<Texture>>`. `BeginRenderPass` (lines `581-591`) validates `p.reads` without deduplicating or indexing it into a set (unlike `writes: BTreeSet` at line `533`). On every `Draw`, `DrawIndexed`, `DrawIndirect`, and `DrawIndexedIndirect` (lines `661-683`), `Validator::draw` iterates every binding in every bound bind group and runs `pass.reads.contains(&t)` at line `798`, taking `O(D * T * R)` comparisons per render pass for `D` draws, `T` texture bindings, and `R` declared `pass.reads` entries.

### Trigger
Decode and validate an encoded wire frame via any public entry point (`exact_gpu_device::validate`, `Recorder::submit` at `gpu/device/src/lib.rs:84-85`, `WgpuDevice::submit` -> `WgpuDevice::start` at `gpu/wgpu/src/submit.rs:117`, `WebDevice::submit` at `gpu/web/src/browser.rs:114-135`, or the development web ring validator `prepare` at `gpu/ring/fixture/src/lib.rs:50-56`) containing either:
- `CreateBindGroupLayout` + `CreateBindGroup` with `N` bindings ordered in reverse; or
- `BeginRenderPass` with `R` entries in `reads` (unique or repeated, with the sampled texture last) followed by `D` `Draw` commands sampling that texture.

### Actual vs. Expected
- **Actual:** Validation cost grows quadratically with binding count (`O(N^2)`) and with the product of draws and pass reads (`O(D * T * R)`), allowing small wire frames to burn hundreds of milliseconds in release builds (and seconds in debug builds where the development ring validator runs) before any GPU backend runs.
- **Expected:** Validation work scales proportionally with command and entry counts (`rules/RULES.md` P1; `gpu/README.md` cost laws and `validate.rs`'s existing use of `BTreeMap`/`BTreeSet` for handle, write, and duplicate-binding lookups), using indexed lookups (`O(log N)`) rather than nested linear scans.

### Verification and Siblings
**Verified by running** a standalone optimized (`rustc -O`) probe compiled directly against `gpu/device/src/lib.rs` through `encode` -> `decode` -> `validate`:
- `CreateBindGroup` reversed bindings: `N=1,000` (28 KB wire) `133.5 µs`; `N=5,000` (140 KB) `2.63 ms` (19.7x for 5x input); `N=20,000` (560 KB) `36.48 ms`; `N=50,000` (1.40 MB) `210.04 ms` (1,573x for 50x input).
- `BeginRenderPass` + `Draw` reads scan: `R=1,000, D=1,000` (28 KB wire) `421.4 µs`; `R=5,000, D=5,000` (140 KB) `8.78 ms` (20.8x for 5x input); `R=20,000, D=20,000` (560 KB) `126.72 ms` (301x for 20x input).

**Siblings checked:** Audited all `.contains(`, `.find(`, and `.position(` calls across `gpu/device/src/`, `gpu/wgpu/src/`, and `gpu/ring/ring.mjs`. All other lookups in `validate.rs` use `BTreeMap`/`BTreeSet` or bitflags; `validate.rs:269` scans remaining commands only once on error return (`O(N)`); `gpu/wgpu/src/submit.rs:196` advances `i = end` past each pass (`O(N)`). `gpu/ring/ring.mjs` uses `Map` lookups in `#checkCommand`/`#preflight`, but development builds call `exact_gpu_device::validate` via `gpu/ring/fixture/src/lib.rs:56` and therefore inherit both defects.

### Suggested Fix and Regression Test
- Change `Live::Layout(Vec<BindingLayout>)` to `Live::Layout(BTreeMap<u32, BindingKind>)` populated during `CreateBindGroupLayout` (which also replaces the temporary `keys: BTreeSet`), and look up `expected.get(&e.binding)` in `CreateBindGroup`.
- Store `pass_reads: BTreeSet<Handle<Texture>>` on `Validator` populated once in `BeginRenderPass` (cleared on `EndRenderPass`), and check `self.pass_reads.contains(&t)` in `Validator::draw`.
- Add unit tests in `gpu/device/src/validation_tests.rs` verifying linear scaling (or explicit operation bounds) for large reversed `CreateBindGroup` entries and passes with many `reads` and `Draw` commands.

### Siblings checked

gpu/device/src/validate.rs (all other lookups use BTreeMap/BTreeSet/bitflags; line 269 runs once on error), gpu/wgpu/src/submit.rs (line 196 advances i = end, O(N)), gpu/wgpu/src/execute.rs, gpu/ring/ring.mjs (#checkCommand/#preflight use Map; dev validator calls exact_gpu_device::validate via gpu/ring/fixture/src/lib.rs:56)
