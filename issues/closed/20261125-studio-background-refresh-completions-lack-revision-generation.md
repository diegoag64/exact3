# Studio background refresh completions lack revision/generation identity, poisoning newer revisions and overwriting newer previews

**Status:** Closed
**Systems:** studio (exact-studio, exact-studio-server)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Added a per-entry monotonic generation counter and launch design revision to background refresh completions, discarded stale completions in `Board::take`, and cleared prior refusals when a live copy or current preview installs.
**Severity:** P2
**Related:** LLP 1184 (Check, then act)

Verification: verified by running.

At `9166f412`, background refresh completions in `exact_studio::Board` carry neither their launch design revision nor a per-entry generation counter:

- `studio/src/lib.rs:37` defines `type Done = (String, Result<Made, String>, Option<Copy>);`.
- `Board::tick` (`studio/src/lib.rs:272-291`) spawns a worker thread running `refresh(...)` without capturing or returning the launch `self.design` or an entry generation token.
- `Board::take` (`studio/src/lib.rs:304-324`) drains finished refreshes using the **current** `self.design` (`let design = self.design.clone();` at line `311`):
  - On `Err(why)` (line `317`), it unconditionally sets `entry.refused = Some((design, why))`, stamping a failure from an older revision onto the newer `self.design` without checking whether `self.design` changed or whether `entry.copy` is now live. Because `Board::tick` skips entries with `e.refused.as_ref().is_some_and(|(r, _)| *r == design)` (line `275`) and `Board::shown` displays `refused` whenever `*at == design` (lines `112-113`), the newer revision is permanently poisoned against refresh retries and displays the stale error (even on a live, working card).
  - On `Ok(made)` (line `315`), it checks only `entry.copy.is_none()`, never whether `made.design == self.design` or whether a newer `Select`/`Input`/`Edit` updated `entry.made` while the refresh ran. A stale completion therefore overwrites a newer preview once the card is deselected.

### Trigger
Reachable via `exact-studio-server` (`studio/server/src/main.rs:135-149`, where `Server::schedule` runs `Op::Tick { wait_ms: 25 }` on a background thread and drops the mutex while refreshes remain in flight concurrently with HTTP `POST` handlers at lines `249-252`), via the CLI session daemon (`session/src/board.rs:27`), or directly through `Board::call`:
1. At design revision `R1`, call `Op::Tick` so a background refresh starts for scenario `S`. Before it completes with `Err`, run `Op::Edit` advancing `self.design` to `R2` (which also rewrites `app.forma` concurrently via `exact_session_host::edit_token`), then tick again. (If `Op::Select(S)` also ran at `R2`, `S` is simultaneously `live: true`, `current: true`, and `refused: Some(...)`.)
2. While an `R1` refresh is in flight for `S`, run `Op::Edit` (to `R2`) + `Op::Select(S)` + `Op::Deselect(S)` (or, even at the same revision `R1`, `Op::Select(S)` + `Op::Input` + `Op::Deselect(S)`), then let the in-flight refresh complete with `Ok` and drain via `Op::Tick`.

### Actual vs. Expected
- **Actual:** (1) An `R1` refresh failure is stored as `entry.refused = Some((R2, why))`, permanently suppressing `R2` refresh attempts and showing the `R1` error for `R2` (including on live cards); (2) an in-flight `R1` (or pre-input) `Ok(made)` overwrites a newer `R2` (or post-input) preview on `entry.made`, flipping a `current: true` card back to `current: false` or discarding the post-input preview.
- **Expected:** Per `llp/1172.020-forma-and-the-design-tool-at-full-speed.rfc.md:195-197` ("Every preview-refresh completion, including failure and cancellation, carries its launch revision and request identity. A completion for revision A cannot mark B failed or suppress B's refresh."), `studio/src/lib.rs:32, 357-358`, and `rules/RULES.md` P14 ("Asynchronous work carries its identity"), stale refresh completions must be discarded when their launch revision or entry generation no longer matches.

### Verification and Siblings
**Verified by running** a standalone Rust probe compiled against the prebuilt `exact_studio` crate with a barrier-synchronized mock `Host` carrier on a copy of `apps/notes`:
- **Case 1 (`Edit` to `R2` while `R1` refresh fails):** `r1=93a72f8ad80c569e`, `r2=9bf0a7d8d5dbeef7`; after `t2` drained the `R1` failure, `card.refused` showed `Some("`s` did not reproduce: `mock` did not launch: r1 transient failure")` at `r2`, and subsequent `Op::Tick` returned `started: []` with `launches=1` (never retrying `R2`).
- **Case 1b (`Edit` to `R2` + `Select("s")` while `R1` refresh fails):** resulted in `live=true current=true refused=Some(...)` on the working live card.
- **Case 2 (`Edit` to `R2` + `Select` + `Deselect` while `R1` refresh succeeds):** card went from `before_current=true, before_design=9bf0a7d8d5dbeef7` to `after_current=false, after_design=93a72f8ad80c569e`.
- **Case 3 (`Select` + `Input` + `Deselect` at same revision while refresh succeeds):** card preview reverted from `["user-typed"]` back to `["initial"]`.

**Siblings checked:** Checked all callers of `exact_studio::Board` (`studio/server/src/main.rs` and `session/src/board.rs`); both delegate directly to `Board::call`, so both inherit the defect. Also checked `session/src/hosts.rs:480-560` (`edit_kept_design`), which compares `exact_session_host::revision` against `carrier.about().design` before committing edits and does not share this refresh-completion bug. Noted that `Board::live` (`studio/src/lib.rs:189`) also leaves any prior `entry.refused` uncleared when a scenario becomes live.

### Suggested Fix and Regression Test
- Add a monotonic `generation: u64` field on `Entry` (incremented whenever `live()`, `input()`, `edit()`, or a new refresh starts) and pass `(launch_design, generation)` through `Done`.
- In `Board::take`, clear `entry.refreshing` only when the completion's `generation` matches the entry's active refresh, and apply `Ok(made)` or `Err(why)` only if `launch_design == self.design`, `made.design == self.design` (on `Ok`), `generation == entry.generation`, and `entry.copy.is_none()`. Clear `entry.refused` when `live()` or `Ok(made)` installs a current preview.
- Add unit tests in `studio/tests/board.rs` covering (1) `R1` failure landing after `Op::Edit` to `R2` (verifying `R2` is not refused and is retried on the next tick), and (2) stale `Ok` landing after `Edit`/`Select`/`Input`/`Deselect` (verifying the newer preview is preserved).

### Siblings checked

studio/server/src/main.rs (background scheduler calls Board::call(Op::Tick)), session/src/board.rs (CLI daemon delegates to Board::call), session/src/hosts.rs:480-560 (edit_kept_design checks revision before commit)
