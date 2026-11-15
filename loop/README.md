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
`target/`. It never parses, splits, rewrites or combines a command.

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

Other keys of a copy table are measurements the gate does not read. A table
with `check` and no `gate`, or a gate unit with neither `paths` nor `package`,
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
A unit passes when `prepare` and `check` each exit 0. The budget is 30 s for
the whole run, discovery and revision checks included; `--budget-ms` sets it
for measurement. At the budget the running command's process group is killed
before the child is reaped, the run fails with `budget-exceeded`, and
`not_started` lists what did not run. Helper commands, including discovery and
revision checks, use the same deadline. An interrupt, termination or early
error stops and reaps the recorded process group before returning failure.

The tree's identity is the Git tree of the working tree, written through a
temporary copy of the index, including untracked unignored files. Before any
unit runs, sparse checkouts and assume-unchanged or skip-worktree flags are
refused with the commands that clear them; an unmerged index is refused.
The working tree and ordinary index tree are checked after every unit. A
change fails as `tree-changed`, names the files and stops starting units;
the rest are `not_started`, and no receipt from the run is kept. A unit that
writes into the tree is fixed by committing its output or ignoring it.

A receipt is for a whole tree. Its key is the working tree id, the ordinary index tree id, the `prepare` and
`check` text, `rustc -V`, `bun --version`, and the OS and architecture. It is
written only after the unit ran here, exited 0, and the tree was unchanged.
A unit with a receipt for this tree is reported as reused and not run. Units
with the same command run once per invocation. Receipts and timings live
under `$HOME/.cache/exact3/gate` (`EXACT3_GATE_CACHE` or `--cache`), shared by
worktrees.

Revision checks and units are independent: both always run and both are
reported. The verdict carries `passed_units` (run or reused), `failures`,
`not_started`, `hourly`, the changed paths, the tree id and the check report.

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
squash message; the wrapper infers the owner from `lane/<owner>`. A lease in
Git's common directory serializes submissions; a live lock cannot be stolen.
A checked-out `main` refuses.

The queue authorizes the branch's changed paths against main's `owners.toml`
(`--owner-override REASON` records the reason and rows), merges main and the
submission with `git merge-tree --write-tree`, and commits the merged tree
once, with main as its only parent and with the
operator's Git identity. A conflict bounces with its paths; the queue resolves
nothing. The integration worktree persists under the cache,
one per repository, so its build state stays warm; each submission resets it
to main. It then always runs the gate on the merged tree, whose revision
checks cover the squash message, and lands by compare-and-swap only when the
gate passes and no privacy category is unchecked. A refusal leaves branch refs,
the caller's files and main unchanged. Qualification records live under the
cache's `qualifications/`, keyed by revision. Nothing pushes.

## Hourly

`scripts/hourly` runs in place with no budget: `cargo test --workspace
--no-fail-fast`, `cargo clippy --workspace --all-targets --keep-going -- -D
warnings`, `cargo fmt --all -- --check`, then every unit of both tiers, each
command once. It uses the gate's executor: `prepare` and `check` run as
separate commands and both must exit 0. It writes one JSON record to the cache's `hourly/<revision>.json`
and stdout: per command its units, exit code, seconds and a log tail on
failure, with the revision and tree id.

## Limits

What the gate does not yet catch, each a change it would wrongly leave unselected or unchecked:

- A tracked file under `target/`: the revision checks skip that directory.
- A file saved while a run is in flight and every selected unit is reused: the tree is not read
  again before the verdict.
- A change to an optional dependency of a unit that tests with a feature: selection reads the
  default-feature graph.
- An include written with braces, or a path joined from several literals.
- A `[unit]` table where `[[unit]]` was meant: it declares nothing and is not refused.
- The build of the gate itself, which runs before the 30 s clock starts.
- An hourly row with no `paths` or `package` (one that declares `path`, `input_sets` or
  `schedule` instead): a change does not list it under `hourly`. `scripts/hourly` still runs it.
- A home path written as a bare tilde and a slash, or a home directory with nothing after the
  user's name: the built-in pattern wants a name before the slash and a slash after the name.
- A build script whose package declares any path outside itself: the declaration is not compared
  with what the script reads.
- A file rewritten to the same size with its modification time set back: the tree id is taken
  through a copy of the index, which trusts the file's stat.
- A unit that exits nonzero and also writes a tracked file: the run fails, and the verdict names
  only the written file.

A package with a build script whose inputs are not declared is selected by every path (`cli`,
`diag`, `scene` and `plan` today), so every change runs their units.
