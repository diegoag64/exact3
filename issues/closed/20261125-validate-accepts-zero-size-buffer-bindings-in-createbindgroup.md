# validate accepts zero-size buffer bindings in CreateBindGroup, causing WgpuDevice to bind the entire remaining buffer while RingDevice refuses

**Status:** Closed
**Systems:** exact-gpu-device validation, exact-gpu-wgpu, and gpu/ring WebGPU executor
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Required nonzero buffer binding sizes in `exact_gpu_device::validate` for `CreateBindGroup` and asserted a nonzero binding size in `WgpuDevice`'s bind-group execution path.
**Severity:** P2
**Related:** LLP 1184 (Boundaries)

Verification: verified by running.

At `9166f412`:
- `gpu/device/src/validate.rs:159-182`: `TableView::buffer` checks only `d.usage.contains(usage) && offset.checked_add(size).is_some_and(|end| end <= d.size)`, accepting `size == 0` whenever `offset <= d.size`.
- `gpu/device/src/validate.rs:397-409` (`CreateBindGroup`) and `gpu/device/src/validate.rs:789-791` (`Validator::draw`): validate `BindingResource::Buffer(b, o, s)` through `self.table.buffer(...)` without requiring `*s > 0`, unlike `SetVertexBuffer` (line 629) and `SetIndexBuffer` (line 638).
- `gpu/wgpu/src/execute.rs:92-97`: translates `BindingResource::Buffer(h, offset, size)` to `wgpu::BufferBinding { buffer, offset: *offset, size: NonZeroU64::new(*size) }`, silently mapping `size == 0` to `None` ("bind from `offset` to the end of the buffer").
- `gpu/ring/ring.mjs:325-327`: translates `Buffer` entries to `{buffer: get('Buffer', r.handle), offset: number(r.offset), size: number(r.size)}`, passing `size: 0` literally to `GPUDevice.createBindGroup`.

### Reachable trigger
Submit a frame through `WgpuDevice::submit` / `WebDevice::submit` and `RingDevice::submit` containing `Command::CreateBuffer(buf, BufferDesc { size: 1024, usage: BufferUsage::UNIFORM | BufferUsage::STORAGE })`, `Command::CreateBindGroupLayout`, and `Command::CreateBindGroup` with `BindingResource::Buffer(buf, 0, 0)` (or `BindingResource::Buffer(buf, 1024, 0)`).

### Actual vs. expected
- **Actual:**
  - `validate()` accepts both `(offset=0, size=0)` and `(offset=1024, size=0)`.
  - On `WgpuDevice` (native and `wasm32`), `NonZeroU64::new(0)` becomes `None`, so `(offset=0, size=0)` commits and silently binds the entire remaining 1024-byte buffer to the shader, whereas `(offset=1024, size=0)` slips past shared validation and is refused by backend validation (`BindingZeroSize`).
  - On `RingDevice`, `number(r.size)` passes `size: 0` directly to `GPUDevice.createBindGroup`, which WebGPU forbids (per the WebGPU specification, an explicit `GPUBufferBinding.size` of `0` fails validation with a zero binding size error), causing the same validated frame to commit on `WgpuDevice` and be refused on `RingDevice`.
- **Expected:** Under `rules/RULES.md` P11 ("One semantics, one implementation") and P13 ("Check before acting, fail loudly"), and consistent with `SetVertexBuffer` and `SetIndexBuffer`, shared validation in `gpu/device/src/validate.rs` must reject zero-size buffer bindings (`*s > 0`) in `CreateBindGroup` so every executor agrees and `WgpuDevice` never silently widens `size == 0` to the whole buffer.

### Verification and sibling sites
Verified by running two standalone probes against the compiled crates at `9166f412`:
1. Native Rust probe linking `exact_gpu_device` and `exact_gpu_wgpu` (`wgpu 30.0.2`, Metal):
   - `exact_gpu_device::validate` returned `Ok` for both `(offset=0, size=0)` and `(offset=1024, size=0)`.
   - `WgpuDevice::submit` + `poll()` committed `(offset=0, size=0)`, and a render pass drawing with that zero-size uniform binding read back `[0, 255, 0, 255]` from the 1024-byte uniform buffer, proving `WgpuDevice` bound the remaining buffer bytes.
   - `WgpuDevice::submit` + `poll()` refused `(offset=1024, size=0)` at backend creation scope with `wgpu validation: ... Buffer with '' label binding size is zero`.
2. Bun probe importing `gpu/ring/ring.mjs`:
   - Submitting the same encoded `(offset=0, size=0)` frame passed `{ buffer, offset: 0, size: 0 }` literally to `raw.createBindGroup`.

Siblings checked:
- `SetVertexBuffer` (`gpu/device/src/validate.rs:626-633`): already requires `*s > 0 && o % 4 == 0`.
- `SetIndexBuffer` (`gpu/device/src/validate.rs:634-642`): already requires `*s > 0 && o % align == 0 && s % align == 0`.
- `CreateBuffer` (`gpu/device/src/validate.rs:324-330`): already requires `d.size > 0`.
- `DrawIndirect` / `DrawIndexedIndirect` (`gpu/device/src/validate.rs:668-683`): checks fixed nonzero sizes `16` / `20`.
- `WriteBuffer` (`gpu/device/src/validate.rs:486-498`, `gpu/wgpu/src/upload.rs:90`): zero-length writes are valid no-ops in WebGPU and handled explicitly by early return.

### Suggested fix and regression test
In `gpu/device/src/validate.rs:397-409` (`CreateBindGroup`), require `*s > 0` (e.g., `require(*s > 0, "buffer binding size; fix: supply a nonzero binding size")?;`) alongside `self.table.buffer(...)`. Add a test in `gpu/device/src/validation_tests.rs` asserting `validate()` refuses `BindingResource::Buffer(buf, 0, 0)` and `BindingResource::Buffer(buf, buf_size, 0)` at the `CreateBindGroup` command index with that message.

### Siblings checked

Checked SetVertexBuffer (gpu/device/src/validate.rs:626-633), SetIndexBuffer (gpu/device/src/validate.rs:634-642), CreateBuffer (gpu/device/src/validate.rs:324-330), DrawIndirect/DrawIndexedIndirect (gpu/device/src/validate.rs:668-683), and WriteBuffer (gpu/device/src/validate.rs:486-498, gpu/wgpu/src/upload.rs:90). All other non-empty buffer range commands already enforce size > 0.
