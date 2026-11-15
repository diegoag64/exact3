# Repository loop

The `exact-loop` library is the gate, the revision checks, the merge queue and
the hourly lane (LLP 1172.025 B1 to B5). `scripts/gate`, `scripts/queue` and
`scripts/hourly` build it through Cargo and run one operation. Build diagnostics
go to stderr; stdout is one JSON verdict. No app links this crate.

```sh
scripts/gate                       # what this change selects, within 30 s
scripts/gate --all --budget-ms 3600000
scripts/gate check --range main..HEAD --summary
scripts/queue submit lane/loop --message-file target/submission-message.txt
scripts/hourly
cargo test -p exact-loop --no-fail-fast
```

## Units

A unit is a shell command. The gate runs it with `sh -c` from the repository
root, in the working tree, with the caller's environment and the ordinary
`target/`. It runs the declared command unchanged. Plain Cargo tests have the separate
build step described below.

Units are declared in two places with one schema: `[[unit]]` rows of
`loop/tables/units.toml`, and any table with a `check` key in `copied/*.toml`.
The gate reads these keys:

- `check`: the command.
- `gate`: required. `true` blocks; `false` runs hourly.
- `paths`: path prefixes whose change selects the unit; `"."` is every path.
- `package`: a local Cargo package whose directory selects the unit. A path
  belongs to the package whose directory contains it most closely.
- `block_on_dependency_change`: also select the unit when a package in its
  package's dependency closure changes.
- `prepare`: a command run before `check`; its time is the unit's.
- `reason`: prose.
- `requires`: hourly-only prerequisite commands, each run unchanged with `sh -c`
  in the tree and the caller's environment. Exit 0 means present; every other
  exit reports the command and its output as an absent requirement. Use
  `command -v lake` for a program, `test -f path` for a file, and test the same
  environment variable or path that `check` resolves.
- `unavailable_exit`: an hourly-only nonzero shell exit code (1 to 255). A
  prepare or check returning that code is skipped, with its output as the reason;
  other nonzero exits fail. A timeout always fails. Blocking units refuse both
  keys; their prerequisites must be available everywhere.

Other keys of a copy table are measurements the gate does not read. A table
with `check` and no `gate`, or any unit with neither `paths` nor `package`,
is refused by file and table. `units.toml` refuses unknown keys. A workspace
package that no unit names gets `cargo test -p <name>`, blocking, selected by
its directory. The record is the tier: no table overrides another's `gate`. A
suite too slow to block is declared `gate = false`, and its blocking subset is
declared as its own unit.

The paths of every unit naming a package are that package's declared inputs:
they select all of its units. A package with a build script must declare them
(its outside inputs, or `"."`). A Rust file whose `#[path]`, `include!`,
`include_str!` or `include_bytes!` reaches outside its package must have the
target declared the same way, including includes written across lines. Both are revision-check findings
(`undeclared-input`).

The loop's blocking row runs its correctness suite, omitting only the signal
subprocess cleanup test; the full suite remains hourly. The Apple session's full
library blocks because its whole-suite median fits. Forma's limit and scale
sweeps and the runner's full corpus boots and minimal-schedule replay remain
hourly: their whole-suite medians exceed eight seconds. The blocking subsets
retain design admission, edit/undo, import/export and kernel parity, and runner
isolation, timer retirement, refusal and asynchronous lifetime conformance.

## Selection

Changed files are the working tree against `--base` (default `main`): edits,
deletions and untracked unignored files. A unit is selected when a changed
path is under one of its paths or in its package, or when the copy file that
declares it changed. Every gate unit is selected by `--all`, by a change to a
workspace control file (the root `Cargo.toml`, `Cargo.lock`,
`rust-toolchain.toml`, `.cargo/`, `package.json`, `bun.lock`, `loop/tables/`),
and by a changed path that no unit covers and that is not prose. Prose is a
`*.md` file or a path under an `owners.toml` row with `prose = true`. Units
that declare `paths = ["."]` cover nothing for this rule.

