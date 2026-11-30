# Failed open() leaks worker and DOM listeners; close() skips teardown on error and races in-flight AudioContext reopen

**Status:** Closed
**Systems:** game/web page host and Web Audio lifecycle
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Clean up listeners, observers, and the worker on failed `open()`, make `close()` idempotent and error-tolerant, and guard in-flight `AudioContext` reopens and callbacks in `sound.mjs` against `closed`.
**Severity:** P2
**Related:** LLP 1184 (Mid-flight cancellation and teardown)

Verification: verified by running.

At `ae43d6e8`, `game/web/host.mjs` and `game/web/sound.mjs` have three lifecycle teardown leaks/races:

1. **Failed `open()` leaks the worker and 9 DOM listeners (`game/web/host.mjs:4,23-52`):** `open()` spawns `worker` (line 4) and attaches `keydown`, `keyup`, `blur` (on `canvas` and `window`), `lostpointercapture`, and all four `pointer*` listeners (lines 27-46) before calling `canvas.transferControlToOffscreen()` (line 50) and `await request('start', ...)` (line 52) with no `try`/`catch`.
2. **`close()` skips teardown on error (`game/web/host.mjs:54,68-69,73`):** `close()` runs `release(); SOUND && await sound?.then(s => s.close()); abort.abort(); observer.disconnect(); media.removeEventListener('change', ratioChanged); await request('stop'); worker.terminate();` with no `try`/`finally` (and `sound` at line 54 has no `.catch()`). If `sound` initialization or `s.close()` rejects, `abort.abort()`, `observer.disconnect()`, `media.removeEventListener(...)`, `request('stop')`, and `worker.terminate()` are all skipped; if `request('stop')` rejects, `worker.terminate()` is skipped.
3. **`sound.mjs` races `close()` against in-flight `AudioContext` reopen/gesture (`game/web/sound.mjs:45-79`):** `opened.onstatechange = () => { if (opened.state === 'closed' && !closed) open(); };` (line 63) invokes `open()` without `.catch()` and without tracking it. Inside `open()` (lines 58-67), `closed` is never rechecked across `await opened.suspend()`, `await mixer(...)`, `await send({ port })`, or `await send({ open })`; similarly `gesture` (line 69) and `visibilitychange` (`apply`, line 71) are unguarded `async` DOM listeners.

### Trigger
From the page entry points (`game/web/index.html:12-15`, `game/fixtures/belfry/web/index.html:18-25`, `game/fixtures/lantern-field/web/index.html:13-14`):
1. Load a page where `start` rejects (for example WebGPU unavailable, fallback adapter refused, or invalid start arguments), then move the pointer over the canvas or press a bound game key.
2. Call `game.close()` when `sound` rejected during startup or when `request('stop')` rejects (for example after a worker error).
3. On a sounding game, have the browser close the `AudioContext` (triggering `opened.onstatechange` -> `open()`), and call `game.close()` while `open()` is awaiting `mixer(...)` (`addModule`).

### Actual vs. Expected
- **Actual:**
  1. On failed `open()`, the worker is never terminated and all 9 listeners remain active while `open()` returns no handle. Furthermore, because `request('start')` rejects via `reply` (`host.mjs:20`) without calling `failure()`, `failed` stays `false`; the first `pointermove` over the canvas fires `postInput` -> `request('input')` against the unstarted worker (`worker.mjs:131`, throwing `TypeError` on `wasm.next_tick`), whose `.catch(failure)` (`host.mjs:24`) invokes `options.onError` and overwrites `#status` from the WebGPU refusal message to a `TypeError`, while bound keys still call `event.preventDefault()`.
  2. On error during `close()`, listeners, observers, and/or the worker remain leaked.
  3. On `close()` mid-reopen in `sound.mjs`, once `mixer(...)` resolves, `open()` still calls `send({ port })` / `send({ open })` / `apply()` against the closed context or stopped worker and produces an unhandled promise rejection.
- **Expected:** `game/web/README.md:60` ("Without WebGPU, the page displays the refusal and remains usable"), `game/web/README.md:151-155` (`sound.mjs` closes its `AudioContext` with the game), and `rules/RULES.md` P12/P14 require failed startup to release all resources/listeners, `close()` to complete cleanup unconditionally, and in-flight async audio opens to abort cleanly when `closed` becomes true.

### Verification and Siblings Checked
Verified by running two Bun probes importing `game/web/host.mjs` and `game/web/sound.mjs` directly at `ae43d6e8` with mocked DOM/Worker/AudioContext objects:
- Probe 1 (failed `open()`): confirmed `terminated: 0`, `activeAfterFail: 9`, and dispatching `pointermove` posted `'input'` and invoked `onError` with `TypeError` (overwriting the initial WebGPU refusal).
- Probe 2 (`close()` and `sound.mjs` reopen race): confirmed rejecting `request('stop')` left `terminated: 0`, and calling `s.close()` while a reopened `AudioContext` awaited `audioWorklet.addModule` still posted `{ port }` after close and produced an unhandled rejection (`Error: worker stopped`).
Sibling sites checked:
- `game/native/src/window.rs:144-156,187-233,262-265` (`App::open` cleans up via RAII on error; `Side::drop` always stops, joins, and drops surfaces — safe).
- `game/native/sound/src/lib.rs:207,266-295` (`Heard` tags opens by `generation` and ignores stale completions — safe).
- `host/web/sound-glue.js:68` (catches `ctx.resume()` rejections; does not reopen closed contexts — safe).
- `web/src/list-window.js:20` (synchronous teardown calls `abort.abort()`, `observer.disconnect()`, `cancelAnimationFrame` with no unguarded awaits — safe).

### Suggested Fix and Regression Test
1. In `game/web/host.mjs`, wrap setup after `worker` creation (lines 5-64) in `try { ... } catch (error) { abort.abort(); observer?.disconnect(); media?.removeEventListener('change', ratioChanged); worker.terminate(); throw error; }` (or attach input listeners only after `await request('start', ...)` succeeds).
2. In `host.mjs:73` (`close()`), disconnect listeners/observers immediately and use `try`/`finally` so `abort.abort()`, `observer.disconnect()`, `media.removeEventListener('change', ratioChanged)`, `await sound?.then(s => s.close()).catch(() => {})`, `await request('stop').catch(() => {})`, and `worker.terminate()` always complete (and make `close()` idempotent).
3. In `game/web/sound.mjs`, track an open generation / `opening` promise, recheck `if (closed || opened !== context)` after every `await` in `open()` (closing `opened` and returning early if closed), guard `gesture()` and `apply()` against `closed`, and handle rejections from `onstatechange`/`gesture`/`visibilitychange` callbacks.
Add unit tests under `game/web/tests/` covering failed `open()` cleanup, `close()` cleanup when `sound` or `stop` rejects, and `close()` racing an in-flight `AudioContext` reopen.

### Siblings checked

game/native/src/window.rs:144-156,187-233 (safe), game/native/sound/src/lib.rs:207,266-295 (safe), host/web/sound-glue.js:68 (safe), web/src/list-window.js:20 (safe)
