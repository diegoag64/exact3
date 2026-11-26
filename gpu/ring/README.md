# Browser command executor

`RingDevice` in `ring.mjs` executes the device wire format on a supplied
`GPUDevice`. JavaScript owns the GPU objects; the wasm fixture contains only
encoding and frame builders in release. Development also exports shared
validation, which `page.mjs` connects when the export is present. The worker and reply reader are shared with `gpu/web`.

Call `submit(bigintId, bytes)` with an ArrayBuffer or byte view, including a
view into wasm memory at an offset. Development runs shared Rust validation
before execution. Both builds preflight every wire tag, length and handle
generation before touching the GPU. The executor also checks arena bounds,
object identities and backend limits. It does not duplicate rendering validation.
Keep the input bytes unchanged and their buffer attached until the terminal
reply. Grow wasm memory only after that borrow ends. Buffer and texture uploads
receive subarray views of the frame arena.

Creation runs inside validation, internal-error and out-of-memory scopes.
Created objects remain staged until those scopes resolve and all deferred calls
return without throwing. PipelineReady and handles publish last. A refusal inside
the creation scopes commits nothing: no handles, uploads or rendering. A fault
after those scopes destroys unpublished creations, ends any open pass and drops
its encoder. Earlier retirements, flushed writes, readbacks and submitted command buffers
are not undone; Fault reports their byte and buffer counts. A later asynchronous WebGPU
fault may follow Committed and retains published resources. Repair can reuse
the handles of unpublished creations. Queued frames start in order after
the preceding frame resolves. `poll()` advances the barrier and returns encoded
replies; `pending()` and `lost()` drive the shared worker without idle polling.
Replies preserve submission and generation. PassTime has no timestamp value.

`attach`, `resize` and `detach` use surface ids and refuse while a frame is
staged or queued; poll those frames first. Resize requires positive integer
dimensions within device limits and checks both before changing the canvas. Canvas presents require matching
RGBA8 dimensions and COPY_SRC usage. A loss ends the generation. `recover()`
keeps the session and attachments, replacing the device only after preparation
succeeds. Clients rebuild resources in the next generation. A live-device
recovery is refused, as is a second pending recovery. Each attempt has an identity
and rechecks session lifetime after awaiting a replacement; an abandoned device
is destroyed. `free()` releases the session; later calls are refused.

The fixture exports opaque session pointers, output pointers and lengths, and
frame builders through plain C exports. Only debug-assertion builds export
input, prepare/finish and surface metadata. No Cargo feature selects validation.
Each pointer belongs to one wasm instance and stays valid only for its stated
session lifetime. The transferred test frames are copies; the upload acceptance
also executes direct wasm memory views. No binding generator runs. Build permits
only rustc and cargo subprocesses and checks that the wasm has zero imports.

Generate the descriptors, command reader and exhaustive corpus with:

```sh
CARGO_BUILD_JOBS=4 cargo run --manifest-path gpu/Cargo.toml -p exact-gpu-device --bin frames
```

The device test refuses stale descriptors, corpus and command reader, including
a new Rust command without regeneration. Generated functions use fixed offsets
for the ten repeated state and draw commands, with no command objects or schema
walk. Other commands use generated descriptor functions. The schema interpreter
is test-only. All 539 corpus cases re-encode identically; 129 hot-command cases
check WebGPU arguments and 410 cases check generated descriptors. Frame magic
and version are shared with the Rust codec.

```sh
bun gpu/ring/check.mjs
bun gpu/ring/check.mjs --functional
bun gpu/ring/check.mjs --seeds
bun gpu/ring/check.mjs --record
bun gpu/ring/tests/session.test.mjs --seeds
bun gpu/ring/build.mjs --seed-home-path
bun gpu/ring/build.mjs --seed-bindings
```

The last two commands must fail. Browser seeds run through the same acceptance
path and must fail. The browser tests are loaded from `gpu/web/tests` unchanged,
with the ring providing the same session and fixture exports. Additional checks
cover shader repair, indexed strips, multisample resolve, depth-only rendering,
upload views and WebGPU call counts. Hardware is required; fallback adapters are
refused. Safari and Firefox are outside this check.

The thresholds remain 40,000 gzip bytes, ring CPU no greater than wasm for
steady and 2,000-draw frames, and zero binding-generator steps. The block
measurement warms 100 frames and interleaves 40 blocks of 50 submissions in
three fresh browser processes. Timing includes synchronous submit, poll and
traced microtasks; encoding, reply decoding, idle waits and GPU completion are
outside. A time bar passes with at least two process medians and the pooled
median no greater than wasm. The 18-, 200- and 20,000-draw readings have no bar.

The untimed WebGPU call census counts both implementations. Steady makes 19
calls on ring and 21 on wasm: wasm scopes the write and pass separately; ring
scopes the frame once. Draw workloads make 2*draws+10 calls on each. Wasm's timed
path includes input copying, checksum, decoding and shared validation. The
release ring's direct path skips decoding into a Frame and shared validation;
it reads command fields once with bounds and handle checks. Development builds
validate under LLP 1183 D1. The measurement cannot attribute a time difference
to validation alone. Both encode outside timing; ring token manufacture includes
an isolated wasm instance outside timing. The shared worker's message path calls
the preflighting entry and is not the measured direct path.

