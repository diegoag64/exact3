# Hostless SetStyle, SetToken, and BoardOp::Edit defeat State::restored's external-change guard, causing silent data loss on Op::Reopen

**Status:** Closed
**Systems:** hostless session state / source and design editing / checkpoint reopen
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Checked saved design files before SetToken and BoardOp::Edit, refreshed authored sources after BoardOp::Edit, and marked externally modified sources so Op::Reopen refuses instead of overwriting external edits.
**Severity:** P1
**Related:** LLP 1184 (Back doors)

Verification: verified by reading.

At `9166f412`, `State::restored` (`session/src/state.rs:763-823`) protects external user edits on disk before rolling back `app.contract` or `app.forma` by checking `std::fs::read(&path).ok().as_ref() != Some(&written)` (`session/src/state.rs:797-800`) against the `(opened, written)` snapshot stored in `self.source` and `self.kept`. Three hostless edit paths overwrite `written` with post-external-edit file contents while retaining the pre-external-edit `opened` bytes, disarming that guard so a subsequent `Op::Reopen` silently erases the user's external edits:

1. **`State::set_style` (`session/src/state.rs:857-940`):** Checks `self.check_saved_design()` for `app.forma` (`state.rs:876-878`), but performs no external-change check on `self.source` (`app.contract`). On a second `Op::SetStyle` after an external edit to `app.contract` (`V0 -> V1 -> V1_user`), `edit::check` edits `V1_user -> V2_user` and lines `932-936` store `self.source = Some((V0, V2_user))`. A subsequent `Op::Reopen` to any checkpoint (including the initial, prior, or current checkpoint) sees `fs::read("app.contract") == Some(&V2_user)`, passes `state.rs:797`, writes `self.source_at(&V0, cursor)` over `app.contract` (`state.rs:801-812`), and succeeds in `State::rebuild` whenever the external edit did not alter recorded turn verdicts/requests/URL (e.g., text, comments, styling, or unrelated components).
2. **`State::handle` for `Op::Sync(Question::SetToken { .. })` (`session/src/state.rs:310-358`, `452-459`):** Never calls `self.check_saved_design()` before invoking `self.engine.sync(Question::SetToken { .. })` (`engine/interim/src/build.rs:153-171` -> `contract::forma_params::edit_design_token` at `contract/cli/src/forma_params.rs:16-63`). After an external edit to `app.forma` (`F0 -> F1 -> F1_user`), a second `SetToken` writes `F2_user` and lines `454-457` set `self.kept = Some((F0, F2_user))`. A subsequent `Op::Reopen` passes `state.rs:797`, overwrites `app.forma` with `F0`, and replays only the session's token edits, permanently erasing the external edits (and disarming `check_saved_design()` for subsequent `Op::SetStyle` calls).
3. **`State::studio` for `BoardOp::Edit` (`session/src/board.rs:11-36`):** Likewise never calls `self.check_saved_design()` before `Board::edit` (`studio/src/lib.rs:215-259` -> `edit_design_token`), stores `self.kept = Some((F0, F2_user))` at `board.rs:32` (producing the same clobber on `Op::Reopen` and disarming `check_saved_design()`), and omits refreshing `self.authored` (unlike `state.rs:458`), leaving `Sources::revision()` (`session/src/authored.rs:176`) stale against disk for subsequent hostless selection reads (`session/src/selection.rs:218, 272`; `session/src/cli/selection.rs:141`). Cross-combinations between `SetToken` and `BoardOp::Edit` share `self.kept` and fail identically.

### Triggering sequence
- **Path A (`app.contract`):** Through the CLI on a hostless session (`exact open /`):
  1. `exact set-style x --property opacity --value 0.8` (`V0 -> V1`, `self.source = Some((V0, V1))`).
  2. Externally edit `app.contract` on disk (e.g., change text `"A"` to `"B"` or add a comment: `V1 -> V1_user`).
  3. `exact set-style x --property opacity --value 0.7` (`V1_user -> V2_user`, `self.source = Some((V0, V2_user))`).
  4. `exact reopen <checkpoint>` (any checkpoint on the journal).
