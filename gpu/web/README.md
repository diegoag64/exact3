# Browser GPU commands

`exact-gpu-web` owns one stable session on its creating thread. `open(canvas?)`
creates it; an optional canvas attaches as surface 0. `recover()` borrows the
session and replaces its device only after configuring every attachment. Failed
recovery preserves the session and generation for retry. Recovery of a live
device is refused. Await host operations before calling another session method.

`attach(surface, canvas)`, `resize(surface, width, height)` and `detach(surface)`
are host calls, driven from Lifecycle actions. No lifecycle driver is installed.
A target is an HTMLCanvasElement or OffscreenCanvas. Each present names a
SurfaceId and a texture matching that canvas's current dimensions, with RGBA8
format and COPY_SRC usage. The native executor retains offscreen textures.
Recovery retains attachments; clients rebuild resources in the new generation.
Frame wire version 4 carries the surface id and texture layers; older frame versions are refused.

`submit(bigintId, encodedFrame)` decodes and validates a frame. `poll()` drains
encoded replies and advances staged creation scopes. `pending()` tells the host
whether work remains; `lost()` provides the loss wakeup while idle. `adapter()`
returns the creating device's adapter info, including `isFallbackAdapter`.
Malformed input and host-operation failures carry repair text.

The worker handles messages on one arrival-ordered chain. It reports starting,
ready, recovering or failed. Start with `{type:'start', canvas}` (or `{canvas}`),
then transfer `{id, frame}` buffers with fresh bigint ids. Frames wait during
startup and recovery. Host operations are `{type:'recover'}`, `{type:'attach',
surface,canvas}`, `{type:'resize',surface,width,height}` and `{type:'detach',surface}`.
A repeated start is refused. `{type:'stop'}` cancels outstanding ids, acknowledges
stop and closes; the page stops posting after requesting stop.

Reply batches carry transferred `replies` bytes plus `terminals`, one terminal
record per submitted id: committed, refused or cancelled. Terminal labels are
projections of the Rust replies; readbacks can follow a commit. Submit timing
travels with the terminal, never as an early acceptance acknowledgement. A poll
or posting exception reports one reason, cancels outstanding ids and refuses
later frames with recovery/restart instructions. An idle worker schedules no
callback and posts nothing; a device loss promise wakes it without polling.

The Rust wire declarations generate `reply-schema.mjs` and the exhaustive
`tests/reply-cases.hex.txt` corpus via `Reply::examples()`. Regenerate with:

```sh
CARGO_BUILD_JOBS=4 cargo run --manifest-path gpu/Cargo.toml -p exact-gpu-web-fixture --bin replies
```

A hostless test regenerates both in memory and compares committed bytes. The
JavaScript reader consumes the generated fields, tags and format choices.
Browser acceptance reencodes every decoded corpus field and checks exact bytes,
truncations, corruptions and malformed tags with repaired checksums.

`bun gpu/web/build.mjs` builds release wasm with registry, sysroot and workspace
path remapping, runs wasm-bindgen 0.2.127, and prints raw/gzip sizes. The build
refuses any builder home path in `dist/`. `--seed-home-path` proves that check
refuses a contaminated artifact. `size-ledger.json` records production sizes.

`bun gpu/web/check.mjs` builds and checks the native recording, page and worker,
real loss/recovery, two canvas screenshots, resizing, detach refusal, serialized
startup/recovery, exception cancellation and idle work. It reports the actual
creating adapters. Software exits nonzero unless `--allow-software` is explicit.
Unavailable Chromium/WebGPU is NOT RUN with exit 2. An executed Safari failure
exits nonzero; unavailable Safari automation remains NOT RUN. No settings change.

Readback requires 52,736 black, 9,600 red and 3,200 green pixels at 256 square,
with zero tolerance; 128 square has one quarter of each count. Screenshot
allowance is 64 pixels per colour. After the last reply, 60 animation frames
must contain zero polls and unsolicited messages. Writing k bytes of a retained
1 MiB buffer uploads exactly k, at k=64 and 65,536. The counter sits inside the
belt write. Timing uses performance.now and medians of 30 fresh navigations per
placement. Production wasm excludes counters, fixture exports and mutation hooks.

Each `--seed` fails the same acceptance path: wrong-clear, worker-clear, replay,
reply-truncated, stale-handle, lost-write, no-webgpu, recovery-consumed, early-drop,
idle-poll, live-recovery, detach-ignored, resize-ignored, lost-attachments,
out-of-order and whole-buffer. The last two mutate the executor's
waiting queue and actual belt writes while keeping producer requests unchanged.
`--fix recovery|worker|postingAndStop|workerSurfaces|surfaces|measurement|schema|all` runs a
bounded part of acceptance. `bun gpu/web/tests/qualification.mjs` checks refusal
of software, missing adapter flags and executed Safari failures.

Non-test source ceilings are web Rust 650 and JavaScript 420; the shared fixture
and generator count as Rust. Device has 1,900 lines plus a 120-line allowance;
wgpu has 1,500 plus 120 for multiple attachments and recovery. Every source file
remains below 1,500 lines. No native window, script-only executor, rebuilt
standard library, wasm-opt or app page is included.
