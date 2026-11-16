# Paired authoring tasks for reads after writes

Contract now retains snapshot reads and refuses reads after assignments,
including derive and call paths (LLP 1172.013 Q9). E runs the language
compiler directly. S is a retained historical arm through the compiler's
explicit snapshot test entry; it is no longer the language. Descriptions
of warning promotion below describe the retained reading. Current diagnostic
coverage and the population before repairs are in `diagnostic-coverage.json`
and `diagnostic-population.json`. `snapshot-preservation.json` retains the
original programs for the runner observation and transcript comparison.


The second half of LLP 1172.013 §6 Q9's experiment: the same twelve features
written by agents under each rule for a read after a write inside one action,
scored by defects and repairs. Its design and its pilot are LLP 1177.015. It
changes no compiler, runner or semantics code.

- **Arm S** is the language as it is: every read in an action sees the state
  from before the action, and the compiler's `analyze-read-after-assign`
  warning is shown as the compiler prints it.
- **Arm D** is the draft rule: a read after a write sees the write, and
  `old(e)` reads the state from before the action. A D program runs on the
  existing compiler and runner through `src/draft.rs`, a line- and
  column-preserving source rewrite; the warning is dropped from what the
  author sees. A program the rewrite cannot express is "arm cannot run
  this" (`draft::CANNOT`), counted and never scored.

- **Arm E** keeps the same reads as S, but the harness refuses a build with
  `analyze-read-after-assign`. It changes that diagnostic's severity to
  `error`, preserves its message and excerpt, and appends the fix below.
  It removes the refused build's plan and never runs it. Other diagnostics
  and silent reads retain the compiler's behaviour.

`e-diagnostic.txt` is a complete author-visible refusal captured from the
harness on the counter reference with its old-value binding removed. The
exact appended sentence is:

> Fix: bind the value with `let` before the assignment and use the binding: for the new value, `let next = count + 1; count = next; label = "n=" + next`; for the old value, `let was = count; count = count + 1; label = "n=" + was`.

`diagnostic-coverage.json` records the population reading. The compiler warns
at 55 of 59 direct flagged sites. Its silent shapes are derives (including
child derives and derives read by a callee), the phase chain across a call,
unchanged record fields and exclusive literal arms. Simple cross-call reads
and conditions in callees do warn; promotion refuses those fixtures.

## Running

From the repository root, once:

```sh
cargo build --release -p contract --bin contract
cargo build --release --manifest-path trials/draft-tasks/Cargo.toml
```

One trial (arm `S`, `D` or `E`, a task by number or id, a seed naming the repeat):

```sh
DRAFT_TASKS_AUTHOR='<agent command>' DRAFT_TASKS_AUTHOR_LABEL=agent-1 \
  trials/draft-tasks/target/release/draft-tasks trial S 01 1 >> trials.jsonl
```