Selected `gate = false` units, and units of packages that depend on a changed
package without `block_on_dependency_change`, are listed in the verdict's
`hourly` and not run.

## Execution and receipts

Selected units run one at a time, cheapest first by last measured duration.
A unit passes when `prepare` and `check` each exit 0. The test budget is 30 s
of prepare and check commands; `--budget-ms` sets it for measurement. Discovery,
Cargo metadata, revision checks and tree verification are gate overhead, reported
in `overhead_seconds` and bounded separately by 30 s. The discovery figure includes
Cargo metadata; its separate figure identifies that share. Before any build or check,
`prepare` runs once and charges the test budget. A preparation reaching the test
allowance fails its unit immediately; no build or check starts afterward.
Before a plain `cargo test …`
check, the gate runs its Cargo arguments with `--no-run` appended, omitting `--` and the test harness arguments.
For example, `cargo test -p exact-loop -- --nocapture` builds with
`cargo test -p exact-loop --no-run`, then tests with the original command.
Cargo exposes building without testing through this flag; invoking artifacts
directly would change the declared test command and omit doctests. This is the
only derived command. Derivation accepts only `cargo test` followed by letters,
digits, spaces, tabs and `_ - . / : = , +`; quoting, substitutions, redirections,
shell operators, newlines and other commands refuse derivation and run unchanged
inside the test budget. Commands with `--doc`, `--no-run`, `--help`, `-h` or
`--list` also run unchanged, since adding `--no-run` is inappropriate. A failed
build reports its command and output and does not start its test. Builds share a total 20-minute bound (`--build-budget-ms`),
and charge only the build budget. A build timeout fails the run; it
never changes a tier. At the budget the running command's process group is killed
before the child is reaped, the run fails with `budget-exceeded`, and
`not_started` lists what did not run. An exhausted shared build budget fails
the unit that needs it; later units are listed and final tree verification still
runs. Helper commands, including discovery and revision checks, use the overhead deadline. Every verification tree read has
a separate 30 s bound, so a verified earlier pass still earns its receipt.
An interrupt, termination or executor error stops scheduling. The active unit's
failure retains the error, including its `interrupted` prefix, and `not_started`
lists the remaining units with that reason. Gate and hourly share executor-result
handling: only `budget-exceeded` errors become timed-out command outputs. The
recorded process group is stopped and reaped before the executor returns.

The tree's identity is the Git tree of the working tree, written through a
temporary empty index, including untracked unignored files and force-adding
tracked names even when ignored. No stat information is copied. Before any
unit runs, sparse checkouts and assume-unchanged or skip-worktree flags are
refused with the commands that clear them; an unmerged index is refused.
The working tree and ordinary index tree are checked after every unit. A
change fails as `tree-changed`, names the files and stops starting units;
the rest are `not_started`. Receipts earned before that unit remain valid
for their original tree. The tree is read again before the verdict, including
runs that reuse every unit or select none. A unit that
writes into the tree is fixed by committing its output or ignoring it.

A receipt keys the sorted paths, worktree and index blob ids and modes (or
absent markers) of the unit's declared
inputs, its package and blocking dependency closure, its copy source, and every
workspace control file and undeclared non-prose input, together with `prepare`,
`check`, `rustc -V`, `bun --version`, OS name and version, architecture and, on
macOS, both lines of `xcodebuild -version` or `absent`; `"."` includes the whole tree.
OS version comes from `sw_vers -productVersion` on macOS and `uname -r` elsewhere.
It is written immediately after a complete clean pass with the working tree and
index unchanged, and reused across worktrees when those inputs are identical.
A receipts directory copied between machines is reused only when the input bytes
and every listed tool match.
Hourly always executes commands without receipts, so it can catch undeclared reads.
Run the gate where you built, then submit: the queue reuses what passed;
receipts and timings live under `$HOME/.cache/exact3/gate`
(`EXACT3_GATE_CACHE` or `--cache`).