- **Path B (`app.forma`):** Through the CLI on a hostless session (`exact open /`):
  1. `exact set-token note.ink --value "#222222"` or `exact studio edit note.ink --value "#222222"` (`F0 -> F1`).
  2. Externally edit `app.forma` on disk (e.g., edit another token or add a comment: `F1 -> F1_user`).
  3. Run another `exact set-token` or `exact studio edit` (`F1_user -> F2_user`, `self.kept = Some((F0, F2_user))`).
  4. `exact reopen <checkpoint>`.

### Actual vs. expected
- **Actual:** `Op::Reopen` succeeds (`Ok(Answer::Url(_))`) and overwrites `app.contract` or `app.forma` from the pre-external-edit `opened` snapshot plus session edits only, permanently deleting the user's external edits.
- **Expected:** External modifications to `app.contract` or `app.forma` must never be silently overwritten by `Op::Reopen` (`session/src/state.rs:797-800`, `session/src/state.rs:843-853`, and existing guards tested in `session/src/state_tests.rs:355-364` and `session/src/state_tests.rs:519-565`).

### Verification and sibling check
Verified by reading `session/src/state.rs`, `session/src/board.rs`, `session/src/state_tests.rs`, `session/src/authored.rs`, `session/src/selection.rs`, `session/src/cli/selection.rs`, `engine/interim/src/build.rs`, `contract/cli/src/forma_params.rs`, and `studio/src/lib.rs` at `9166f412`.

Sibling edit/reopen paths checked:
- Hosted `InPlace` (`Web`, `session/src/hosts.rs:359-376, 552, 729`; `session/web/src/lib.rs:1001-1024, 1056`): verifies `exact_session_host::revision(dir)` and `Sources::check_files` before editing and refuses reopening across saved edits.
- Hosted `Staged`/`Scoped` (`Ios`, `session/src/hosts.rs:796-821`; `session/ios/src/edit.rs:70-78`) and `Plain` (`Interim`): `Running::reopen` does not rewrite app source/design files on disk, and `Ios` validates `source_digest` against its private source.

### Suggested fix and regression test
- Call `self.check_saved_design()` before executing `Question::SetToken` (`session/src/state.rs:313-338`) and `BoardOp::Edit` (`session/src/board.rs:11-27`), refusing with `Code::EditRefused` (or `Board` edit refusal) when `app.forma` changed outside the session since the last session edit, and refresh `self.authored` after an accepted `BoardOp::Edit` in `session/src/board.rs:28-35`.
- For `State::set_style` (`session/src/state.rs:932-936`), note that `session/src/state_tests.rs:444-463` (`a_second_hostless_edit_uses_the_externally_saved_preimage`) intentionally allows a second `SetStyle` to edit an externally saved `app.contract`. To preserve that behavior without data loss on reopen, record in `self.source` (e.g., an explicit `ExternallyChanged` state) whenever `self.source` was already `Some((_, prior_written))` and `edit.before.as_bytes() != prior_written.as_slice()`, and have `State::restored` refuse with `Code::NotReproduced` (`"changed outside the session since its last edit"`) rather than rolling back to `V0` (or alternatively refuse the second `SetStyle` with an external-change guard matching `check_saved_design` and update `state_tests.rs:444`).
- Add regression tests in `session/src/state_tests.rs` exercising `SetStyle -> external edit -> SetStyle -> Reopen`, `SetToken -> external edit -> SetToken -> Reopen`, and `BoardOp::Edit -> external edit -> BoardOp::Edit -> Reopen` (asserting `Code::NotReproduced` or edit refusal and asserting the external bytes on disk remain intact).

### Siblings checked

Checked hosted Web (Launched::InPlace in session/src/hosts.rs and session/web/src/lib.rs), hosted iOS (Launched::Staged/Scoped in session/src/hosts.rs and session/ios/src/edit.rs), and embedded Interim (session/host/interim/src/lib.rs); none overwrite user files on disk during reopen, and Web validates revision/files before editing.