A plain check compares runtime raw sizes and SHA-256 digests, independently of
compression. Gzip sizes name the Bun version and are measured with all installed
Bun versions, always including the running Bun; absent optional installation
directories are skipped. The largest total must fit the unchanged 40,000-byte bar. Only
`--record` writes measurement artifacts. A plain check asserts unchanged git
status. Earlier measurements remain in their original files; the fixes are
recorded in `measurement-fix1.json` and `measurement-fix2.json` beside them in `measurement-blocks.md`.

Work bounds are bytes written = k for k = 64 and 65,536 against a retained 1 MiB
buffer, and WebGPU calls <= 2*n + 12 for n wire commands at 100 and 1,000 draws.
Publication visits equal objects created at 100 and 1,000 draws with zero and
three creations; a seeded command-array scan fails that exact bound.
The generated path retains at most two decoded command records at both draw
counts; repeated commands keep only offsets in one frame allocation. Counters
wrap actual WebGPU methods only in tests. Production has no counters or mutation
hooks. Ceilings are executor plus generated reader 1,500 lines, fixture 300 Rust
lines, device generators 320 lines, and shared modules 214 lines.

`bun gpu/ring/tests/wasm-bytes.mjs <wasm>` parses code, data and name sections,
then uses the installed `c++filt` to group named function bodies. The ledgers
`wasm-before.json` and `wasm-after.json` keep each function and module sum.
Shader literals are counted separately in data. Generic bodies are attributed
by their named types; inlined work stays with its containing function.

The first paired measurement remains in `size-ledger.json`. Ring runtime downloads
sum to 70,250 gzip bytes against 192,656 for web; the 40,000-byte threshold is
missed. Steady medians tie at 0.10 ms. At 2,000 draws, ring is 2.70 ms and web is
0.90 ms, so that threshold is missed. There are zero binding steps. The ring is
not admitted by this measurement; no runtime tuning follows it.

The second paired measurement is `measurement-pass2.json`. Runtime downloads
sum to 32,630 gzip bytes. Steady medians tie at 0.10 ms. At 2,000 draws the ring
is 1.20 ms and web is 0.90 ms, so admission is still missed. The unbarred
20,000-draw medians are 6.10 ms and 3.20 ms. Both builds pass functional checks
and the 174-case malformed corpus with no partial GPU calls. Runtime code stays
fixed after this measurement.

The session exposes only encoding/submission, reply and lifecycle methods. Its
records, queues, GPU objects and direct helpers are native private fields. One
test-only export opens them in the test copy; the release build is checked for
its absence. The reader prototype and generated dispatch table are frozen and private;
the session captures its command dispatch function when the module is evaluated.
Same-realm code is not an adversary this module can keep out in general.
Destroy submits the encoded work before calling the resource destructor and
retiring the handle, matching the wasm executor’s render-before-retirement order.
Publication visits exactly the staged objects, including PipelineReady replies,
with zero visits for frames that create nothing.
Texture usage conversion is generated from the native conversion and Rust bits;
an unavailable browser TRANSIENT_ATTACHMENT constant refuses TransientAttachments.

The browser usage bit is the [WebGPU transient attachment usage](https://gpuweb.github.io/gpuweb/#dom-gputextureusage-transient_attachment).
Executor checks cover both presence and absence of that constant. The wasm
baseline currently refuses the ungranted capability in shared validation;
requesting it also remains unavailable in its conversion layer.

`bindEncoder(device, module, options)` instantiates a compiled game encoder and
constructs its session. Its properties are `device`, `wasm`, `pointer`, and
`draw(submission, view, phase)`. Draw encodes and consumes in one synchronous call;
no game encoder token leaves the session. External tokens are refused. The
fixture's token entry and the checked external bytes entry keep their contracts.
Immediate game frames read in place, staged frames copy their arena once, and
queued game frames copy commands and arena once. A queued frame that later stages
reuses that owned copy. Loss invalidates tokens and refuses staged and queued work.

Large buffer writes reuse three private staging buffers per destination, with
at most four destinations and 32 MiB across the device. Their capacity rounds up
to four bytes; the destination keeps its exact size. Optional allocation scopes
and partial-pool cleanup leave destination creation intact. New slots become
eligible only after all three allocation scopes confirm success; pending writes
go directly to the destination. An allocation error destroys only that pool.
A rejected mapping makes that slot unavailable; it sends no page fault.
Exhaustion writes directly.
An abandoned encoder returns every slot it took, including a copy that throws.
Retirement, loss and release invalidate mapping callbacks before destroying slots;
holding unmaps completed ranges and resumed mapping never takes an encoded slot.
For destinations of at least 8 MiB, the first write in the measured slow band
reserves staging at that write's size. A later write exceeding that capacity uses
the direct path, within the same pool bounds.

`bun test gpu/ring/tests/upload-confirmation.test.mjs` delays the first or second
staging allocation's out-of-memory answer for ordinary and large destinations.
It checks direct writes, frame bytes, pool cleanup and later frames, and refuses
a seed that makes unconfirmed slots eligible.

`bun test gpu/ring/tests/upload-fixes.test.mjs` keeps allocation, abandonment,
late-completion and middle-write schedules and their mutations. The allocation
check instruments only a test copy. After warming, one upload submission plus
its remap allocates eight ring-owned values at both 8,000 and 64,000 poses: two
reply objects, two callbacks, three Promise continuations and one mapped byte
view. Zero is not reached. Submission records and their staging maps are reused
only after asynchronous error scopes finish; upload views follow the arena's
backing memory. WebGPU also returns a new mapped ArrayBuffer and a mapAsync
Promise, outside the ring's count. Reply serialization and platform-internal
allocation are outside the submission law.