`DRAFT_TASKS_AUTHOR` is a shell command that reads a prompt on standard input
and writes the program on standard output; the harness knows nothing else
about it. It runs in an empty directory, one process at a time, and its PID is
printed and kept in the line. `DRAFT_TASKS_AUTHOR_LABEL` is an opaque name the
table groups repeats by. `DRAFT_TASKS_GUIDE=full` (the default) includes the arm paragraph;
`DRAFT_TASKS_GUIDE=norule` omits it. The three omitted guides are byte-equal,
and do not introduce `old`. Every trial line records `condition`; tables
separate conditions and authors before summing over authors.
`DRAFT_TASKS_SEED` and `DRAFT_TASKS_ATTEMPT` are set
for the author command. `DRAFT_TASKS_SCRATCH` sets where each trial's fresh
directory goes (the system's temporary directory by default); it keeps every
prompt, reply, program and what the author was shown. `DRAFT_TASKS_TIMEOUT_S`
bounds one author call (900 s). `DRAFT_TASKS_CONTRACT` names another compiler
binary.

The table the decision reads:

```sh
trials/draft-tasks/target/release/draft-tasks table trials.jsonl
```

## A trial

The author is given the guide (`guide/guide.md` with the arm's paragraph,
`guide/rule-s.md`, `guide/rule-d.md` or `guide/rule-e.md`) and the task's `brief.md`, and asked
for the whole program. The program is built with `contract build` in the
trial's directory and, if it compiles, run against the task's hidden
`accept.test.contract` under the copied runner (`src/accept.rs`), with the
server answers in `answers.json` seeded. On failure the author is shown the
compiler's output, or the failing check's steps with expected and actual, and
asked again: at most three repairs. The line records guide condition, arm, task, kind, seed,
attempts, pass at first attempt, pass at all, the outcome, and each failure
with its cause: `read-after-write` when the first half's scan flags an action
the failing test reached (S or E), or when the other arm's rule makes the script
pass; otherwise `other`, with what was shown kept.

## The check

```sh
cargo test --release --manifest-path trials/draft-tasks/Cargo.toml
```

- `tests/references.rs`: all 36 reference solutions pass their acceptance
  scripts in their arms; the three guides differ only in the rule's paragraph,
  and no guide or brief names the experiment.
- `tests/rewrite.rs`: the text made for each shape; each shape the rewrite
  cannot express refused; every D program (five pairs in `tests/pairs/` and
  the twelve references) observed the same as its hand-written S equivalent;
  five seeded faults (`draft::Seed`), each refused.
- `tests/print.rs`: every expression in the semantics corpus and the apps,
  printed and parsed again, is the same tree.
- `tests/harness.rs`: an author command that answers known programs drives
  whole trials: the repair loop, both causes, a compiler refusal, the warning
  hidden in D and shown in S, the warning refused in E with its fix, and a program D cannot run.
- `tests/promotion.rs`: warning promotion and a binding that passes, source
  excerpts preserved, no plan after refusal; fixtures and the population
  measured against the first half’s scan, including silent shapes.
- `tests/table.rs`: the table over lines whose figures are known.

`pilot.jsonl` holds the pilot's eight lines (LLP 1177.015).

The trial is its own workspace and builds into its own `target/`. Its ceiling
is 2,408 lines of Rust (raised by 153 for guide conditions, separated author tables, complete-repeat checks and their seeded fixtures, including whole-repeat loss and duplicate inputs; previously raised by 55 for the third arm, diagnostic
promotion and coverage fixtures, three-arm aggregation and activity mutations). The tasks, the guide and the pairs are
data beside it.

## Difficulty reading

`difficulty-check.jsonl` holds ten S trials on the unhardened tasks (02–06
and 08–12), seed 1, author label `author-check`. Tasks 02, 03, 04, 05, 06,
08, 10, 11 and 12 pass first attempt. Task 09 needs one repair: an unknown
`routes` section (`syntax-unknown-section`). None of the five measured
read-after-write tasks fails first attempt; task 01 also passes in the
baseline pilot. This reading cannot distinguish the rules.

All six read-after-write tasks require an activity panel: before and after
labels, event number and a persistent journal. The D references read derives
across the longer actions; the S and E references carry explicit bindings.
Hidden scripts read the panel after successive presses. Three mutations
(wrong journal, old value as current, wrong event count) are each refused
by acceptance in every task and arm: 54 refusals.

The reading takes its author command from `DRAFT_TASKS_AUTHOR`; the exact
invocation is retained in the lane report. Configure it before running:

```sh
DRAFT_TASKS_AUTHOR='<author command>'
```

The configured command is a replacement: the baseline pilot records no
author command, so identity with its command is unverified. It disables
built-in tools and MCP servers and runs in the harness's empty directory.
The author label is kept separate from the baseline pilot's label.

## Guided and unguided round, one author

The round uses tasks 01–06 and controls 07–08, three repeats, three arms and
both guide conditions: 144 trials per author. Four authors from three model
families give 576 trials. Each author has one process at a time; different
authors may run concurrently. Each command receives only the prompt, with
tools, file access and session memory off. Verify each on one trial and a
planted-file challenge before admitting it. Wrappers and exact commands stay
outside the tracked tree; retained data uses opaque author labels only.

```sh
export DRAFT_TASKS_AUTHOR='<author command>'
export DRAFT_TASKS_AUTHOR_LABEL=author-1
for condition in full norule; do
  export DRAFT_TASKS_GUIDE="$condition"
  for seed in 1 2 3; do
    for arm in S D E; do
      for task in 01 02 03 04 05 06 07 08; do
        trials/draft-tasks/target/release/draft-tasks trial "$arm" "$task" "$seed" >> round-author-1.jsonl
      done
    done
  done
done
trials/draft-tasks/target/release/draft-tasks table round-author-1.jsonl
```

The table gives first-attempt silent, refused and other defects, total repairs
to pass, and exactly-one-repair recoveries from refusal, by condition and
author, then summed over authors. Silent means an acceptance failure caused
by a read after a write; refused means the read-after-assign build diagnostic.
All other first-attempt failures are other. Author failures and programs D
cannot run are counted apart. Every silent failure and every other failure
on tasks 01–06 is read by hand; corrections retain the mechanical cause.

Within each guide condition, per author take the largest of S, D and E's
ranges of first-attempt defects over three repeats, and sum those maxima.
Compare E's summed mean defects per repeat minus D's with that spread.
Equality stays within the spread. Missing, duplicate, excluded or unmatched
cells prevent a conclusion. This reading has eight tasks and three repeats;
it does not claim the twelve-task, five-repeat protocol has been run or make
LLP 1172.013 Q9's decision.

## Recorded guided and unguided reading

`round.jsonl` retains all 576 trials: 505 pass, 35 D programs cannot run,
and 36 author trials are lost at a two-turn command limit. The round takes
5,277.4 s and 723 author calls. `round-summary.md` separates guides and
authors; `round-table.txt` adds task and repeat details; `round-spread.md`
marks both comparisons unqualified because repeats have exclusions.
`round-holes.md` records two unguided E holes, both derives read in a called
action. `round-review.md` gives the hand reading of all 117 required failures,
with programs and source hashes beside it; no classifications change.
`round-measurement.json`, `round-admission.jsonl` and the four PID files
retain the inputs, admission checks and processes. Authors use opaque labels.

Recompute the table from the retained lines:

```sh
trials/draft-tasks/target/release/draft-tasks table trials/draft-tasks/round.jsonl
```

## E pilot

`pilot-e.jsonl` has four lines on the hardened tasks, using the explicit
replacement author command and label `author-check`, one author at a time:

| Task | Seed | Attempts | Outcome | First failure |
|---|---|---|---|---|
| 01 | 1 | 2 | pass | Local `fn` section, `syntax-unknown-section` |
| 04 | 1 | 1 | pass | None |
| 01 | 2 | 1 | pass | None |
| 04 | 2 | 2 | pass | Local `fn` section, `syntax-unknown-section` |

Both failures are unrelated syntax defects; both repairs pass. The pilot
runs the repair path, but E's promotion is exercised by the fixture authors
and the captured refusal, not by these four author programs. Four trials do
not settle the choice of rule. The baseline command's identity remains
unverified.

The pilot commands, from the repository root, are:

```sh
for seed in 1 2; do
  for task in 01 04; do
    DRAFT_TASKS_AUTHOR_LABEL=author-check trials/draft-tasks/target/release/draft-tasks trial E "$task" "$seed" >> trials/draft-tasks/pilot-e.jsonl
  done
done
```
