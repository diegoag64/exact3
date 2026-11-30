# Receipt and selection Cargo package detection ignores unit.prepare, build_prepare, and tool_build

**Status:** Closed
**Systems:** loop (exact-loop, scripts/gate, scripts/queue)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Extended `Units::command_packages` to extract Cargo `-p`/`--package` arguments from Cargo subcommands in `prepare`, `build_prepare`, and `tool_build` alongside `check`, bumped `GATE_VERSION` to `unit-inputs-v13`, and guarded package extraction in `compatibility_digest`.
**Severity:** P2
**Related:** LLP 1184 (Back doors)

Verification: verified by running.

At `9166f412`, `Units::command_packages` (`loop/src/receipt.rs:350-356`) collects Cargo package names only from `unit.package`, `--package`/`-p` flags in `unit.check`, and Cargo package owners of `unit.paths`. It completely ignores `unit.prepare`, `unit.build_prepare`, and `unit.tool_build`.

For blocking unit `loop/tables/units/navigation-forms.toml` (`gate = true`, `prepare = "cargo build -p exact-cli --bin exact"`, `paths = ["apps/navigation-forms"]`, no `package` field, no `-p` in `check`), `apps/navigation-forms` is not inside any Cargo package, so `command_packages` returns an empty `BTreeSet`.
- In `Inputs::reading` (`loop/src/receipt.rs:298-303`) -> `lock::project` (`loop/src/lock.rs:54-72`), an empty package set yields `Some("[]")` for every valid `Cargo.lock`.
- In `Units::reads` (`loop/src/receipt.rs:382-435`), an empty package set produces empty `membership`, `closure`, `keys`, and `dependencies` for root `Cargo.toml`.

This causes three failures:
1. `Inputs::changed_readers` (`loop/src/receipt.rs:315-334`) reports `false` for `navigation-forms` on `Cargo.lock` and `[workspace.dependencies]` edits, and `Units::select` (`loop/src/units.rs:593-615`) neither widens nor selects `navigation-forms` during `scripts/gate` or `scripts/queue`.
2. Even under `scripts/gate --all`, the receipt key (`Inputs::key`) is unchanged across `Cargo.lock` and `[workspace.dependencies]` edits, so a stale passing receipt is reused even though `prepare` builds `exact-cli` against new dependency versions.
3. `scripts/gate --remeasure exact-cli` (`loop/src/gate.rs:631`) checks `units.command_packages(unit).contains("exact-cli")`, so it skips `navigation-forms` and reuses its stale receipt.

### Trigger
Change a dependency version of `exact-cli` in root `Cargo.lock` (and/or a `[workspace.dependencies]` entry in root `Cargo.toml`) and run `scripts/gate`, `scripts/gate --all`, `scripts/queue submit`, or `scripts/gate --all --remeasure exact-cli`.

### Actual vs. Expected
- **Actual:** `navigation-forms` (and other units whose Cargo packages appear only in `prepare`/`build_prepare`/`tool_build`) is omitted from `Cargo.lock`/`Cargo.toml` selection, reuses stale passing receipts even under `--all`, and is skipped by `--remeasure <pkg>`.
- **Expected:** Per `loop/src/receipt.rs:12-13, 364-365`, `loop/src/gate.rs:1022-1027` (which includes `unit.prepare` in the receipt command identity), and `loop/src/tests/lock.rs:39-58`, receipt projections, selection, and `--remeasure` must cover every workspace Cargo package compiled or tested by the unit, including those in `prepare`, `build_prepare`, and `tool_build`.

### Verification and Siblings
**Verified by running** the built `target/debug/exact-loop` binary against a temporary workspace repository mirroring `navigation-forms.toml` (`nav.toml`: `gate = true`, `prepare = "cargo build -p cli-pkg"`, `check = "true"`, `paths = ["apps/my-app"]`, where `cli-pkg` inherits `dep-pkg` from `[workspace.dependencies]`):
1. Initial `exact-loop gate --all`: ran and cached receipts for `nav`, `default:cli-pkg`, `default:dep-pkg`, `default:spare` (`reused = false`).
2. After bumping `dep-pkg` from `0.1.0` to `0.1.1` in `dep-pkg/Cargo.toml`, root `[workspace.dependencies]`, and `Cargo.lock`:
   - `exact-loop gate`: `widened = None`, ran `default:cli-pkg` and `default:dep-pkg`, and **skipped `nav`**.
   - `exact-loop gate --all`: **`nav` reused its stale receipt (`reused = true`)**.
   - `exact-loop gate --all --remeasure cli-pkg`: `default:cli-pkg` remeasured (`reused = false`), while **`nav` still reused its stale receipt (`reused = true`)**.

**Siblings checked:** Audited every unit in `loop/tables/units/*.toml` and `copied/*.toml` at `9166f412` against `cargo metadata`. Eleven additional hourly units omit workspace packages compiled in `prepare` or `tool_build` from `command_packages`:
- `copied/web.toml#copy[13]` (empty `command_packages`, omits `exact-web-js` from `prepare`)
- `loop/tables/units/session.toml` (omits `exact-cli` from `prepare`)
- `loop/tables/units/canvas.toml` (omits `exact-cli` and `exact-studio-server` from `prepare`/`tool_build`)
- `loop/tables/units/apple-tool-vectors-ignored.toml` (omits `exact-cli` from `prepare`)
- `loop/tables/units/apple-tool-ratchets-ignored.toml` (omits `exact-apple-development` from `prepare`)
- `loop/tables/units/target-release-examples-input-check.toml` (omits `exact-apple-development`, `exact-apple-session` from `prepare`)
- `loop/tables/units/apple-tool-alerts-ignored.toml`, `session-ios-build-why.toml`, `session-ios-cli-tabs.toml`, `session-ios-prebuilt-ignored.toml`, `session-verify-ignored.toml` (each omits `exact-cli` from `tool_build`).
(Note: `single-source-trial.toml` compiles `single-source-trial` in a standalone workspace outside root `Cargo.lock`, so it is unaffected by root `Cargo.lock` projection.)

### Suggested Fix and Regression Test
- Extend `Units::command_packages` (`loop/src/receipt.rs:350-356`) to inspect `unit.prepare`, `unit.build_prepare`, and `unit.tool_build` alongside `unit.check`, parsing Cargo `-p`/`--package` arguments only from Cargo subcommands (or filtering to `self.packages.contains_key(...)` so non-Cargo flags like `mkdir -p` are never treated as package names).
- Bump `GATE_VERSION` and add `command_packages` to `compatibility_digest` in `loop/src/tests/key_compatibility.rs` so future changes to package extraction cannot silently preserve stale receipts.
- Add a regression test in `loop/src/tests/lock.rs` with a blocking unit whose `prepare` runs `cargo build -p <pkg>` and whose `paths` are outside any Cargo package, asserting that bumping a dependency of `<pkg>` selects the unit, invalidates its receipt under `--all`, and invalidates it under `--remeasure <pkg>`.

### Siblings checked

Audited all units in loop/tables/units/*.toml and copied/*.toml at 9166f412 against cargo metadata; found 12 affected units total (navigation-forms.toml plus 11 hourly units including copied/web.toml#copy[13], apple-tool-alerts-ignored.toml, session-ios-build-why.toml, session-ios-cli-tabs.toml, session-ios-prebuilt-ignored.toml, session-verify-ignored.toml). Confirmed single-source-trial.toml is a standalone workspace not in root Cargo.lock. Checked loop/src/tests/key_compatibility.rs (command_packages is not currently in compatibility_digest).