Revision checks and units are independent: both always run and both are
reported. The verdict carries `passed_units` (run or reused), `failures`,
`not_started`, `hourly`, `skipped`, the changed paths, the tree id and the check report.
`unit_times` reports actual build and test seconds for executed units, including
failures. `cost` totals build seconds, test seconds (prepare and check only),
commands run and unit rows reused; reused receipts cost no command time.
`wall_ms` includes commands and overhead; a pass's legacy `wall_ms` is its original duration.

## Revision checks

`checks::check(&CheckOptions) -> Result<CheckReport, String>` checks every text
file, independent of the selected units. It reports file, line, category, fix
and reproducer, plus counts by category and top-level directory. It never
includes matched text. `--summary` omits individual locations.

The source cap is 1,500 lines. Source extensions and executable script shebangs
are recognized. The privacy built-ins detect token-initial, case-sensitive
filesystem home paths, email outside URL authorities and reserved example
domains, issue references and dated personal or decision attributions.
Internal hosts are built in: names ending in `.internal`, `.corp`, `.lan`,
`.local` or `.ts.net`, and RFC 1918 private addresses. Localhost and loopback
addresses pass. People, frameworks and private design citations come from the
external deny-list. In a final commit trailer block, only the name and address
of a valid `Co-Authored-By: <name> <address>` identity are exempt; the rest of
that line and every other trailer are scanned.
`loop/tables/privacy-exemptions.toml` declares intended fixture shapes by file
or directory, category, optional line regex and reason. Each row reports its
exempted line count; a row matching no finding fails as `unused-exemption` at
its own header line.

The external deny-list uses category, tab, Rust regex, one rule per line,
matched case-insensitively, with hash-prefixed comments. `EXACT3_PRIVACY_DENY`,
`--deny`, or `$HOME/.config/exact3/privacy-deny.txt` selects it. A missing list
reports its categories as unchecked; the queue refuses them. Regex errors never
echo private expressions. File scans are cached by content, checker
implementation, deny-list bytes and exemption table.

Only legal notices anchored after an optional comment marker are exempt, and
only from person and email categories, under `vendor/` or in files named
`LICENSE*`, `NOTICE*`, `COPYING*` or `AUTHORS*`. Known binary extensions are
counted by directory as unchecked; an unknown file containing NUL is a finding.

`loop/tables/revision.toml` declares P15 generators by name, argv and outputs;
each runs in a private snapshot and its output is compared with HEAD. The list
is empty. Ownership coverage is checked for every file when `owners.toml` is
present.

## Queue

`queue::submit(&SubmitOptions) -> QueueVerdict` takes a branch, an owner and a
squash message; the wrapper infers the owner from `lane/<owner>`. A 22-minute lease in
Git's common directory covers the build and test bounds and serializes submissions; a live lock cannot be stolen.
A checked-out `main` refuses.

