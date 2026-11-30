# Web host collapses tab visibility and explicit suspend() into one boolean, drifting from sound.mjs and resuming suspended/hidden worlds

**Status:** Closed
**Systems:** game/web host/worker suspension and game/native suspend button state
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Track explicit `suspend()` separately from `document.hidden` in `game/web/host.mjs`, and clear `Side`'s held-button count in `Side::suspend(true)` on native suspension.
**Severity:** P2
**Related:** LLP 1184 (Copy-paste drift)

Verification: verified by reading.

1. **Location.** At `ae43d6e8`:
   - Web host: `game/web/host.mjs:64` (`visibilitychange` listener), `game/web/host.mjs:69` (`suspend(value)` on the handle returned by `open`), and `game/web/worker.mjs:9, 146` (single `suspended` boolean), in contrast to `game/web/sound.mjs:42, 46, 71, 77` and `game/web/worklet.mjs:15, 25`.
   - Native host sibling: `game/native/src/window.rs:268-272` (`App::suspended`) forwards `Event::Suspend(true)` directly without resetting `Side.state.2` (held-button count), whereas `Side::focus` (`game/native/src/window.rs:103-108`) resets `self.state.2 = 0` on focus loss and `World::apply(Event::Suspend(true))` (`game/native/src/world.rs:453-463`) calls `self.apply(Event::Focus(false))`.

2. **Reachable trigger.**
   - *Web (caller suspend clobbered by visibility):* Call `open(canvas, options)` (`game/web/host.mjs:3`), then call `await game.suspend(true)` while the page is visible. Next, switch tabs away and back (`document.hidden` transitions `false -> true -> false`, firing `visibilitychange`). `host.mjs:64` posts `{ type: 'suspend', value: false }`, and `worker.mjs:146` sets `suspended = false` and calls `schedule()`.
   - *Web (hidden tab resumed by caller):* While `document.hidden === true` (after `visibilitychange` suspended the worker), call `await game.suspend(false)`. `host.mjs:69` posts `{ type: 'suspend', value: false }`, clearing `suspended` in `worker.mjs:146` and scheduling frames (and unblocking held-mode `advance()` at `worker.mjs:133`) while the tab is still hidden.
   - *Native (held pointer button across suspend):* Press a mouse button (`WindowEvent::MouseInput` -> `Side::button(..., true, at)` at `window.rs:85-99`, setting `side.state.2 = 1`), then receive `ApplicationHandler::suspended` (`window.rs:268-272`) without a preceding `WindowEvent::Focused(false)`. `World::apply(Event::Suspend(true))` (`world.rs:460-462`) releases focus/contacts in the session, while `side.state.2` stays `1`. After `App::resumed`, every subsequent `Side::button` sees `before >= 1` and `self.state.2 >= 1` (`window.rs:92`), dropping `Event::Pointer(_, Phase::Down)` and `Event::Pointer(_, Phase::Up)`.

3. **Actual vs. expected result.**
   - *Actual (web):* Tab visibility and explicit `game.suspend(value)` overwrite each other in `worker.mjs`'s single `suspended` flag. Returning to a tab silently resumes an explicitly suspended simulation while `sound.mjs:46` (`const run = gestured && !document.hidden && !suspended && !closed`) keeps audio suspended, desynchronizing simulation and audio; conversely `game.suspend(false)` while hidden resumes the worker while audio stays suspended.
   - *Actual (native):* `Side.state.2` drifts out of sync with the world session on `App::suspended`, causing `Side::button` to silently drop pointer `Down`/`Up` phases after resume until an unfocused event arrives.
   - *Expected:* The simulation runs only while the page is visible **and** not explicitly suspended (`!document.hidden && !suspended`), matching `game/web/sound.mjs:46`, `game/web/worklet.mjs:25`, and `game/web/README.md:151-152` ("while the page shows and the session is not suspended"). On native, suspending the window resets `Side`'s held-button count just as `Side::focus(false)` does (`game/native/src/window.rs:101-108`, tested in `game/native/tests/turns.rs:741-784`).

4. **Verification and siblings.** Verified by reading `host.mjs`, `worker.mjs`, `sound.mjs`, `worklet.mjs`, `window.rs`, and `world.rs`.
   - Siblings checked: `game/web/sound.mjs:46` and `game/web/worklet.mjs:25` already separate independent suspension/pause reasons; `game/native/sound/src/lib.rs:357-365` and `game/native/sound/src/handoff.rs:64` have only one suspension source (`World::apply(Event::Suspend)`); `host/web/timer-waits-glue.js:61` and `host/web/gpu-glue.js:185-197` do not expose an independent programmatic `suspend()` API alongside `visibilitychange`.

5. **Suggested fix and regression test.**
   - In `game/web/host.mjs`, track `let suspended = false;` and compute the worker's effective suspension as `suspended || document.hidden` in both the `visibilitychange` listener and `suspend(value)` (and apply initial `document.hidden` if true on start), keeping `messages.json` and `worker.mjs` intact.
   - In `game/native/src/window.rs`, add `Side::suspend(&mut self, suspended: bool)` that clears `self.state.2 = 0` when `suspended` is `true` before forwarding `Event::Suspend(suspended)`, and call `side.suspend(true)` / `side.suspend(false)` from `App::suspended` and `App::resumed`.
   - Add a web check in `game/web/tests/heard.mjs` (or `browser.mjs`) that calls `game.suspend(true)`, toggles `document.hidden` `true -> false`, and verifies both the simulation tick count and audio remain suspended (and `game.suspend(false)` while hidden stays suspended until visible); add a unit test in `game/native/tests/turns.rs` asserting that `side.button(left, true, ...)` followed by `side.suspend(true)` and `side.button(left, true, ...)` forwards a fresh `PointerPhase::Down`.

### Siblings checked

Checked game/web/sound.mjs:46 and game/web/worklet.mjs:25 (already separate causes), game/native/sound/src/lib.rs:357-365 and handoff.rs:64 (single source from World::apply), and host/web/timer-waits-glue.js:61 / gpu-glue.js:185-197 (no separate programmatic suspend API).
