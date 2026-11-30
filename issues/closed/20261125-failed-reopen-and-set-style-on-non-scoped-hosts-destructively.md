# Failed reopen and set-style on non-scoped hosts destructively mutate the live host before verifying replay, leaving session and host state diverged

**Status:** Closed
**Systems:** host reopen / embedded interim host / plain-host style editing
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Routed non-carrier resident iOS reopens through candidate-isolated scoped replay, validated Interim styled edits and reopens on fresh candidate sessions before committing or adopting, and staged plain-host style commits and reopen probes before mutating live hosts.
**Severity:** P2
**Related:** LLP 1184 (Halfway failure)

Verification: verified by reading.

At `9166f412`, three non-scoped host paths mutate the live host (and, in one case, the session journal) before validating replay or committing to disk, leaving session metadata and host state diverged on refusal:

1. **`Running::reopen` fallback path (`session/src/hosts.rs:1202-1251`):** Used by `Launched::Plain` (`Interim`, the `"engine"` host registered at `cli/src/session.rs:16-23`) and `Launched::Staged` (non-carrier `Ios` apps where `host.carrier.is_none()`, selected at `session/ios/src/lib.rs:76-85`). Line `1202` immediately sends `Record::Relaunch` to the live host—destroying its running state, URL, revisions, and outstanding capabilities—before replaying `held.journal[..n]` in place (`hosts.rs:1212-1224`) and verifying `reached == wanted` and `Record::Texts` (`hosts.rs:1228-1236`). Any refusal or mismatch at lines `1216`, `1219-1222`, `1226`, or `1237-1241` returns `Err(Refused::new(Code::NotReproduced, ...))` while skipping lines `1242-1250`, leaving `held.host` relaunched and partially replayed with newly minted capabilities while `Running` still advertises the pre-reopen checkpoint, un-truncated `held.journal`, and stale `held.released` capabilities.
2. **`Interim::styled` (`session/host/interim/src/lib.rs:330-387`):** Line `345` overwrites `self.copy/app.contract` with `edit.after`, line `346` relaunches the embedded session, and lines `350-381` replay `self.journal` in place. Line `347` restores `edit.before` only if `self.relaunch()` itself fails; any error during the replay loop (`lines 355-381`, e.g., a style/layout change preventing a replayed `Scroll` from releasing a request expected by a recorded `Record::Reply`, a refused replayed record, a verdict mismatch, or `self.present()` failure) or lines `383-385` returns `Err` tagged `.lost("Nothing ran.")` (`interim/src/lib.rs:446-450`) while leaving `self.copy/app.contract` permanently overwritten with the refused `edit.after` and the live embedded engine half-replayed.
3. **`Held::styled` fallback path (`session/src/hosts.rs:822-828`):** Used by `Launched::Plain` (`"engine"` host). Line `823` calls `self.event(Sent::Record(record))`, applying the edit to `Interim` and calling `self.publish(...)` (advancing `self.journal` and `self.points`) *before* `crate::edit::commit(&edit)` writes `app.contract` to disk at line `825`. If `commit(&edit)` fails (e.g., read-only `app.contract`, edit-lease contention, or concurrent preimage change since `edit::check` at line `719`), `Held::styled` returns `Err(Code::Malformed)` with disk unchanged while the live `engine` host, `Held.journal`, and the host checkpoint permanently retain the unpersisted edit.

### Triggering sequences
1. **Failed `reopen`:** On `"engine"` (`Interim`) or non-carrier `"ios"` (`Launched::Staged`), open a route and record events plus a text read (`exact show <host> <id>`), then trigger a replay divergence (e.g., a captured manifest/input missing as in `session/src/hosts_tests.rs:301-334`, a secure-field replay refusal, or a text/request mismatch) and run `exact reopen <host> <checkpoint>`. Follow with `exact show <host>` or `exact requests <host>`: the live host has been wiped/half-replayed despite `Code::NotReproduced` and an unchanged checkpoint.
2. **Failed `set-style` commit on `"engine"`:** Launch `"engine"` (`exact open engine /`), make `app.contract` read-only (`chmod 444 app.contract`) or modify it concurrently before commit, and run `exact set-style engine <id> --property <prop> --value <val>`. The command fails at `hosts.rs:825`, yet `exact style engine <id> <prop>` and `exact checkpoint` reflect the unpersisted edit.
3. **Failed `Interim::styled` replay:** On `"engine"` with a journal containing an operation that fails to reproduce after a style edit (such as a `Record::Reply` whose request is no longer released after a layout change), send `Record::SetStyle`. It returns an error claiming `"Nothing ran."` while leaving `self.copy/app.contract` containing `edit.after` and the embedded engine partially replayed.