The queue authorizes the branch's changes against main's `owners.toml`.
Its `[[shared]]` list declares each shared file, array and identifying key.
A piece, owner or copy row uses its path; a unit uses its package's directory,
or its first declared path. Package names resolve from tracked manifests read
with `git show`: old rows use the merge base and new rows use the submitted
commit. Missing or ambiguous packages refuse authorization by row, including
when an override is supplied. The caller's manifests cannot authorize a row.
Each changed or removed row is authorized against
the longest owning prefix, and `authorized_rows` names that owner row.
Surviving rows keep their order. Changes outside rows, unknown schema keys and
reordering require the file's owner. A whitespace separator changed beside an
added, removed or edited row belongs to that row; a standalone whitespace change
requires its existing row's owner. A piece's ceiling and its explaining
comment belong to its row. Copy records admit measurement keys and nested
verification rows. `--owner-override REASON` records exceptions and their rows, including paths
without an owner when the submission adds their first ownership declaration.
The queue merges main and the
submission with `git merge-tree --write-tree`, and commits the merged tree
once, with main as its only parent and with the
operator's Git identity. A conflict bounces with its paths; the queue resolves
nothing. The integration worktree persists under the cache,
one per repository, so its build state stays warm; each submission resets it
to main. It then always runs the gate on the merged tree, whose revision
checks cover the squash message, and lands by compare-and-swap only when the
gate passes and no privacy category is unchecked. A refusal leaves branch refs,
the caller's files and main unchanged. Qualification records live under the
cache's `qualifications/`, keyed by revision. A gate whose failures are exclusively
`budget-exceeded` runs its selected set again on that same integrated tree with
no test budget. Completed receipts are reused. Any other failure refuses without
a retry. A passing retry can land; `budget_misses` records its running unit and
the greater of the observed overrun and the completed set's excess milliseconds.
Each miss retains its display location and a stable identity: its package and
command text. Row insertion or reordering preserves that identity. Older records
without an identity cannot establish a repeat. A unit with an earlier matching
identity in main's qualification history also produces a
`repeated-budget-miss` finding on stdout and in the record. Refusal reasons start
with their kind: `budget-exceeded`, `unit-failed`, `check-failed`, `ownership` or
`merge-conflict`; cancellation retains `interrupted`.
Their `cost`, also on queue stdout,
records build seconds, test seconds, commands run and unit rows reused.
The qualification record is written once, before main moves, with `wall_ms`
measured up to that write. A landing prints wall time through the ref update
and units run and reused to stderr. Nothing pushes.

## Hourly

`scripts/hourly` runs in place with no budget: `cargo test --workspace
--no-fail-fast`, `cargo clippy --workspace --all-targets --keep-going -- -D
warnings`, `cargo fmt --all -- --check`, then every unit of both tiers, each
command once. It uses the same process-group executor as the gate: `prepare` and
`check` run separately, unchanged, and both must exit 0 to pass. It writes one JSON record to the cache's `hourly/<revision>.json`
and stdout: per command its units, status (`passed`, `failed` or `skipped`),
exit code, seconds and a log tail on failure or skip, with the revision and tree id.
An interruption stops scheduling immediately, marks the active command and record
`interrupted`, and lists every unstarted command in `not_started`; those command
rows also carry status `not_started`. The record is written before returning.
A normal record has status `complete`.
`passed_count`, `failed_count` and `skipped_count` count commands, with shared
commands counted once when their requirements and unavailable exit codes match. An absent requirement is
named in the log tail; that command does not run, pass or earn a receipt. Skips
also appear in `gate --all`, alongside the hourly commands that could run here.
A record with skips or an interruption is incomplete and has `passed = false`.
Strict web conformance requires reference `app.plan` targets under its default
wasm root; the copy row retains that debt. The Ibex suite probes the default
Keychain on macOS with prompts disabled: it must be unlocked and support a
fresh temporary write, read and deletion. Other platforms need no Keychain.

## Limits

The pieces check counts Rust lines containing code, excluding blank lines and
line or block comments, with trailing comments still counting as code. Its line
scanner does not open a block comment after a double quote on the same line,
so quoted glob patterns cannot hide subsequent code. It still treats `//` inside
strings as a comment: a comment-shaped line inside a multiline string is
undercounted. Fixtures pin both cases. Other source
languages retain their line count. Ceilings retain their proportional headroom when remeasured from physical
source lines; the corrected quote handling restores previously uncounted code.

- Optional-feature dependencies: selection reads Cargo's default-feature graph.
  Covering these requires resolving the feature set declared by each command
  and testing selection with an optional dependency fixture.
- Brace and concatenated include forms: input discovery reads literal includes
  with parentheses. Covering the other forms requires parsing their delimiters
  and constant string expressions, with negative input fixtures.
- Build-script input comparison: an outside input declaration is required, but
  is not compared with what the script reads. Closing this requires recording
  the script's reads and comparing them with its declared inputs.
- The wrapper builds the gate before the gate's clock starts; its build remains
  outside the reported unit cost.

A package with a build script whose inputs are not declared is selected by every path (`cli`,
`diag`, `scene` and `plan` today), so every change runs their units.
