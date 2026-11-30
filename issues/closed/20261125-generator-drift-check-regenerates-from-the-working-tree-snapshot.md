# Generator drift check regenerates from the working-tree snapshot but compares against HEAD:{path}

**Status:** Closed
**Systems:** loop (exact-loop, scripts/gate, scripts/gate check)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Exposed `Input::oid` on working-tree snapshot entries, compared regenerated outputs in `checks::generators` against `inputs` instead of `HEAD:{path}`, and updated `loop/README.md` to match.
**Severity:** P2
**Related:** LLP 1184 (Back doors)

Verification: verified by running.

At `9166f412`, `generators()` (`loop/src/checks.rs:650-705`) reads `loop/tables/revision.toml` from the working-tree snapshot `inputs` (line 656), materializes `inputs` into a temporary directory via `inputs::sync_snapshot(inputs, view.path())` (line 663), executes each `[[generator]]` command against those working-tree files (line 666), hashes each regenerated output (lines 683-698), and then compares that hash against `git rev-parse HEAD:{path}` (lines 681-682, 699) instead of the working-tree blob hash stored in `inputs` (`loop/src/tree.rs:11`).

**Trigger:** Declare any `[[generator]]` entry in `loop/tables/revision.toml` (currently `generator = []` at `loop/tables/revision.toml:2`) and run `scripts/gate` (`loop/src/gate.rs:482` -> `loop/src/checks.rs:231`) or `scripts/gate check` (`loop/src/checks.rs:278-289`) on uncommitted working-tree changes:
1. Hand-edit a declared generated output file without changing its source table or committing.
2. Edit a source table and regenerate its matching output file in the working tree without committing.
3. Add a new generator output file in the working tree that does not yet exist in `HEAD`.

**Actual vs. expected:**
- Actual: (1) Hand-edited drift silently passes because the generator overwrites `view/{path}` from the untouched input table and matches `HEAD:{path}`; (2) legitimate updated table + regenerated output fails with false `generator-drift` because regenerated new bytes differ from stale `HEAD:{path}`; (3) a new uncommitted output fails `git rev-parse HEAD:{path}`, aborting `scripts/gate check` with an operation error and `scripts/gate` with `revision:discovery`.
- Expected: `rules/RULES.md` P15 ("the gate regenerates each table's output and fails on a difference") and `loop/src/checks.rs:278` ("Checks the working tree and the commit messages of `range`"). Every other check in `loop/src/checks.rs` evaluates the working-tree snapshot `inputs`. Comparing the output regenerated from `inputs` against the blob `oid` of `inputs.get(&path)` validates the working tree coherently (and matches `HEAD` identically on clean committed trees such as merge-queue integration). Note that `loop/README.md:431-432` currently states "compared with HEAD" and should be updated to match the snapshot comparison.

**Verification and siblings:** Verified by running the compiled `exact-loop gate check --root <tmp>` binary on a temporary git repository declaring `[[generator]]` (`cp table.txt generated.txt`):
- Clean committed tree: exit 0, `passed: true`, `generators_checked: 1`.
- Uncommitted manual edit to `generated.txt`: exit 0, `passed: true`, `by_category: {}` (drift undetected).
- Uncommitted update of both `table.txt` and `generated.txt` to `v2`: exit 1, `passed: false`, `by_category: {"generator-drift": 1}` (false positive).
- Uncommitted new output `generated2.txt`: exit 1, `passed: false`, fatal error `git rev-parse HEAD:generated2.txt: fatal: path 'generated2.txt' exists on disk, but not in 'HEAD'`.

Sibling revision checks inspected: `check_inputs`, `pieces::transition`, `report.declare`, `timings::refusals`, `apple_trace::refusals` (`loop/src/checks.rs:176-226`), `declared::undeclared` (`loop/src/checks/declared.rs:11-69`), and `format::refusals` (`loop/src/checks/format.rs:15-55`) all inspect the working-tree snapshot (`inputs` / `change.1`). `remember_qualification` (`loop/src/gate.rs:260`) reads `HEAD^{tree}` intentionally to skip caching dirty working trees. `loop/src/checks.rs:682` is the only check mixing working-tree inputs with `HEAD:{path}`.

**Fix and regression test:** Expose `Input::oid(&self) -> &str` in `loop/src/tree.rs` and compare `generated_hash.as_deref().map(str::trim)` against `inputs.get(&path).filter(|i| i.link.is_none()).map(|i| i.oid())` (reporting `generator-drift` when absent or different), updating `loop/README.md:432`. Add unit tests in `loop/src/checks/tests.rs` covering all three uncommitted cases (drifted output fails, updated input + matching regenerated output passes, newly added uncommitted output passes).

### Siblings checked

loop/src/checks.rs:176-226 (check_inputs, pieces::transition, report.declare, timings::refusals, apple_trace::refusals), loop/src/checks/format.rs:15-55 (format::refusals), loop/src/checks/declared.rs:11-69 (undeclared), loop/src/gate.rs:252-276 (remember_qualification)