### Actual vs. expected
- **Actual:** Refused `reopen` and `set-style` operations destructively mutate the live host (and, in `Held::styled`, the session journal/checkpoint) before verification and disk commit succeed.
- **Expected:** `Code::NotReproduced` guarantees "A replay differed from the journal; the engine was not replaced" (`session/api/src/lib.rs:264`), `Interim` errors assert `.lost("Nothing ran.")` (`session/host/interim/src/lib.rs:449`), and `rules/RULES.md` P13 requires "Nothing is committed before the step that can refuse it."

### Verification and sibling check
Verified by reading `session/src/hosts.rs`, `session/src/hosts_tests.rs`, `session/host/interim/src/lib.rs`, `session/ios/src/lib.rs`, `session/ios/src/edit.rs`, `session/ios/src/replay.rs`, `session/web/src/lib.rs`, `session/src/state.rs`, and `cli/src/session.rs` at `9166f412`.

Sibling paths checked (all isolate or order commit properly):
- `Running::reopen` scoped path (`session/src/hosts.rs:1158-1195` -> `Ios::reopen` -> `with_candidate` at `session/ios/src/replay.rs:482-613`, `session/ios/src/edit.rs:467-553`).
- `Running::reopen` in-place path (`session/src/hosts.rs:358-456, 1196-1201` -> `Web::replay_checkpoint` at `session/web/src/lib.rs:1064-1128`).
- Hostless `State::reopen` and `State::set_style` (`session/src/state.rs:750-823, 857-940, 1008-1013`).
- `Held::styled` for `InPlace` (`Web`, `hosts.rs:767-795`) and `Staged`/`Scoped` (`Ios`, `hosts.rs:796-821` + `session/ios/src/edit.rs:562-583`).
- `Held::edit` for `SetToken` (`hosts.rs:507-534`): `contract::forma_params::edit_design_token` writes disk before invoking `self.event` and restores disk if the host refuses.

### Suggested fix and regression test
- Route non-carrier `Ios` reopen through `Ios`'s candidate isolation (`with_candidate` / `reopen_prefix`, which does not fundamentally depend on an app carrier) rather than falling back to `Record::Relaunch` in `hosts.rs:1202-1251`.
- Have `Interim` implement `StagedStyle` (or validate `reopen` / `styled` against a fresh candidate session/copy before swapping it in and before committing `app.contract`), restoring `edit.before` and rolling back on any failure in `Interim::styled`.
- In `Held::styled`'s plain fallback (`session/src/hosts.rs:822-828`), stage the edit via `crate::edit::stage(&edit)` before sending to the host, commit `staged.commit()` before calling `self.publish(...)`, and if commit fails, roll back or refuse without advancing `self.journal`/`self.points`.
- Add regression tests in `session/src/hosts_tests.rs` and `session/host/interim/src/reply_tests.rs` asserting that after a failed `Running::reopen` on a plain host, after a failed `Held::styled` commit (read-only `app.contract`), and after a failed `Interim::styled` replay, the live host's URL/texts/copy on disk and `Running`'s checkpoint/journal remain unchanged.

### Siblings checked

Checked Running::reopen scoped path (session/src/hosts.rs:1158-1195, session/ios/src/replay.rs:482-613), in-place Web reopen (session/src/hosts.rs:358-456, session/web/src/lib.rs:1064-1128), hostless State::reopen/set_style (session/src/state.rs:750-940), Held::styled InPlace/Staged paths (hosts.rs:767-821), and Held::edit (hosts.rs:507-534); all validate/stage before adopting or committing.
