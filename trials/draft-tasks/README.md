# Paired authoring tasks for reads after writes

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

## Running

From the repository root, once:

```sh
cargo build --release -p contract --bin contract
cargo build --release --manifest-path trials/draft-tasks/Cargo.toml
```

One trial (arm `S` or `D`, a task by number or id, a seed naming the repeat):

```sh
DRAFT_TASKS_AUTHOR='<agent command>' DRAFT_TASKS_AUTHOR_LABEL=agent-1 \
  trials/draft-tasks/target/release/draft-tasks trial S 01 1 >> trials.jsonl
```

`DRAFT_TASKS_AUTHOR` is a shell command that reads a prompt on standard input
and writes the program on standard output; the harness knows nothing else
about it. It runs in an empty directory, one process at a time, and its PID is
printed and kept in the line. `DRAFT_TASKS_AUTHOR_LABEL` is an opaque name the
table groups repeats by. `DRAFT_TASKS_SEED` and `DRAFT_TASKS_ATTEMPT` are set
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
`guide/rule-s.md` or `guide/rule-d.md`) and the task's `brief.md`, and asked
for the whole program. The program is built with `contract build` in the
trial's directory and, if it compiles, run against the task's hidden
`accept.test.contract` under the copied runner (`src/accept.rs`), with the
server answers in `answers.json` seeded. On failure the author is shown the
compiler's output, or the failing check's steps with expected and actual, and
asked again: at most three repairs. The line records arm, task, kind, seed,
attempts, pass at first attempt, pass at all, the outcome, and each failure
with its cause: `read-after-write` when the first half's scan flags an action
the failing test reached (S), or when the other arm's rule makes the script
pass; otherwise `other`, with what was shown kept.

## The check

```sh
cargo test --release --manifest-path trials/draft-tasks/Cargo.toml
```

- `tests/references.rs`: all 24 reference solutions pass their acceptance
  scripts in their arms; the two guides differ only in the rule's paragraph,
  and no guide or brief names the experiment.
- `tests/rewrite.rs`: the text made for each shape; each shape the rewrite
  cannot express refused; every D program (five pairs in `tests/pairs/` and
  the twelve references) observed the same as its hand-written S equivalent;
  five seeded faults (`draft::Seed`), each refused.
- `tests/print.rs`: every expression in the semantics corpus and the apps,
  printed and parsed again, is the same tree.
- `tests/harness.rs`: an author command that answers known programs drives
  whole trials: the repair loop, both causes, a compiler refusal, the warning
  hidden in D and shown in S, and a program D cannot run.
- `tests/table.rs`: the table over lines whose figures are known.

`pilot.jsonl` holds the pilot's eight lines (LLP 1177.015).

The trial is its own workspace and builds into its own `target/`. Its ceiling
is 2,200 lines of Rust; it is 2,063. The tasks, the guide and the pairs are
data beside it.
