# Worker stop frees WASM Session without marking session stopped, causing use-after-free and double-free in watchLoss, live, and message callbacks

**Status:** Closed
**Systems:** game/web worker teardown and WASM session ABI
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Mark the worker stopped and clear `pointer`, `wasm`, `device`, and sound handles before freeing the device and WASM session, guarding `watchLoss`, `live`, `schedule`, `fail`, and `onmessage`.
**Severity:** P1
**Related:** LLP 1184 (Mid-flight cancellation and teardown)

Verification: verified by running.

At `ae43d6e8`, `case 'stop'` in `game/web/worker.mjs:151` executes `stopCallback(); device.free(); wasm.session_free(pointer); return;` without setting a stopped guard, setting `failed`, or clearing `pointer`.

### Trigger
From the real page host entry point `game.close()` (`game/web/host.mjs:73`), which posts `{ type: 'stop' }` and only calls `worker.terminate()` after awaiting the cross-thread reply (and allows repeated/concurrent `close()` or other requests before termination):
1. **Normal `close()` via `watchLoss`:** `start` calls `watchLoss()` (`game/web/worker.mjs:128`), registering `device.lost().then(() => enqueue(...))` (`worker.mjs:98-105`). During `stop`, `device.free()` (`gpu/ring/ring.mjs:434`) sets `#closed = true` and calls `this.#raw.destroy()`, which resolves `raw.lost` and therefore `this.#loss` (`ring.mjs:129-136`). Before the main thread receives the `stop` reply and terminates the worker, the `watchLoss` callback runs on `chain` with `failed === false`, calls `device.generation()` (`worker.mjs:101`), throws `'session released; fix: open a new session'` (`ring.mjs:138-139`), and enters `fail(error)` (`worker.mjs:53-57`), which calls `wasm?.panicked(pointer)` on the freed `Session` pointer and posts a spurious `failure` message.
2. **Queued `rAF` `live(now)` callback:** In live mode, if `stop` is queued on `chain` behind an awaiting step (such as `draw` draining or `resize`) and a pending `requestAnimationFrame` fires before `stop` executes, `schedule`'s callback clears `callback = undefined` and enqueues `live(now)` behind `stop` (`worker.mjs:85-87`). When `stop` runs, `stopCallback()` is a no-op (`callback === undefined`), `session_free(pointer)` frees `Box<Session>`, and on the very next microtask `live(now)` passes `if (held || suspended || failed) return;` (`worker.mjs:91`) and calls `invoke('live', now)` (`wasm.panicked(pointer)` and `wasm.live(pointer, now)`) on the freed pointer.
3. **Repeated `stop` or post-`stop` messages:** `onmessage` (`worker.mjs:156-164`) has no stopped guard. A second `stop` (for example two concurrent `game.close()` calls) invokes `wasm.session_free(pointer)` twice, double-freeing `Box::from_raw(s)` (`game/web/src/exports.rs:67-70`); any other post-`stop` message (including `sound` at `worker.mjs:153` invoking `wasm.sound_take(sound, session)` in `game/web/sound-worker.mjs:13`, or any error path hitting `wasm?.panicked(pointer)` at `worker.mjs:159,162`) dereferences the freed pointer.

### Actual vs. Expected
- **Actual:** Freed `Session` memory in WASM linear memory is dereferenced (or double-freed via `Box::from_raw`), violating `exports.rs:64-65` and producing spurious `failure` notifications on clean teardown.
- **Expected:** `game/web/src/exports.rs:64-65` (`The pointer was returned by session_new and is released exactly once`), `game/web/README.md:49` (`Every pointer belongs to one wasm instance and is invalid after session_free`), and `rules/RULES.md` P14 require that no callback or message touch `pointer` or call `session_free` again after `stop`.

### Verification and Siblings Checked
Verified by running a Bun probe directly importing `RingDevice` from `gpu/ring/ring.mjs` with `worker.mjs`'s exact `watchLoss`, `enqueue`, `fail`, and `stop` sequence: calling `device.free()` and `wasm.session_free(pointer)` immediately resolved `device.lost()`, caused `device.generation()` to throw `'session released; fix: open a new session'`, entered `fail()`, invoked `wasm.panicked(pointer)` after `session_free` (`panickedCalls: 1`), and recorded the spurious failure. The queued `rAF` `live(now)` and duplicate/post-`stop` message paths were verified by reading `game/web/worker.mjs:52-164`, `game/web/sound-worker.mjs:6-28`, and `game/web/src/exports.rs:64-70`.
Sibling sites checked:
- `game/web/tests/fix2.mjs:66` (`d.free(); w.session_free(p);` in a standalone `finally` with no `watchLoss`, `rAF`, or message queue — safe).
- `game/native/src/world.rs:452,534-536,698-702` (`Event::Close` sets `self.on.closed = true` and exits the loop cleanly before drop — safe).
- `game/web/sound-worker.mjs:6-28` (captures `session` pointer; exposed to post-`stop` `sound` messages unless `worker.mjs` blocks dispatch and clears `heard` on `stop`).

### Suggested Fix and Regression Test
Track a `stopped = false` flag in `serve()` (`game/web/worker.mjs:9`). In `case 'stop'`: if `stopped` return; set `stopped = true`, call `stopCallback()`, capture and clear `const p = pointer; pointer = 0; const d = device; device = undefined; heard = undefined;`, then call `d?.free()` and `if (p) wasm.session_free(p)`. Guard `live`, `watchLoss`, `fail`, `schedule`, and `onmessage` (short-circuiting when `stopped` is true), and check `pointer` before calling `wasm?.panicked(pointer)` at lines 55, 159, and 162. Add a test in `game/web/tests/` covering `close()` during active `watchLoss`, queued `rAF` behind `stop`, and duplicate `stop` / post-`stop` messages, asserting zero WASM calls after `session_free` and zero spurious `failure` messages.

### Siblings checked

game/web/tests/fix2.mjs:66 (safe), game/native/src/world.rs:452,534-536,698-702 (safe), game/web/sound-worker.mjs:6-28 (exposed via worker.mjs:153 post-stop sound dispatch)
